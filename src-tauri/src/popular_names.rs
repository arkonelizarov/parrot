//! Well-known names that dictation should get right without the user adding them:
//! "GitHub", "iPhone". The list is on GitHub, in `popular/` of Parrot's repository, and
//! is downloaded only when the user clicks for it. What is in it goes into other apps
//! with the dictated text, so it's taken only if our key has signed it, whole or not at
//! all. The user's own words are in another file and come first.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use log::{info, warn};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::dictionary::{DictionaryWord, ExactNames};
use crate::settings_file;

const FILE: &str = "popular-names.json";
/// What our key signs besides updates has to say what it is.
const PURPOSE: &str = "parrot-popular-names";

const MAX_BYTES: usize = 256 * 1024;
const MAX_NAMES: usize = 1000;
const MAX_HEARD: usize = 10;
const MAX_CHARS: usize = 40;

/// Why there is no new list. The window has a text for each.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Refused {
    /// GitHub didn't give it.
    Offline,
    /// It isn't ours, or not as it should be, or older than the one before.
    Wrong,
    NotSaved,
}

impl From<Refused> for String {
    fn from(why: Refused) -> Self {
        match why {
            Refused::Offline => "offline",
            Refused::Wrong => "wrong",
            Refused::NotSaved => "not-saved",
        }
        .into()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    purpose: String,
    /// Higher with every change, so that nobody can bring back an old list.
    number: u64,
    names: Vec<Name>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Name {
    word: String,
    heard: Vec<String>,
}

/// A list that has passed every check.
#[derive(Debug)]
struct Checked {
    number: u64,
    count: usize,
    names: ExactNames,
}

/// The first line of `file` is the signature of all that follows it.
fn check(file: &str) -> Result<Checked, &'static str> {
    if file.len() > MAX_BYTES {
        return Err("it is too big");
    }
    let (signature, list) = file.split_once('\n').ok_or("it has no signature")?;
    check_signature(list, signature)?;
    check_list(list)
}

#[cfg(target_os = "macos")]
fn check_signature(list: &str, signature: &str) -> Result<(), &'static str> {
    crate::release::check_our_signature(list.as_bytes(), signature)
        .map_err(|_| "it isn't signed with Parrot's key")
}

/// Parrot is released only for macOS, and so is what checks its signatures.
#[cfg(not(target_os = "macos"))]
fn check_signature(_list: &str, _signature: &str) -> Result<(), &'static str> {
    Err("signatures can't be checked on this system")
}

fn check_list(list: &str) -> Result<Checked, &'static str> {
    let List {
        purpose,
        number,
        names,
    } = serde_json::from_str(list).map_err(|_| "it can't be read")?;
    if purpose != PURPOSE {
        return Err("it is for something else");
    }
    if names.is_empty() || names.len() > MAX_NAMES {
        return Err("it has no names or too many");
    }
    for Name { word, heard } in &names {
        if heard.is_empty() || heard.len() > MAX_HEARD {
            return Err("a name is heard as nothing or as too much");
        }
        if !std::iter::once(word)
            .chain(heard)
            .all(|text| is_plain(text))
        {
            return Err("it has something that is no name");
        }
    }
    let names: Vec<DictionaryWord> = names
        .into_iter()
        .map(|Name { word, heard }| DictionaryWord { word, heard })
        .collect();
    Ok(Checked {
        number,
        count: names.len(),
        names: ExactNames::new(&names).ok_or("two names are the same or heard the same")?,
    })
}

/// Latin and Russian letters, numbers and a few signs, with single spaces between them.
/// All else is refused, characters that can't be seen or turn the text around included.
fn is_plain(text: &str) -> bool {
    let allowed = |c: char| {
        c.is_ascii_alphanumeric()
            || matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё')
            || " .-+&'/".contains(c)
    };
    text.chars().count() <= MAX_CHARS
        && text.chars().all(allowed)
        && text.split(' ').all(|part| !part.is_empty())
}

/// What is on the disk.
#[derive(Serialize, Deserialize, Default)]
struct Kept {
    /// The highest number so far. It stays when the list is removed.
    number: u64,
    /// The list as it was downloaded, checked again with every start.
    list: Option<String>,
}

#[derive(Default)]
struct Current {
    number: u64,
    count: usize,
    names: Arc<ExactNames>,
}

pub struct PopularNames {
    path: PathBuf,
    current: Mutex<Current>,
}

impl PopularNames {
    fn open(path: PathBuf) -> Self {
        let current = match std::fs::read(&path) {
            Ok(bytes) => Self::from_disk(&bytes).unwrap_or_else(|e| {
                warn!("The popular names are left out: {e}");
                Current::default()
            }),
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    warn!("Could not read the popular names: {e}");
                }
                Current::default()
            }
        };
        Self {
            path,
            current: Mutex::new(current),
        }
    }

    fn from_disk(bytes: &[u8]) -> Result<Current, &'static str> {
        let kept: Kept = serde_json::from_slice(bytes).map_err(|_| "the file is damaged")?;
        let mut current = Current {
            number: kept.number,
            ..Current::default()
        };
        match kept.list.as_deref().map(check) {
            Some(Ok(list)) => {
                current.number = current.number.max(list.number);
                current.count = list.count;
                current.names = Arc::new(list.names);
            }
            Some(Err(e)) => warn!("The popular names are left out: {e}"),
            None => {}
        }
        Ok(current)
    }

    fn current(&self) -> MutexGuard<'_, Current> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Puts `file` in the place of the list there is, which stays if this fails.
    fn take(&self, file: &[u8]) -> Result<usize, Refused> {
        let wrong = |e| {
            warn!("The list of popular names wasn't taken: {e}");
            Refused::Wrong
        };
        let file = std::str::from_utf8(file).map_err(|_| wrong("it isn't text"))?;
        let list = check(file).map_err(wrong)?;
        let mut current = self.current();
        if list.number < current.number {
            return Err(wrong("it is older than the one before"));
        }
        self.write(list.number, Some(file.to_string()))?;
        info!("Took {} popular names, list {}", list.count, list.number);
        *current = Current {
            number: list.number,
            count: list.count,
            names: Arc::new(list.names),
        };
        Ok(list.count)
    }

    fn remove(&self) -> Result<(), Refused> {
        let mut current = self.current();
        self.write(current.number, None)?;
        *current = Current {
            number: current.number,
            ..Current::default()
        };
        Ok(())
    }

    fn write(&self, number: u64, list: Option<String>) -> Result<(), Refused> {
        serde_json::to_vec(&Kept { number, list })
            .map_err(io::Error::from)
            .and_then(|bytes| settings_file::write(&self.path, &bytes))
            .map_err(|e| {
                warn!("Could not save the popular names: {e}");
                Refused::NotSaved
            })
    }
}

/// Reads the list, when Parrot starts.
pub fn open(app: &AppHandle) {
    match crate::portable::resolve_app_data(app, FILE) {
        Ok(path) => {
            app.manage(PopularNames::open(path));
        }
        Err(e) => warn!("There is no place for the popular names: {e}"),
    }
}

pub fn names(app: &AppHandle) -> Arc<ExactNames> {
    app.try_state::<PopularNames>()
        .map(|popular| popular.current().names.clone())
        .unwrap_or_default()
}

/// Nothing about the user or their words is in the request, and it's not sent on to
/// another address.
#[cfg(target_os = "macos")]
async fn download() -> io::Result<Vec<u8>> {
    const ADDRESS: &str =
        "https://raw.githubusercontent.com/arkonelizarov/parrot/main/popular/names.signed";
    let client = reqwest::Client::builder()
        .user_agent("Parrot")
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(crate::updates::CHECK_TIMEOUT)
        .build()
        .map_err(io::Error::other)?;
    let address = reqwest::Url::parse(ADDRESS).map_err(io::Error::other)?;
    crate::release::fetch(&client, address, MAX_BYTES).await
}

#[cfg(not(target_os = "macos"))]
async fn download() -> io::Result<Vec<u8>> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Off the main thread, because it writes to the disk.
async fn change<T: Send + 'static>(
    app: AppHandle,
    change: impl FnOnce(&PopularNames) -> Result<T, Refused> + Send + 'static,
) -> Result<T, String> {
    let changed = tauri::async_runtime::spawn_blocking(move || {
        let popular = app.try_state::<PopularNames>().ok_or(Refused::NotSaved)?;
        change(&popular)
    });
    let changed = changed.await.unwrap_or(Err(Refused::NotSaved));
    changed.map_err(String::from)
}

/// How many popular names there are. None before the user downloads the list.
#[tauri::command]
#[specta::specta]
pub fn count_popular_names(app: AppHandle) -> u32 {
    app.try_state::<PopularNames>()
        .map_or(0, |popular| popular.current().count as u32)
}

/// Only for the click on the button. Returns how many names there are now.
#[tauri::command]
#[specta::specta]
pub async fn download_popular_names(app: AppHandle) -> Result<u32, String> {
    let file = download().await.map_err(|e| {
        warn!("Could not download the popular names: {e}");
        String::from(Refused::Offline)
    })?;
    change(app, move |popular| {
        popular.take(&file).map(|count| count as u32)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remove_popular_names(app: AppHandle) -> Result<(), String> {
    change(app, PopularNames::remove).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dictionary::apply;
    use serde_json::{json, Value};

    const OURS: &str = include_str!("../../popular/names.json");

    fn list(names: Value) -> String {
        json!({ "purpose": PURPOSE, "number": 1, "names": names }).to_string()
    }

    fn ours() -> Checked {
        check_list(OURS).unwrap()
    }

    #[test]
    fn ordinary_words_stay_as_they_are() {
        // The brand itself, and nothing else, even among the common words.
        const BRANDS: &[&str] = &["твиттер", "твиттере", "фейсбук", "фейсбуке"];
        let names = ours().names;
        let mut checked = 0;
        for words in [
            include_str!("../../popular/tests/common-ru.txt"),
            include_str!("../../popular/tests/common-en.txt"),
            include_str!("../../popular/tests/not-names.txt"),
        ] {
            for word in words.lines().filter(|word| !word.starts_with('#')) {
                checked += 1;
                if !BRANDS.contains(&word) {
                    assert_eq!(apply(word, &[], &names), word);
                }
            }
        }
        assert!(checked > 60_000);
    }

    #[test]
    fn what_was_once_taken_for_a_name_stays() {
        let names = ours().names;
        for text in [
            "убери",
            "уберу",
            "выйти",
            "with",
            "Убери это и попробуй выйти",
            "Come with me",
            "серия",
            "теория",
            "редис",
            "канва",
            "сафари",
            "курсор",
            "кодекс",
        ] {
            assert_eq!(apply(text, &[], &names), text);
        }
    }

    #[test]
    fn our_list_writes_names() {
        let list = ours();
        assert!(list.count > 100);
        assert_eq!(
            apply(
                "Залей на гитхаб, скинь в слак и открой клод код на айфоне",
                &[],
                &list.names
            ),
            "Залей на GitHub, скинь в Slack и открой Claude Code на iPhone"
        );
    }

    #[test]
    fn a_list_is_taken_whole_or_not_at_all() {
        let good = json!({ "word": "Wi-Fi", "heard": ["вай фай"] });
        assert_eq!(check_list(&list(json!([good]))).unwrap().count, 1);
        let long = "ы".repeat(MAX_CHARS + 1);
        let many = |n: usize| -> Vec<String> { (0..n).map(|n| format!("ы{n}")).collect() };
        let with = |heard: &str| json!({ "word": "Voyk", "heard": [heard] });
        for wrong in [
            with(""),
            with(" "),
            with("а  б"),
            with(" а"),
            with("а "),
            with("..."),
            with(&long),
            with("а\nб"),
            with("а\tб"),
            with("а\u{200b}б"),
            with("а\u{202e}б"),
            with("а\u{a0}б"),
            with("и\u{306}"),
            with("<а>"),
            with("а,б"),
            with("ａ"),
            // Another name is heard like that.
            with("Вай-фай"),
            json!({ "word": "wi-fi", "heard": ["ы"] }),
            json!({ "word": "a\u{7}", "heard": ["ы"] }),
            json!({ "word": long, "heard": ["ы"] }),
            json!({ "word": "Voyk", "heard": [] }),
            json!({ "word": "Voyk", "heard": many(MAX_HEARD + 1) }),
            json!({ "word": "Voyk" }),
            json!({ "word": "Voyk", "heard": ["ы"], "more": 1 }),
        ] {
            let refused = check_list(&list(json!([good, wrong])));
            assert!(refused.is_err(), "{wrong}");
        }
        let names = |count: usize| -> Value {
            let name = |n| json!({ "word": format!("v{n}"), "heard": [format!("ы{n}")] });
            (0..count).map(name).collect()
        };
        assert!(check_list(&list(names(MAX_NAMES))).is_ok());
        assert!(check_list(&list(names(MAX_NAMES + 1))).is_err());
        assert!(check_list(&list(json!([]))).is_err());
        let other = json!({ "purpose": "update", "number": 1, "names": [good] });
        assert!(check_list(&other.to_string()).is_err());
        assert!(check(&"a".repeat(MAX_BYTES + 1)).is_err());
    }

    #[cfg(target_os = "macos")]
    mod signed {
        use super::*;
        use std::fs;

        const SIGNED: &str = include_str!("../../popular/names.signed");

        /// Takes `number` for the highest so far.
        fn popular(number: u64) -> (tempfile::TempDir, PopularNames) {
            let folder = tempfile::tempdir().unwrap();
            let popular = PopularNames::open(folder.path().join(FILE));
            popular.current().number = number;
            (folder, popular)
        }

        fn again(popular: &PopularNames) -> PopularNames {
            PopularNames::open(popular.path.clone())
        }

        #[test]
        fn the_signed_list_is_the_one_we_test() {
            assert_eq!(SIGNED.split_once('\n').unwrap().1, OURS);
            assert!(SIGNED.len() < MAX_BYTES);
            check(SIGNED).unwrap();
        }

        #[test]
        fn the_list_is_there_after_the_next_start_until_it_is_removed() {
            let (folder, popular) = popular(0);
            let count = popular.take(SIGNED.as_bytes()).unwrap();
            assert_eq!(count, ours().count);
            let next = again(&popular);
            assert_eq!(next.current().count, count);
            assert_eq!(*next.current().names, ours().names);
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = fs::metadata(&next.path).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o600);
            }
            next.remove().unwrap();
            assert_eq!(next.current().count, 0);
            assert_eq!(*next.current().names, ExactNames::default());
            let next = again(&next);
            assert_eq!(next.current().count, 0);
            assert_eq!(next.current().number, 1);
            // Nothing else is touched or left behind.
            assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
        }

        #[test]
        fn only_what_our_key_signed_is_taken() {
            let (_folder, popular) = popular(0);
            popular.take(SIGNED.as_bytes()).unwrap();
            let before = fs::read(&popular.path).unwrap();
            let changed = SIGNED.replace("\"GitHub\"", "\"GitLub\"");
            assert_ne!(changed, SIGNED);
            let (signature, _) = SIGNED.split_once('\n').unwrap();
            for wrong in [
                changed.as_str(),
                OURS,
                "",
                "\n",
                &format!("{SIGNED}\n"),
                &format!("\n{OURS}"),
                &format!("{signature}\n"),
            ] {
                assert_eq!(popular.take(wrong.as_bytes()), Err(Refused::Wrong));
            }
            assert_eq!(popular.take(&[0xff, b'\n']), Err(Refused::Wrong));
            assert_eq!(fs::read(&popular.path).unwrap(), before);
            assert_eq!(popular.current().count, ours().count);
        }

        #[test]
        fn an_older_list_does_not_come_back() {
            let (_folder, popular) = popular(2);
            assert_eq!(popular.take(SIGNED.as_bytes()), Err(Refused::Wrong));
            // Not after the newer one was removed either.
            popular.remove().unwrap();
            let next = again(&popular);
            assert_eq!(next.take(SIGNED.as_bytes()), Err(Refused::Wrong));
        }

        #[test]
        fn a_list_that_cannot_be_saved_changes_nothing() {
            let (folder, popular) = popular(0);
            let in_the_way = folder.path().join("file");
            fs::write(&in_the_way, "").unwrap();
            let popular = PopularNames {
                path: in_the_way.join(FILE),
                ..popular
            };
            assert_eq!(popular.take(SIGNED.as_bytes()), Err(Refused::NotSaved));
            assert_eq!(popular.current().count, 0);
        }

        #[test]
        fn a_changed_file_on_the_disk_is_left_out() {
            let (_folder, popular) = popular(0);
            popular.take(SIGNED.as_bytes()).unwrap();
            let good = fs::read_to_string(&popular.path).unwrap();
            for damaged in [good.replace("GitHub", "GitLub"), "{".into(), "".into()] {
                fs::write(&popular.path, damaged).unwrap();
                assert_eq!(again(&popular).current().count, 0);
            }
        }
    }
}
