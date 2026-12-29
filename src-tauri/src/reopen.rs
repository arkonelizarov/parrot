//! Starts Parrot again after an update. macOS opens it, not the old Parrot: the
//! permissions then count as its own. Nobody is left to notice if that doesn't
//! work, so a small script outlives the old one and looks.

use std::ffi::OsString;
use std::path::Path;
use std::process::{Child, Command, Stdio};

const SCRIPT: &str = include_str!("reopen.sh");

/// Opens Parrot.app in the background as soon as this process has quit, which is up
/// to the caller. `env` is in the form NAME=VALUE.
pub fn after_quitting(app: &Path, env: &[String], args: &[OsString]) -> std::io::Result<()> {
    let mut open: Vec<OsString> = vec!["-g".into()];
    for variable in env {
        open.extend(["--env".into(), variable.into()]);
    }
    open.push(app.into());
    if !args.is_empty() {
        open.push("--args".into());
        open.extend_from_slice(args);
    }
    watch(std::process::id(), app, Path::new("/usr/bin/open"), &open).map(|_| ())
}

fn watch(old: u32, app: &Path, opener: &Path, args: &[OsString]) -> std::io::Result<Child> {
    use std::os::unix::process::CommandExt;

    Command::new("/bin/sh")
        .args(["-c", SCRIPT, "sh"])
        .arg(old.to_string())
        .arg(app)
        .arg(opener)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // So that whatever ends the old Parrot doesn't end this too.
        .process_group(0)
        .spawn()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    /// An app that runs for `seconds`, and an opener that does nothing the first
    /// `misses` times. Each call leaves a line in "calls".
    fn app_and_opener(folder: &Path, seconds: u32, misses: u32) -> (PathBuf, PathBuf) {
        let app = folder.join("Par rot.app");
        let programs = app.join("Contents/MacOS");
        fs::create_dir_all(&programs).unwrap();
        // A link, because macOS ends copies of its own programs.
        std::os::unix::fs::symlink("/bin/sleep", programs.join("Parrot")).unwrap();
        let opener = folder.join("open");
        fs::write(
            &opener,
            format!(
                "#!/bin/sh\ncd '{}'\necho \"$*\" >> calls\n\
                 [ $(wc -l < calls) -le {misses} ] && exit 0\n\
                 '{}/Parrot' {seconds} &\n",
                folder.display(),
                programs.display(),
            ),
        )
        .unwrap();
        fs::set_permissions(&opener, fs::Permissions::from_mode(0o755)).unwrap();
        (app, opener)
    }

    fn calls(folder: &Path) -> Vec<String> {
        fs::read_to_string(folder.join("calls"))
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect()
    }

    /// A process that has quit.
    fn gone() -> u32 {
        let mut child = Command::new("/usr/bin/true").spawn().unwrap();
        child.wait().unwrap();
        child.id()
    }

    #[test]
    fn opens_again_if_the_first_time_started_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let (app, opener) = app_and_opener(folder.path(), 8, 1);
        let mut script = watch(gone(), &app, &opener, &["-g".into(), "a b".into()]).unwrap();
        assert!(script.wait().unwrap().success());
        assert_eq!(calls(folder.path()), ["-g a b", "-g a b"]);
    }

    /// The process that Claude talks to may outlive an update.
    #[test]
    fn a_process_for_another_program_is_not_parrot() {
        for argument in ["--mcp", "--transcribe-worker"] {
            let folder = tempfile::tempdir().unwrap();
            let (app, opener) = app_and_opener(folder.path(), 8, 0);
            let program = app.join("Contents/MacOS/Helper");
            std::os::unix::fs::symlink("/bin/sh", &program).unwrap();
            // Waits for its input until this test ends it.
            let mut helper = Command::new(&program)
                .args(["-c", "read line", argument])
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            let mut script = watch(gone(), &app, &opener, &["-g".into()]).unwrap();
            assert!(script.wait().unwrap().success(), "{argument}");
            assert_eq!(calls(folder.path()), ["-g"], "{argument}");
            assert!(helper.try_wait().unwrap().is_none());
            helper.kill().unwrap();
            helper.wait().unwrap();
        }
    }

    #[test]
    fn opens_again_if_it_quits_right_away() {
        let folder = tempfile::tempdir().unwrap();
        let (app, opener) = app_and_opener(folder.path(), 1, 0);
        let mut script = watch(gone(), &app, &opener, &[]).unwrap();
        assert!(!script.wait().unwrap().success());
        assert_eq!(calls(folder.path()).len(), 5);
    }

    #[test]
    fn waits_for_the_old_one_and_never_opens_a_second() {
        let folder = tempfile::tempdir().unwrap();
        let (app, opener) = app_and_opener(folder.path(), 8, 0);
        let mut old = Command::new("/bin/sleep").arg("60").spawn().unwrap();
        let mut script = watch(old.id(), &app, &opener, &[]).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(1));
        assert!(calls(folder.path()).is_empty());

        // Someone else is faster.
        let mut other = Command::new(app.join("Contents/MacOS/Parrot"))
            .arg("8")
            .spawn()
            .unwrap();
        old.kill().unwrap();
        old.wait().unwrap();
        assert!(script.wait().unwrap().success());
        assert!(calls(folder.path()).is_empty());
        other.kill().unwrap();
        other.wait().unwrap();
    }
}
