//! The user's words on the disk, in a file of their own, because more than one process
//! may change them. Every change takes the lock, reads the file anew, changes only what
//! it's about and puts the new file in place, so no change is lost and the file is
//! never half of one.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use log::{debug, info, warn};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

use crate::dictionary::{self, DictionaryWord};
use crate::notices::{self, Notice, NoticeCode, NoticeSource};
use crate::{settings, settings_file};

const FILE: &str = "dictionary.json";
/// A change takes milliseconds.
const LOCK_WAIT: Duration = Duration::from_secs(2);

#[derive(Serialize, Deserialize)]
struct Content {
    words: Vec<DictionaryWord>,
}

/// `None` if there is no file yet. What isn't a word, as after a change by hand, is
/// left out. A damaged file is `InvalidData`.
fn read(path: &Path) -> io::Result<Option<Vec<DictionaryWord>>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    // Without the words, which the error of serde may quote.
    let content: Content = serde_json::from_slice(&bytes).map_err(|e| {
        let place = format!("damaged in line {}, column {}", e.line(), e.column());
        io::Error::new(io::ErrorKind::InvalidData, place)
    })?;
    Ok(Some(dictionary::usable(content.words)))
}

fn write(path: &Path, words: &[DictionaryWord]) -> io::Result<()> {
    let content = Content {
        words: words.to_vec(),
    };
    settings_file::write(path, &serde_json::to_vec_pretty(&content)?)
}

/// Held until it's dropped, and let go by the system if the process ends.
fn lock(path: &Path) -> io::Result<File> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(path.with_extension("lock"))?;
    let started = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::Error(e)) => return Err(e),
            Err(TryLockError::WouldBlock) if started.elapsed() >= LOCK_WAIT => {
                return Err(io::ErrorKind::TimedOut.into());
            }
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

/// Why a change wasn't made. The window has a text for each.
fn failed(e: io::Error) -> String {
    warn!("Could not change the dictionary: {e}");
    "failed".into()
}

pub struct DictionaryFile {
    path: PathBuf,
    /// The words when the file was last read, for when it can't be.
    known: Mutex<Vec<DictionaryWord>>,
    /// Whether this start found the file damaged and set it aside.
    reset: bool,
}

impl DictionaryFile {
    /// Makes the file if there is none, and takes over `from_settings`, where the words
    /// were up to 1.1.0. Returns whether they are safe in the file.
    fn open(path: PathBuf, from_settings: Vec<DictionaryWord>) -> (Self, bool) {
        let from_settings = dictionary::usable(from_settings);
        let mut file = Self {
            path,
            known: Mutex::new(Vec::new()),
            reset: false,
        };
        let there = matches!(read(&file.path), Ok(Some(_)));
        if there && from_settings.is_empty() {
            file.words();
            return (file, true);
        }
        let taken = file.change_and_tell(|words| {
            // Known words only get what they are also heard as.
            words.extend(from_settings.iter().cloned());
            Ok(())
        });
        match taken {
            Ok(reset) => {
                file.reset = reset;
                (file, true)
            }
            Err(e) => {
                warn!("The dictionary stays in the settings: {e}");
                let mut words = file.words();
                words.extend(from_settings);
                *file.known() = dictionary::usable(words);
                (file, false)
            }
        }
    }

    fn known(&self) -> MutexGuard<'_, Vec<DictionaryWord>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn words(&self) -> Vec<DictionaryWord> {
        match read(&self.path) {
            Ok(Some(words)) => self.known().clone_from(&words),
            Ok(None) => {}
            Err(e) => debug!("Could not read the dictionary: {e}"),
        }
        self.known().clone()
    }

    fn change(
        &self,
        change: impl FnOnce(&mut Vec<DictionaryWord>) -> Result<(), String>,
    ) -> Result<Vec<DictionaryWord>, String> {
        self.change_and_tell(change)?;
        Ok(self.known().clone())
    }

    /// Returns whether a damaged file had to be set aside for it.
    fn change_and_tell(
        &self,
        change: impl FnOnce(&mut Vec<DictionaryWord>) -> Result<(), String>,
    ) -> Result<bool, String> {
        let _lock = lock(&self.path).map_err(failed)?;
        let (mut words, reset) = match read(&self.path) {
            Ok(Some(words)) => (words, false),
            Ok(None) => (self.known().clone(), false),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                warn!("The dictionary is {e}");
                let kept = settings_file::set_aside(&self.path).map_err(failed)?;
                info!("The damaged dictionary is in {}", kept.display());
                (self.known().clone(), true)
            }
            Err(e) => return Err(failed(e)),
        };
        change(&mut words)?;
        let words = dictionary::tidy(words)?;
        write(&self.path, &words).map_err(failed)?;
        *self.known() = words;
        Ok(reset)
    }
}

/// Opened with the first look at the words, which can come from any thread.
fn file(app: &AppHandle) -> State<'_, DictionaryFile> {
    static OPENING: Mutex<()> = Mutex::new(());
    if app.try_state::<DictionaryFile>().is_none() {
        let _opening = OPENING.lock().unwrap_or_else(PoisonError::into_inner);
        if app.try_state::<DictionaryFile>().is_none() {
            let path = crate::portable::resolve_app_data(app, FILE)
                .expect("there is a folder for the app's data");
            let mut settings = settings::get_settings(app);
            let old = std::mem::take(&mut settings.dictionary);
            let had_words = !old.is_empty();
            let (file, taken) = DictionaryFile::open(path, old);
            app.manage(file);
            if had_words && taken {
                settings::write_settings(app, settings);
            }
        }
    }
    app.state()
}

/// The words as they are on the disk now.
pub fn words(app: &AppHandle) -> Vec<DictionaryWord> {
    file(app).words()
}

/// Opens the dictionary, and tells the user if their words were lost. Once, when Parrot
/// has started.
pub fn report_problems(app: &AppHandle) {
    if file(app).reset {
        notices::raise(
            app,
            Notice::new(NoticeCode::DictionaryReset, NoticeSource::Dictionary),
        );
    }
}

/// What Claude added.
#[cfg(target_os = "macos")]
#[derive(Debug, PartialEq)]
pub struct Added {
    /// The word as it is in the file now.
    pub entry: DictionaryWord,
    pub is_new: bool,
    pub is_changed: bool,
}

/// The words, for a process that isn't the app.
#[cfg(target_os = "macos")]
pub fn words_from_outside(folder: &Path) -> Result<Vec<DictionaryWord>, String> {
    match read(&folder.join(FILE)) {
        Ok(Some(words)) => Ok(words),
        Ok(None) => Err("not-yet".into()),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => Err("damaged".into()),
        Err(_) => Err("failed".into()),
    }
}

/// Adds a word from a process that isn't the app. A known word keeps its spelling, and
/// nothing is taken away. The file must be there and whole: making it, and setting a
/// damaged one aside, is left to the app, which tells the user.
#[cfg(target_os = "macos")]
pub fn add_from_outside(
    folder: &Path,
    entry: DictionaryWord,
    is_allowed: impl Fn() -> bool,
) -> Result<Added, String> {
    if !entry
        .heard
        .iter()
        .all(|heard| dictionary::can_be_said(heard))
    {
        return Err("not-a-word".into());
    }
    let path = folder.join(FILE);
    let words = || words_from_outside(folder);
    // Before the lock, which would make the folder.
    words()?;
    let failed = |_| "failed".to_string();
    let _lock = lock(&path).map_err(failed)?;
    // The wait may have been long.
    if !is_allowed() {
        return Err("no-access".into());
    }
    let before = words()?;
    let mut after = before.clone();
    let at = dictionary::add_to(&mut after, entry)?;
    let word = after[at].word.clone();
    let after = dictionary::tidy(after)?;
    let is_changed = after != before;
    if is_changed {
        write(&path, &after).map_err(failed)?;
    }
    let there = words()?;
    let at = dictionary::position(&there, &word).ok_or("failed")?;
    Ok(Added {
        entry: there[at].clone(),
        is_new: there.len() > before.len(),
        is_changed,
    })
}

/// Off the main thread, because it may have to wait for another process.
async fn change(
    app: AppHandle,
    change: impl FnOnce(&mut Vec<DictionaryWord>) -> Result<(), String> + Send + 'static,
) -> Result<Vec<DictionaryWord>, String> {
    tauri::async_runtime::spawn_blocking(move || file(&app).change(change))
        .await
        .map_err(|e| failed(io::Error::other(e)))?
}

#[tauri::command]
#[specta::specta]
pub async fn get_dictionary(app: AppHandle) -> Vec<DictionaryWord> {
    words(&app)
}

/// Adds a word, or what a known one is also heard as. Returns all words, as the others do.
#[tauri::command]
#[specta::specta]
pub async fn add_word(
    app: AppHandle,
    entry: DictionaryWord,
) -> Result<Vec<DictionaryWord>, String> {
    change(app, move |words| dictionary::add(words, entry)).await
}

/// Changes only what differs between `before` and `after`.
#[tauri::command]
#[specta::specta]
pub async fn change_word(
    app: AppHandle,
    before: DictionaryWord,
    after: DictionaryWord,
) -> Result<Vec<DictionaryWord>, String> {
    change(app, move |words| dictionary::change(words, &before, after)).await
}

#[tauri::command]
#[specta::specta]
pub async fn remove_word(app: AppHandle, word: String) -> Result<Vec<DictionaryWord>, String> {
    change(app, move |words| {
        dictionary::remove(words, &word);
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn word(word: &str, heard: &[&str]) -> DictionaryWord {
        DictionaryWord {
            word: word.into(),
            heard: heard.iter().map(|heard| heard.to_string()).collect(),
        }
    }

    fn folder_and_path() -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(FILE);
        (folder, path)
    }

    fn open(path: &Path) -> DictionaryFile {
        DictionaryFile::open(path.to_path_buf(), Vec::new()).0
    }

    #[test]
    fn the_words_move_out_of_the_settings() {
        let (_folder, path) = folder_and_path();
        let old = vec![word("Voyk", &["воин"]), word("<unk>", &[])];
        let (file, taken) = DictionaryFile::open(path.clone(), old);
        assert!(taken && !file.reset);
        assert_eq!(file.words(), [word("Voyk", &["воин"])]);

        // Once more, after some time in an older Parrot: nothing is lost on either side.
        file.change(|words| dictionary::add(words, word("Orvaigen", &[])))
            .unwrap();
        let old = vec![word("voyk", &["вой"]), word("Interlink", &[])];
        let (file, taken) = DictionaryFile::open(path, old);
        assert!(taken);
        assert_eq!(
            file.words(),
            [
                word("Orvaigen", &[]),
                word("Voyk", &["воин", "вой"]),
                word("Interlink", &[])
            ]
        );
    }

    #[test]
    fn words_that_cannot_be_written_still_count_and_stay_in_the_settings() {
        let (folder, _) = folder_and_path();
        let in_the_way = folder.path().join("file");
        fs::write(&in_the_way, "").unwrap();
        let old = vec![word("Voyk", &[])];
        let (file, taken) = DictionaryFile::open(in_the_way.join(FILE), old.clone());
        assert!(!taken);
        assert_eq!(file.words(), old);
        assert_eq!(file.change(|_| Ok(())), Err("failed".into()));
    }

    #[test]
    fn a_new_dictionary_is_an_empty_file() {
        let (folder, path) = folder_and_path();
        assert!(open(&path).words().is_empty());
        assert_eq!(read(&path).unwrap(), Some(Vec::new()));
        #[cfg(unix)]
        for entry in fs::read_dir(folder.path()).unwrap() {
            use std::os::unix::fs::PermissionsExt;
            let mode = entry.unwrap().metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        drop(folder);
    }

    #[test]
    fn a_change_by_another_process_counts_at_once() {
        let (_folder, path) = folder_and_path();
        let [one, other] = [open(&path), open(&path)];
        one.change(|words| dictionary::add(words, word("Voyk", &[])))
            .unwrap();
        other
            .change(|words| dictionary::add(words, word("Orvaigen", &[])))
            .unwrap();
        assert_eq!(one.words(), [word("Orvaigen", &[]), word("Voyk", &[])]);
    }

    #[test]
    fn no_change_is_lost_when_many_come_at_once() {
        let (_folder, path) = folder_and_path();
        std::thread::scope(|scope| {
            for writer in 0..4 {
                let path = &path;
                scope.spawn(move || {
                    let file = open(path);
                    for n in 0..10 {
                        let new = word(&format!("w{writer}x{n}"), &[]);
                        // On a slow disk the others may keep it waiting for too long.
                        // Then it says so, and the person can do it again.
                        let started = Instant::now();
                        while let Err(e) = file.change(|words| dictionary::add(words, new.clone()))
                        {
                            assert!(started.elapsed() < Duration::from_secs(60), "{e}");
                        }
                    }
                });
            }
        });
        assert_eq!(open(&path).words().len(), 40);
    }

    #[test]
    fn a_change_waits_for_another_but_not_forever() {
        let (_folder, path) = folder_and_path();
        let file = open(&path);
        let held = lock(&path).unwrap();
        assert_eq!(file.change(|_| Ok(())), Err("failed".into()));
        // Reading needs no lock.
        assert!(file.words().is_empty());
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(200));
                drop(held);
            });
            file.change(|_| Ok(())).unwrap();
        });
    }

    #[test]
    fn a_refused_change_changes_nothing() {
        let (_folder, path) = folder_and_path();
        let file = open(&path);
        file.change(|words| dictionary::add(words, word("Voyk", &["воин"])))
            .unwrap();
        let before = fs::read(&path).unwrap();
        for heard in ["<unk>", "во\u{200b}ин", "воин, вой"] {
            let entry = word("Voyk", &["войка", heard]);
            assert!(file.change(|words| dictionary::add(words, entry)).is_err());
        }
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn claude_adds_and_never_takes_away() {
        let (folder, path) = folder_and_path();
        let add = |new| add_from_outside(folder.path(), new, || true);
        open(&path);
        let voyk = word("Voyk", &["воин"]);
        let added = add(word(" Voyk ", &["воин"])).unwrap();
        assert_eq!((added.is_new, &added.entry), (true, &voyk));
        // The spelling stays, and only what is new is added.
        let added = add(word("VOYK", &["вой", "Воин"])).unwrap();
        assert_eq!((added.is_new, added.is_changed), (false, true));
        assert_eq!(added.entry, word("Voyk", &["воин", "вой"]));
        let before = fs::read(&path).unwrap();
        let added = add(word("voyk", &["вой"])).unwrap();
        assert_eq!((added.is_new, added.is_changed), (false, false));
        // One that is wrong, and nothing is added.
        let long = "x".repeat(61);
        for wrong in ["", " ", "...", "a,b", "<a>", "a\u{200b}b", &long] {
            assert!(add(word("Voyk", &["войка", wrong])).is_err(), "{wrong}");
            assert!(wrong == "a,b" || add(word(wrong, &[])).is_err(), "{wrong}");
        }
        // Access was turned off while it waited.
        let refused = add_from_outside(folder.path(), word("Orvaigen", &[]), || false);
        assert_eq!(refused, Err("no-access".into()));
        assert_eq!(fs::read(&path).unwrap(), before);
        // "й" as one character and as two.
        add(word("Зайка", &[])).unwrap();
        let added = add(word("Заи\u{306}ка", &[])).unwrap();
        assert!(!added.is_new && !added.is_changed);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn claude_neither_makes_nor_repairs_the_file() {
        let (folder, path) = folder_and_path();
        let add = |folder: &Path| add_from_outside(folder, word("Voyk", &[]), || true);
        assert_eq!(add(folder.path()), Err("not-yet".into()));
        let missing = folder.path().join("missing");
        assert_eq!(add(&missing), Err("not-yet".into()));
        assert!(!missing.exists());
        fs::write(&path, "no").unwrap();
        assert_eq!(add(folder.path()), Err("damaged".into()));
        assert_eq!(fs::read(&path).unwrap(), b"no");
    }

    #[test]
    fn a_damaged_file_is_kept_aside() {
        let (folder, path) = folder_and_path();
        fs::write(&path, "{\"words\": [").unwrap();
        let file = open(&path);
        assert!(file.reset);
        assert!(file.words().is_empty());
        let kept = folder.path().join("dictionary.damaged-1.json");
        assert_eq!(fs::read(&kept).unwrap(), b"{\"words\": [");
        assert!(!open(&path).reset);

        // While Parrot runs, it still knows the words, and the next change saves them.
        file.change(|words| dictionary::add(words, word("Voyk", &[])))
            .unwrap();
        fs::write(&path, "no").unwrap();
        assert_eq!(file.words(), [word("Voyk", &[])]);
        file.change(|words| dictionary::add(words, word("Orvaigen", &[])))
            .unwrap();
        assert_eq!(
            read(&path).unwrap().unwrap(),
            [word("Orvaigen", &[]), word("Voyk", &[])]
        );
    }

    #[test]
    fn whatever_is_in_the_file_is_either_read_or_damaged() {
        let (_folder, path) = folder_and_path();
        write(&path, &[word("Voyk", &["воин", "вой"])]).unwrap();
        let good = fs::read(&path).unwrap();
        let mut random = crate::random_test_data::Random::new();
        for _ in 0..500 {
            fs::write(&path, random.damage(&good)).unwrap();
            match read(&path) {
                Ok(words) => {
                    let words = words.unwrap();
                    assert_eq!(dictionary::tidy(words.clone()), Ok(words), "{random:?}");
                }
                Err(e) => assert_eq!(e.kind(), io::ErrorKind::InvalidData, "{random:?}"),
            }
        }
    }
}
