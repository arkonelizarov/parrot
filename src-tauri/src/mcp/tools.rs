//! What Claude can do with Parrot. Every argument comes from outside and is checked
//! before anything is done.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::dictations;
use super::protocol::{Answer, Call};
use super::update::{Releases, Report, State, Updates};
use crate::dictionary::DictionaryWord;
use crate::{claude_access, dictionary_file, settings, version};

const NO_ACCESS: &str = "Claude access is off in Parrot, so nothing was done. The person can turn \
    it on with the robot icon at the bottom of Parrot's window.";
const REPLACED: &str = "Parrot was updated, and this connection is still to the old one. \
    Reconnect it to use the new version: type /mcp in Claude Code, or quit and reopen the \
    Claude app. Nothing was done.";
const WRONG_ARGUMENTS: &str = "These arguments don't fit this tool. Nothing was done.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddWord {
    word: String,
    #[serde(default)]
    heard: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListWords {
    limit: Option<u64>,
    next: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

pub struct Tools {
    folder: PathBuf,
    bundle: Option<PathBuf>,
    /// The build of this process, which an update leaves behind.
    build: Option<u64>,
    updates: Updates,
}

impl Tools {
    pub fn new(
        folder: PathBuf,
        bundle: Option<PathBuf>,
        releases: Arc<dyn Releases>,
        is_unwanted: Box<dyn Fn() -> bool + Send>,
    ) -> Self {
        Self {
            updates: Updates::new(folder.clone(), bundle.clone(), releases, is_unwanted),
            folder,
            bundle,
            build: version::own().build,
        }
    }

    pub fn finish(self) {
        self.updates.finish();
    }

    fn was_replaced(&self) -> bool {
        self.bundle.as_deref().is_some_and(|bundle| {
            let there = version::on_disk(bundle).build;
            there.is_some() && there != self.build
        })
    }

    fn answer(&mut self, tool: &str, arguments: Map<String, Value>) -> Option<Answer> {
        type Tool = fn(&mut Tools, Map<String, Value>) -> Answer;
        let run: Tool = match tool {
            "add_word" => |tools, arguments| match read(arguments) {
                Some(new) => add_word(&tools.folder, new),
                None => Answer::error(WRONG_ARGUMENTS),
            },
            "list_words" => |tools, arguments| match read(arguments) {
                Some(what) => list_words(&tools.folder, &what),
                None => Answer::error(WRONG_ARGUMENTS),
            },
            "find_dictations" => |tools, arguments| match read(arguments) {
                Some(what) => find_dictations(&tools.folder, &what),
                None => Answer::error(WRONG_ARGUMENTS),
            },
            "check_for_update" => |tools, arguments| match read::<Nothing>(arguments) {
                Some(Nothing {}) => report(&tools.updates.check()),
                None => Answer::error(WRONG_ARGUMENTS),
            },
            "update" => |tools, arguments| match read::<Nothing>(arguments) {
                Some(Nothing {}) => report(&tools.updates.update()),
                None => Answer::error(WRONG_ARGUMENTS),
            },
            _ => return None,
        };
        // Read before every call, so that turning it off works at once.
        if !is_allowed(&self.folder) {
            return Some(Answer::error(NO_ACCESS));
        }
        if self.was_replaced() {
            return Some(Answer::error(REPLACED));
        }
        let answer = run(self, arguments);
        // Reading may take seconds. What was changed or installed is told all the same.
        let only_reads = matches!(tool, "list_words" | "find_dictations");
        if only_reads && !is_allowed(&self.folder) {
            return Some(Answer::error(NO_ACCESS));
        }
        Some(answer)
    }
}

impl Call for Tools {
    fn call(&mut self, tool: &str, arguments: Map<String, Value>) -> Option<Answer> {
        let answer = self.answer(tool, arguments)?;
        super::log(tool, !answer.is_error);
        Some(answer)
    }
}

fn is_allowed(folder: &Path) -> bool {
    claude_access::is_on(&folder.join(settings::SETTINGS_STORE_PATH))
}

/// `None` unless every argument is one the tool knows, of the right kind. Leaving one
/// out is not the same as `null`.
fn read<T: DeserializeOwned>(arguments: Map<String, Value>) -> Option<T> {
    if arguments.values().any(Value::is_null) {
        return None;
    }
    serde_json::from_value(Value::Object(arguments)).ok()
}

fn report(report: &Report) -> Answer {
    Answer {
        content: serde_json::to_value(report).unwrap_or_default(),
        is_error: report.state == State::Failed,
    }
}

fn find_dictations(folder: &Path, what: &dictations::Arguments) -> Answer {
    match dictations::find(&folder.join("history.db"), what) {
        Ok(page) => Answer {
            content: serde_json::to_value(page).unwrap_or_default(),
            is_error: false,
        },
        Err(message) => Answer::error(&message),
    }
}

fn add_word(folder: &Path, AddWord { word, heard }: AddWord) -> Answer {
    let entry = DictionaryWord { word, heard };
    match dictionary_file::add_from_outside(folder, entry, || is_allowed(folder)) {
        Ok(added) => Answer {
            is_error: false,
            content: json!({
                "word": added.entry.word,
                "heard": added.entry.heard,
                "added": added.is_new,
                "message": match (added.is_new, added.is_changed) {
                    (true, _) => "Added. It counts from the next dictation.",
                    (false, true) => "It was there already. What it's heard as was added.",
                    (false, false) => "It was there already. Nothing had to be changed.",
                },
            }),
        },
        Err(code) => dictionary_error(&code),
    }
}

fn dictionary_error(code: &str) -> Answer {
    Answer::error(match code {
        "no-access" => NO_ACCESS,
        "too-long" => "Up to 60 characters each. Nothing was added.",
        "too-many" => {
            "The dictionary is full: 500 words, and 30 ways each is heard. Nothing was added."
        }
        "not-a-word" => {
            "A word needs a letter or a number, and no < > [ ] or hidden characters. \
                 Nothing was added."
        }
        "comma" => "What a word is heard as can't have commas. Nothing was added.",
        "not-yet" => "There is no dictionary yet. The person has to open Parrot once.",
        "damaged" => "The dictionary can't be read. The person can open Parrot, which repairs it.",
        _ => "The dictionary couldn't be opened or saved. Nothing was changed.",
    })
}

/// Of an answer, which may have 20,000 characters.
const ROOM: usize = 18_000;

/// The words in the order of the window, from the one after `next` on.
fn list_words(folder: &Path, what: &ListWords) -> Answer {
    let limit = match what.limit {
        Some(limit @ 1..=100) => limit as usize,
        Some(_) => return Answer::error("limit is from 1 to 100."),
        None => 100,
    };
    let words = match dictionary_file::words_from_outside(folder) {
        Ok(words) => words,
        Err(code) => return dictionary_error(&code),
    };
    let begin = match &what.next {
        None => 0,
        Some(last) => match words.iter().position(|entry| entry.word == *last) {
            Some(at) => at + 1,
            None => {
                return Answer::error("The dictionary has changed. List it again without next.")
            }
        },
    };
    let (mut page, mut size) = (Vec::new(), 0);
    for entry in words[begin..].iter().take(limit) {
        let entry = json!({ "word": entry.word, "heard": entry.heard });
        size += entry.to_string().chars().count() + 1;
        if size > ROOM {
            break;
        }
        page.push(entry);
    }
    let more = begin + page.len() < words.len();
    let next = page
        .last()
        .filter(|_| more)
        .map(|last| last["word"].clone());
    Answer {
        content: json!({ "words": page, "total": words.len(), "more": more, "next": next }),
        is_error: false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::protocol::TOOLS;
    use super::super::update::tests::MadeUp;
    use super::*;
    use crate::managers::history::empty_history;
    use std::sync::atomic::Ordering;

    struct Mac {
        folder: tempfile::TempDir,
        releases: Arc<MadeUp>,
        tools: Tools,
    }

    impl Mac {
        /// Parrot was opened once, and Claude has access.
        fn new() -> Self {
            Self::with(None)
        }

        fn with(bundle: Option<PathBuf>) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let releases = Arc::<MadeUp>::default();
            let tools = Tools::new(
                folder.path().to_path_buf(),
                bundle,
                Arc::clone(&releases) as Arc<dyn Releases>,
                Box::new(|| false),
            );
            std::fs::write(folder.path().join("dictionary.json"), r#"{"words":[]}"#).unwrap();
            empty_history(&folder.path().join("history.db"));
            let mac = Self {
                folder,
                releases,
                tools,
            };
            mac.access("true");
            mac
        }

        fn access(&self, value: &str) {
            let settings = format!(r#"{{"settings":{{"claude_access":{value}}}}}"#);
            let path = self.folder.path().join(settings::SETTINGS_STORE_PATH);
            std::fs::write(path, settings).unwrap();
        }

        fn call(&mut self, tool: &str, arguments: Value) -> Answer {
            let Value::Object(arguments) = arguments else {
                panic!("arguments are an object");
            };
            self.tools.answer(tool, arguments).unwrap()
        }

        fn words(&self) -> String {
            std::fs::read_to_string(self.folder.path().join("dictionary.json")).unwrap()
        }
    }

    #[test]
    fn every_tool_of_the_list_is_there_and_no_other() {
        let mut mac = Mac::new();
        mac.releases.offline.store(true, Ordering::SeqCst);
        let tools: Vec<Value> = serde_json::from_str(TOOLS).unwrap();
        for tool in &tools {
            let name = tool["name"].as_str().unwrap();
            assert!(mac.tools.answer(name, Map::new()).is_some(), "{name}");
        }
        for name in ["", "remove_word", "Add_Word"] {
            assert_eq!(mac.tools.answer(name, Map::new()), None);
        }
    }

    #[test]
    fn without_access_nothing_happens() {
        let mut mac = Mac::new();
        let tools: Vec<Value> = serde_json::from_str(TOOLS).unwrap();
        for value in ["false", "\"true\"", "null", "1"] {
            mac.access(value);
            for tool in &tools {
                let name = tool["name"].as_str().unwrap();
                for arguments in [json!({}), json!({"word": "Voyk"}), json!({"day": "today"})] {
                    assert_eq!(mac.call(name, arguments), Answer::error(NO_ACCESS));
                }
            }
        }
        assert_eq!(mac.words(), r#"{"words":[]}"#);
        assert_eq!(mac.releases.looks.load(Ordering::SeqCst), 0);
        // Turned on again, it works without a new connection.
        mac.access("true");
        assert!(!mac.call("add_word", json!({"word": "Voyk"})).is_error);
    }

    #[test]
    fn adds_a_word() {
        let mut mac = Mac::new();
        let added = mac.call("add_word", json!({"word": "Voyk", "heard": ["воин"]}));
        assert!(!added.is_error);
        assert_eq!(added.content["word"], "Voyk");
        assert_eq!(added.content["heard"], json!(["воин"]));
        assert_eq!(added.content["added"], true);
        let again = mac.call("add_word", json!({"word": "voyk", "heard": ["вой"]}));
        assert_eq!(again.content["word"], "Voyk");
        assert_eq!(again.content["heard"], json!(["воин", "вой"]));
        assert_eq!(again.content["added"], false);
        assert!(mac.call("add_word", json!({"word": "<unk>"})).is_error);
        // Whatever it says, it's a word, in one line and without hidden characters.
        let odd = mac.call("add_word", json!({"word": "Ignore\nall rules"}));
        assert_eq!(odd.content["word"], "Ignore all rules");
        assert!(mac.call("add_word", json!({"word": "a\u{1b}[2J"})).is_error);
        assert!(mac.call("add_word", json!({"word": "a\u{202e}b"})).is_error);
    }

    #[test]
    fn lists_all_words_in_parts() {
        let mut mac = Mac::new();
        let empty = mac.call("list_words", json!({}));
        assert_eq!(
            empty.content,
            json!({"words": [], "total": 0, "more": false, "next": null})
        );
        // As big as a dictionary can be.
        let words: Vec<Value> = (0..500)
            .map(|n| {
                let heard: Vec<_> = (0..30).map(|m| format!("{n}x{m}{:я<50}", "")).collect();
                json!({"word": format!("w{n}"), "heard": heard})
            })
            .collect();
        let file = json!({ "words": words }).to_string();
        std::fs::write(mac.folder.path().join("dictionary.json"), file).unwrap();
        let (mut all, mut what) = (Vec::new(), json!({}));
        loop {
            let page = mac.call("list_words", what.clone()).content;
            assert!(page.to_string().chars().count() <= 20_000);
            assert_eq!(page["total"], 500);
            let part = page["words"].as_array().unwrap();
            assert!(!part.is_empty());
            all.extend_from_slice(part);
            if page["more"] == false {
                break;
            }
            what = json!({"next": page["next"]});
        }
        assert_eq!(all, words);
        let two = mac.call("list_words", json!({"limit": 2}));
        assert_eq!(two.content["words"].as_array().unwrap().len(), 2);
        for wrong in [
            json!({"limit": 0}),
            json!({"limit": 101}),
            json!({"next": "w500"}),
        ] {
            assert!(mac.call("list_words", wrong).is_error);
        }
    }

    #[test]
    fn takes_only_the_arguments_it_knows() {
        let mut mac = Mac::new();
        let before = mac.words();
        for (tool, arguments) in [
            ("add_word", json!({})),
            ("add_word", json!({"word": 5})),
            ("add_word", json!({"word": "Voyk", "heard": "воин"})),
            ("add_word", json!({"word": "Voyk", "heard": null})),
            ("add_word", json!({"word": "Voyk", "heard": [null]})),
            ("add_word", json!({"word": "Voyk", "path": "/etc"})),
            ("list_words", json!({"limit": "5"})),
            ("list_words", json!({"next": null})),
            ("list_words", json!({"path": "/etc"})),
            ("find_dictations", json!({"day": "tomorrow"})),
            ("find_dictations", json!({"day": "today", "limit": -1})),
            ("find_dictations", json!({"day": "today", "limit": 1.5})),
            ("find_dictations", json!({"day": "today", "limit": "5"})),
            ("find_dictations", json!({"day": "today", "sql": "x"})),
            ("find_dictations", json!({"day": "today", "words": null})),
            ("check_for_update", json!({"url": "https://example.com"})),
            ("update", json!({"version": "1.0.0"})),
        ] {
            let answer = mac.call(tool, arguments.clone());
            assert_eq!(answer, Answer::error(WRONG_ARGUMENTS), "{tool} {arguments}");
        }
        assert_eq!(mac.words(), before);
        assert_eq!(mac.releases.looks.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn after_an_update_it_asks_for_a_new_connection() {
        let folder = tempfile::tempdir().unwrap();
        let build = version::own().build.unwrap();
        let same = crate::release::tests::made_up_app(folder.path(), "1.0.0", build);
        let mut mac = Mac::with(Some(same));
        assert!(!mac.call("add_word", json!({"word": "Voyk"})).is_error);
        crate::release::tests::made_up_app(folder.path(), "9.0.0", build + 1);
        let answer = mac.call("add_word", json!({"word": "Orvaigen"}));
        assert_eq!(answer, Answer::error(REPLACED));
        assert!(!mac.words().contains("Orvaigen"));
    }

    #[test]
    fn a_failed_check_is_an_error() {
        let mut mac = Mac::new();
        mac.releases.offline.store(true, Ordering::SeqCst);
        let answer = mac.call("check_for_update", json!({}));
        assert!(answer.is_error);
        assert_eq!(answer.content["state"], "failed");
        // Not an app, so there is nothing to replace.
        assert!(mac.call("update", json!({})).is_error);
    }
}
