//! Parrot without a window or an icon, started by Claude with `--mcp` to talk over
//! standard input and output. It opens no port, asks macOS for nothing and starts none of
//! the app: no Tauri, no model, no microphone.
//!
//! Claude Code ends its servers by force after half a second. So the work is done by a
//! second process, which finishes what it has begun and then ends by itself.

mod dictations;
mod lines;
mod protocol;
mod tools;
mod update;

use std::ffi::{CStr, CString, OsString};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use lines::{Inbox, Lines};
use protocol::Server;

const ARGUMENT: &str = "--mcp";
/// Tells the second process whom to watch.
const PARENT: &str = "PARROT_MCP_PARENT";
/// Longer than any download may take.
const END_WITHIN: Duration = Duration::from_secs(11 * 60);
const WATCH_EVERY: Duration = Duration::from_millis(100);

pub fn is_invocation() -> bool {
    std::env::args_os().skip(1).any(|given| given == ARGUMENT)
}

pub fn run() -> ! {
    if std::env::args_os().count() != 2 {
        eprintln!("Parrot: --mcp takes no other arguments.");
        // `EX_USAGE`
        std::process::exit(64);
    }
    let parent = std::env::var(PARENT).ok();
    match parent {
        Some(parent) => work(parent.parse().unwrap_or(0)),
        None => match second_process() {
            Ok(code) => std::process::exit(code),
            Err(e) => {
                eprintln!("Parrot could not start: {e}");
                std::process::exit(1);
            }
        },
    }
}

/// From the system, because the environment is Claude's.
fn home() -> Option<PathBuf> {
    // SAFETY: a plain call. The entry stays valid until the next one, and nothing else
    // in this process makes one.
    let entry = unsafe { libc::getpwuid(libc::getuid()).as_ref() }?;
    if entry.pw_dir.is_null() {
        return None;
    }
    // SAFETY: a text that ends with a zero, copied before anything else is called.
    let home = unsafe { CStr::from_ptr(entry.pw_dir) }.to_bytes().to_vec();
    Some(OsString::from_vec(home).into())
}

fn temporary_folder() -> Option<OsString> {
    let mut folder = vec![0u8; 1024];
    // SAFETY: writes no more than the length it is given.
    let length = unsafe {
        libc::confstr(
            libc::_CS_DARWIN_USER_TEMP_DIR,
            folder.as_mut_ptr().cast(),
            folder.len(),
        )
    };
    if length < 2 || length > folder.len() {
        return None;
    }
    folder.truncate(length - 1);
    Some(OsString::from_vec(folder))
}

fn text(value: &std::ffi::OsStr) -> io::Result<CString> {
    CString::new(value.as_bytes()).map_err(io::Error::other)
}

/// Starts it and waits for its end. It gets nothing of Claude's environment, where there
/// may be keys, and nothing open but input and output.
fn second_process() -> io::Result<i32> {
    unsafe extern "C" {
        fn posix_spawn_file_actions_addinherit_np(
            actions: *mut libc::posix_spawn_file_actions_t,
            file: libc::c_int,
        ) -> libc::c_int;
    }
    /// `POSIX_SPAWN_SETSID` in spawn.h.
    const NEW_SESSION: libc::c_int = 0x0400;
    let program = text(std::env::current_exe()?.as_os_str())?;
    let argument = text(ARGUMENT.as_ref())?;
    let mut environment = vec![text(format!("{PARENT}={}", std::process::id()).as_ref())?];
    for (name, value) in [
        ("HOME", home().map(PathBuf::into_os_string)),
        ("TMPDIR", temporary_folder()),
        ("PATH", Some("/usr/bin:/bin:/usr/sbin:/sbin".into())),
    ] {
        let mut variable = OsString::from(format!("{name}="));
        variable.push(value.ok_or_else(|| io::Error::other(format!("no {name}")))?);
        environment.push(text(&variable)?);
    }
    let pointers = |texts: &[&CString]| -> Vec<*mut libc::c_char> {
        let texts = texts.iter().map(|text| text.as_ptr().cast_mut());
        texts.chain([std::ptr::null_mut()]).collect()
    };
    let arguments = pointers(&[&program, &argument]);
    let environment = pointers(&environment.iter().collect::<Vec<_>>());
    let check = |code| match code {
        0 => Ok(()),
        code => Err(io::Error::from_raw_os_error(code)),
    };

    let mut process: libc::pid_t = 0;
    // SAFETY: both are made by their init, used only if that worked and destroyed once.
    // The lists end with a null, and what they point to outlives the call.
    unsafe {
        let mut attributes: libc::posix_spawnattr_t = std::mem::zeroed();
        check(libc::posix_spawnattr_init(&mut attributes))?;
        let mut files: libc::posix_spawn_file_actions_t = std::mem::zeroed();
        check(libc::posix_spawn_file_actions_init(&mut files))?;
        // Its own session, so that a signal to Claude's processes doesn't reach it.
        let flags = NEW_SESSION | libc::POSIX_SPAWN_CLOEXEC_DEFAULT;
        let mut started = check(libc::posix_spawnattr_setflags(
            &mut attributes,
            flags as libc::c_short,
        ));
        for file in 0..=2 {
            started = started
                .and_then(|()| check(posix_spawn_file_actions_addinherit_np(&mut files, file)));
        }
        started = started.and_then(|()| {
            check(libc::posix_spawn(
                &mut process,
                program.as_ptr(),
                &files,
                &attributes,
                arguments.as_ptr(),
                environment.as_ptr(),
            ))
        });
        libc::posix_spawn_file_actions_destroy(&mut files);
        libc::posix_spawnattr_destroy(&mut attributes);
        started?;
    }
    let mut status = 0;
    // SAFETY: a process of ours, and a place for its status.
    while unsafe { libc::waitpid(process, &mut status, 0) } < 0 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    Ok(i32::from(status != 0))
}

/// Set by a signal, which must do nothing more.
static ASKED_TO_END: AtomicBool = AtomicBool::new(false);

extern "C" fn ask_to_end(_signal: libc::c_int) {
    ASKED_TO_END.store(true, Ordering::SeqCst);
}

fn work(parent: libc::pid_t) -> ! {
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: the handler only stores a flag.
        unsafe {
            libc::signal(
                signal,
                ask_to_end as extern "C" fn(libc::c_int) as libc::sighandler_t,
            );
        }
    }
    let Ok(mut output) = take_output() else {
        std::process::exit(1);
    };
    let Some(home) = home() else {
        std::process::exit(1);
    };
    let own = crate::version::own();
    let folder = home
        .join("Library/Application Support")
        .join(&crate::release::source().identifier);
    let bundle = std::env::current_exe()
        .ok()
        .and_then(|binary| crate::updates::bundle_of(&binary).map(PathBuf::from));

    let inbox = Arc::new(Inbox::default());
    let watched = Arc::clone(&inbox);
    std::thread::spawn(move || {
        // SAFETY: a plain call.
        let is_alone = || unsafe { libc::getppid() } != parent;
        while !ASKED_TO_END.load(Ordering::SeqCst) && !is_alone() {
            std::thread::sleep(WATCH_EVERY);
        }
        watched.stop();
        std::thread::sleep(END_WITHIN);
        std::process::exit(1);
    });
    let filled = Arc::clone(&inbox);
    std::thread::spawn(move || {
        let mut lines = Lines::new(Pipe(io::stdin().as_raw_fd()));
        while let Some(line) = lines.next() {
            filled.put(line);
        }
        filled.close();
    });

    let asked = Arc::clone(&inbox);
    let tools = tools::Tools::new(
        folder,
        bundle,
        Arc::new(update::GitHub),
        Box::new(move || asked.is_unwanted()),
    );
    let mut server = Server::new(own.version, tools);
    let served = catch_unwind(AssertUnwindSafe(|| {
        // One message after the other.
        while let Some(line) = inbox.next() {
            let Some(mut answer) = server.answer(&line) else {
                continue;
            };
            answer.push('\n');
            if !inbox.is_unwanted() && output.write_all(answer.as_bytes()).is_err() {
                break;
            }
        }
    }));
    inbox.stop();
    server.into_tools().finish();
    std::process::exit(i32::from(served.is_err()));
}

/// Whatever the system or a library prints must not get between the messages, so
/// standard output becomes standard error for everyone else.
fn take_output() -> io::Result<Pipe> {
    // SAFETY: plain calls with the three files every process has.
    let own = unsafe { libc::fcntl(libc::STDOUT_FILENO, libc::F_DUPFD_CLOEXEC, 3) };
    if own < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: as above.
    if unsafe { libc::dup2(libc::STDERR_FILENO, libc::STDOUT_FILENO) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Pipe(own))
}

/// Claude's end may be set so that calls don't wait, which this does anyway.
struct Pipe(RawFd);

impl Pipe {
    fn again<T>(
        &self,
        event: libc::c_short,
        call: impl Fn(&mut File) -> io::Result<T>,
    ) -> io::Result<T> {
        // SAFETY: open for as long as the process runs, and not closed here.
        let mut file =
            std::mem::ManuallyDrop::new(File::from(unsafe { OwnedFd::from_raw_fd(self.0) }));
        loop {
            match call(&mut file) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    let mut wanted = libc::pollfd {
                        fd: self.0,
                        events: event,
                        revents: 0,
                    };
                    // SAFETY: one entry, as it is told. A failure shows in the next call.
                    unsafe { libc::poll(&mut wanted, 1, 1000) };
                }
                result => return result,
            }
        }
    }
}

impl Read for Pipe {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let buffer = std::cell::RefCell::new(buffer);
        self.again(libc::POLLIN, |file| file.read(&mut buffer.borrow_mut()))
    }
}

impl Write for Pipe {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.again(libc::POLLOUT, |file| file.write(bytes))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Into the log of the Mac: which tool, and whether it worked. Nothing of what was asked
/// or answered.
fn log(tool: &str, worked: bool) {
    let result = if worked { "done" } else { "failed" };
    let Ok(message) = CString::new(format!("Parrot for Claude: {tool} {result}")) else {
        return;
    };
    // SAFETY: both end with a zero, and the first says that there is one text.
    unsafe { libc::syslog(libc::LOG_NOTICE, c"%s".as_ptr(), message.as_ptr()) };
}
