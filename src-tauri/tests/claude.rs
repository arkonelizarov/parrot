//! Talks to the built program as Claude does. It uses the real home folder, so it only
//! runs on GitHub, where the Mac is thrown away afterwards.
#![cfg(target_os = "macos")]

use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

const SECRET: &str = "PARROT_TEST_SECRET";

/// Parrot's folder as an opened Parrot leaves it, with Claude access on.
fn data() -> PathBuf {
    assert!(
        std::env::var_os("GITHUB_ACTIONS").is_some(),
        "this test writes into the home folder"
    );
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let folder = home.join("Library/Application Support/co.superdone.parrot");
    std::fs::create_dir_all(&folder).unwrap();
    let write = |name: &str, text: &str| std::fs::write(folder.join(name), text).unwrap();
    write("dictionary.json", r#"{"words":[]}"#);
    write(
        "settings_store.json",
        r#"{"settings":{"claude_access":true}}"#,
    );
    let history = folder.join("history.db");
    let _ = std::fs::remove_file(&history);
    rusqlite::Connection::open(history)
        .unwrap()
        .execute_batch(
            "CREATE TABLE transcription_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT, file_name TEXT, timestamp INTEGER,
                title TEXT, transcription_text TEXT, post_processed_text TEXT);
             INSERT INTO transcription_history
                (file_name, timestamp, title, transcription_text)
                VALUES ('handy-1.wav', unixepoch(), 'title', 'move the review to Thursday');
             PRAGMA user_version = 4;
             PRAGMA application_id = 1349677684;",
        )
        .unwrap();
    folder
}

struct Claude {
    parrot: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    asked: u32,
}

impl Claude {
    fn connect() -> Self {
        let elsewhere = std::env::temp_dir();
        let mut parrot = Command::new(env!("CARGO_BIN_EXE_handy"))
            .arg("--mcp")
            .env("HOME", elsewhere)
            .env(SECRET, "a key")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        Self {
            input: parrot.stdin.take(),
            output: BufReader::new(parrot.stdout.take().unwrap()),
            parrot,
            asked: 0,
        }
    }

    fn send(&mut self, method: &str, mut params: Value) {
        self.asked += 1;
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        let message =
            json!({"jsonrpc": "2.0", "id": self.asked, "method": method, "params": params});
        writeln!(self.input.as_mut().unwrap(), "{message}").unwrap();
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.send(method, params);
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        // Nothing but messages may come here.
        let answer: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(answer["id"], self.asked);
        answer["result"].clone()
    }

    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        self.ask("tools/call", json!({"name": tool, "arguments": arguments}))
    }

    /// The process that does the work.
    fn second(&self) -> u32 {
        let found = Command::new("/usr/bin/pgrep")
            .args(["-P", &self.parrot.id().to_string()])
            .output()
            .unwrap();
        String::from_utf8(found.stdout)
            .unwrap()
            .trim()
            .parse()
            .unwrap()
    }
}

fn runs(process: u32) -> bool {
    // SAFETY: signal 0 only asks.
    unsafe { libc::kill(process as i32, 0) == 0 }
}

fn ends_within(process: u32, limit: Duration) -> bool {
    let started = Instant::now();
    while runs(process) {
        if started.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

#[test]
#[ignore = "only on GitHub"]
fn does_what_claude_asks() {
    let folder = data();
    let started = Instant::now();
    let mut claude = Claude::connect();
    let found = claude.ask("server/discover", json!({}));
    assert_eq!(
        found["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "parrot"
    );
    println!("The first answer came after {:?}", started.elapsed());
    let tools = claude.ask("tools/list", json!({}));
    assert_eq!(tools["tools"].as_array().unwrap().len(), 5);

    let today = claude.call("find_dictations", json!({"day": "today"}));
    assert_eq!(
        today["structuredContent"]["dictations"][0]["text"],
        "move the review to Thursday"
    );
    let added = claude.call("add_word", json!({"word": "Voyk"}));
    assert_eq!(added["structuredContent"]["added"], true, "{added}");
    let words = std::fs::read_to_string(folder.join("dictionary.json")).unwrap();
    assert!(words.contains("Voyk"));

    // Whatever GitHub says, it's one of these, and nothing was installed.
    let update = claude.call("check_for_update", json!({}));
    let state = update["structuredContent"]["state"].as_str().unwrap();
    println!("The check for an update says {state}");
    assert!(["up_to_date", "available", "failed"].contains(&state));

    std::fs::write(
        folder.join("settings_store.json"),
        r#"{"settings":{"claude_access":false}}"#,
    )
    .unwrap();
    let refused = claude.call("find_dictations", json!({"day": "today"}));
    assert_eq!(refused["isError"], true);
    assert!(!refused.to_string().contains("Thursday"));

    // It has nothing of Claude's environment, and little memory.
    let second = claude.second().to_string();
    let ps = |what: &[&str]| {
        let shown = Command::new("/bin/ps").args(what).output().unwrap();
        String::from_utf8_lossy(&shown.stdout).into_owned()
    };
    let environment = ps(&["-Eww", "-o", "command=", "-p", &second]);
    assert!(environment.contains("--mcp"), "{environment}");
    assert!(!environment.contains(SECRET), "{environment}");
    println!(
        "Memory in KB: {}",
        ps(&["-o", "rss=", "-p", &second]).trim()
    );

    // Claude closes the input, and both processes end by themselves.
    let second = claude.second();
    drop(claude.input.take());
    assert!(claude.parrot.wait().unwrap().success());
    assert!(!runs(second));
}

#[test]
#[ignore = "only on GitHub"]
fn no_word_is_lost_between_two_sessions() {
    let folder = data();
    std::thread::scope(|scope| {
        for session in 0..3 {
            scope.spawn(move || {
                let mut claude = Claude::connect();
                for n in 0..20 {
                    let word = format!("w{session}x{n}");
                    // On a slow disk the others may keep it waiting for too long. Then
                    // it says so, and Claude can ask again.
                    let started = Instant::now();
                    loop {
                        let added = claude.call("add_word", json!({"word": word}));
                        if added["isError"] == false {
                            break;
                        }
                        assert!(started.elapsed() < Duration::from_secs(60), "{added}");
                    }
                }
            });
        }
    });
    let words = std::fs::read(folder.join("dictionary.json")).unwrap();
    let words: Value = serde_json::from_slice(&words).unwrap();
    assert_eq!(words["words"].as_array().unwrap().len(), 60);
}

/// The speech worker may outlive Parrot, which must count as closed then.
#[test]
#[ignore = "only on GitHub"]
fn the_speech_worker_does_not_get_the_lock_of_the_app() {
    let path = data().join("app.lock");
    let held = std::fs::File::create(&path).unwrap();
    held.lock().unwrap();
    // As Parrot starts it, see `engine_supervisor`.
    let mut worker = Command::new(env!("CARGO_BIN_EXE_handy"))
        .arg("--transcribe-worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_secs(1));
    assert!(worker.try_wait().unwrap().is_none(), "the worker runs");
    let other = std::fs::File::open(&path).unwrap();
    assert!(other.try_lock().is_err());
    drop(held);
    other.try_lock().unwrap();
    worker.kill().unwrap();
    worker.wait().unwrap();
}

#[test]
#[ignore = "only on GitHub"]
fn nothing_is_left_when_claude_is_gone() {
    data();
    for signal in [libc::SIGKILL, libc::SIGTERM, libc::SIGINT] {
        let mut claude = Claude::connect();
        claude.ask("tools/list", json!({}));
        let second = claude.second();
        // SAFETY: a process of ours.
        unsafe { libc::kill(claude.parrot.id() as i32, signal) };
        claude.parrot.wait().unwrap();
        assert!(ends_within(second, Duration::from_secs(5)), "{signal}");
    }
}

/// What was begun is finished, even if Claude ends in the middle of it.
#[test]
#[ignore = "only on GitHub"]
fn finishes_the_word_it_has_begun() {
    let folder = data();
    // The dictionary is busy, so the call has to wait.
    let lock = std::fs::File::create(folder.join("dictionary.lock")).unwrap();
    lock.lock().unwrap();
    let mut claude = Claude::connect();
    claude.ask("tools/list", json!({}));
    let second = claude.second();
    claude.send(
        "tools/call",
        json!({"name": "add_word", "arguments": {"word": "Voyk"}}),
    );
    std::thread::sleep(Duration::from_millis(300));
    claude.parrot.kill().unwrap();
    claude.parrot.wait().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    drop(lock);
    assert!(ends_within(second, Duration::from_secs(5)));
    let words = std::fs::read_to_string(folder.join("dictionary.json")).unwrap();
    assert!(words.contains("Voyk"), "{words}");
}

/// Claude Code ends a server with three signals, one shortly after the other.
#[test]
#[ignore = "only on GitHub"]
fn no_signal_cuts_a_word_in_half() {
    let folder = data();
    let lock = std::fs::File::create(folder.join("dictionary.lock")).unwrap();
    lock.lock().unwrap();
    let mut claude = Claude::connect();
    claude.ask("tools/list", json!({}));
    let second = claude.second();
    for word in ["Voyk", "Orvaigen"] {
        claude.send(
            "tools/call",
            json!({"name": "add_word", "arguments": {"word": word}}),
        );
    }
    std::thread::sleep(Duration::from_millis(300));
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGKILL] {
        // SAFETY: a process of ours, which nobody has waited for yet.
        unsafe { libc::kill(claude.parrot.id() as i32, signal) };
        std::thread::sleep(Duration::from_millis(100));
    }
    claude.parrot.wait().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    drop(lock);
    assert!(ends_within(second, Duration::from_secs(5)));
    // The first had begun, and nothing new is begun for nobody.
    let words = std::fs::read(folder.join("dictionary.json")).unwrap();
    let words: Value = serde_json::from_slice(&words).unwrap();
    let words = words["words"].as_array().unwrap();
    assert_eq!(words.len(), 1);
    assert_eq!(words[0]["word"], "Voyk");
    // No file it was writing is left.
    for entry in std::fs::read_dir(&folder).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(!name.ends_with(".new"), "{name}");
    }
}

#[test]
#[ignore = "only on GitHub"]
fn answers_what_it_has_begun_when_the_input_closes_and_begins_nothing_new() {
    let folder = data();
    let lock = std::fs::File::create(folder.join("dictionary.lock")).unwrap();
    lock.lock().unwrap();
    let mut claude = Claude::connect();
    claude.ask("tools/list", json!({}));
    for word in ["Voyk", "Orvaigen"] {
        claude.send(
            "tools/call",
            json!({"name": "add_word", "arguments": {"word": word}}),
        );
    }
    std::thread::sleep(Duration::from_millis(300));
    drop(claude.input.take());
    std::thread::sleep(Duration::from_millis(300));
    drop(lock);
    let mut answers = String::new();
    claude.output.read_to_string(&mut answers).unwrap();
    let answers: Vec<Value> = answers
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(answers.len(), 1);
    assert_eq!(answers[0]["id"], claude.asked - 1);
    assert_eq!(answers[0]["result"]["structuredContent"]["word"], "Voyk");
    assert!(claude.parrot.wait().unwrap().success());
    let words = std::fs::read_to_string(folder.join("dictionary.json")).unwrap();
    assert!(words.contains("Voyk") && !words.contains("Orvaigen"));
}

#[test]
#[ignore = "only on GitHub"]
fn says_nothing_but_messages_whatever_comes() {
    data();
    let mut claude = Claude::connect();
    let mut input = claude.input.take().unwrap();
    input.write_all(b"not json\n\xff\xfe\n[]\n").unwrap();
    let every: Vec<u8> = (0..=255).collect();
    input.write_all(&every).unwrap();
    input.write_all(b"\n").unwrap();
    input.write_all(&vec![b'x'; 200_000]).unwrap();
    input.write_all(b"\n").unwrap();
    claude.input = Some(input);
    claude.send("tools/list", json!({}));
    loop {
        let mut line = String::new();
        assert!(claude.output.read_line(&mut line).unwrap() > 0);
        let message: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(message["jsonrpc"], "2.0");
        if message["id"] == claude.asked {
            assert!(message["result"]["tools"].is_array());
            break;
        }
    }
    drop(claude.input.take());
    let mut rest = String::new();
    claude.output.read_to_string(&mut rest).unwrap();
    assert_eq!(rest, "");
    assert!(claude.parrot.wait().unwrap().success());
}

#[test]
#[ignore = "only on GitHub"]
fn takes_no_other_arguments() {
    for others in [["--mcp", "--debug"], ["--start-hidden", "--mcp"]] {
        let refused = Command::new(env!("CARGO_BIN_EXE_handy"))
            .args(others)
            .output()
            .unwrap();
        assert_eq!(refused.status.code(), Some(64));
        assert!(refused.stdout.is_empty());
    }
}
