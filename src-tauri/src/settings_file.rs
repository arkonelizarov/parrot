//! The settings on the disk. A change is written aside and then put in place, so the
//! file is never half of one. A damaged file is kept next to the new one, because it
//! may be all that is left of what the user set up.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use log::{info, warn};
use serde_json::{Map, Value};

/// Where the settings are in the file. Other keys in it are left alone.
const KEY: &str = "settings";
/// Up to 0.1.6, and on other systems still, the AI keys are in the settings.
const AI_KEYS: &str = "\"post_process_api_keys\"";

pub struct SettingsFile {
    path: PathBuf,
    damaged: bool,
    content: Mutex<Content>,
}

struct Content {
    values: Map<String, Value>,
    /// Whether the file has these values.
    saved: bool,
    /// Off for a damaged file that couldn't be moved away: it must not be lost.
    may_write: bool,
}

impl SettingsFile {
    pub fn open(path: PathBuf) -> Self {
        let mut may_write = true;
        let (values, damaged) = match read(&path) {
            Ok(Some(values)) => (values, false),
            // Without new settings, what the last start set aside still counts.
            Ok(None) => (Map::new(), aside(&path, 1).symlink_metadata().is_ok()),
            Err(e) => {
                warn!("The settings file is damaged: {e}");
                match set_aside(&path) {
                    Ok(kept) => info!("The damaged settings are in {}", kept.display()),
                    Err(e) => {
                        warn!("Could not set the damaged settings aside: {e}");
                        may_write = false;
                    }
                }
                (Map::new(), true)
            }
        };
        Self {
            path,
            damaged,
            content: Mutex::new(Content {
                saved: !values.is_empty(),
                values,
                may_write,
            }),
        }
    }

    /// Whether what the user set up couldn't be read when Parrot started.
    pub fn was_damaged(&self) -> bool {
        self.damaged
    }

    /// Whether a damaged file was moved out of the way.
    pub fn was_set_aside(&self) -> bool {
        self.damaged && self.lock().may_write
    }

    /// Whether the file has the settings that hold now.
    pub fn is_saved(&self) -> bool {
        self.lock().saved
    }

    fn lock(&self) -> MutexGuard<'_, Content> {
        self.content.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `None` if there are no settings yet.
    pub fn get(&self) -> Option<Value> {
        self.lock().values.get(KEY).cloned()
    }

    /// The new settings hold for this run even if they can't be written. Returns
    /// whether something was written.
    pub fn set(&self, settings: Value) -> io::Result<bool> {
        let mut content = self.lock();
        if content.saved && content.values.get(KEY) == Some(&settings) {
            return Ok(false);
        }
        content.values.insert(KEY.to_string(), settings);
        content.saved = false;
        if !content.may_write {
            return Err(io::Error::other("the damaged file is in the way"));
        }
        write(&self.path, &serde_json::to_vec_pretty(&content.values)?)?;
        content.saved = true;
        Ok(true)
    }
}

/// `None` if there is no file. One without settings in it counts as damaged.
fn read(path: &Path) -> io::Result<Option<Map<String, Value>>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    // The error says where it went wrong, but nothing of what is in the file.
    let values: Map<String, Value> = serde_json::from_slice(&bytes).map_err(|e| {
        io::Error::other(format!(
            "{:?} in line {}, column {}",
            e.classify(),
            e.line(),
            e.column()
        ))
    })?;
    if !values.get(KEY).is_some_and(Value::is_object) {
        return Err(io::Error::other("there are no settings in it"));
    }
    Ok(Some(values))
}

fn aside(path: &Path, number: u32) -> PathBuf {
    path.with_extension(format!("damaged-{number}.json"))
}

/// Never over one that was set aside before, and without the AI keys.
pub fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let aside = (1..)
        .map(|number| aside(path, number))
        .find(|aside| aside.symlink_metadata().is_err())
        .ok_or_else(|| io::Error::other("no name is free"))?;
    let bytes = fs::read(path)?;
    let without_keys = without_ai_keys(&bytes);
    if without_keys.len() == bytes.len() {
        fs::rename(path, &aside)?;
        return Ok(aside);
    }
    let kept = create(&aside)
        .and_then(|mut file| {
            file.write_all(&without_keys)?;
            file.sync_all()
        })
        .and_then(|()| fs::remove_file(path));
    if let Err(e) = kept {
        let _ = fs::remove_file(&aside);
        return Err(e);
    }
    Ok(aside)
}

/// Cuts out the AI keys, up to the end of the object they are in, or of the file if
/// that has no end. The file can't be read as JSON, so this goes by its characters.
fn without_ai_keys(bytes: &[u8]) -> Vec<u8> {
    let mut left = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while let Some(at) = rest
        .windows(AI_KEYS.len())
        .position(|part| part == AI_KEYS.as_bytes())
    {
        left.extend_from_slice(&rest[..at]);
        rest = after_object(&rest[at + AI_KEYS.len()..]);
    }
    left.extend_from_slice(rest);
    left
}

fn after_object(bytes: &[u8]) -> &[u8] {
    let (mut in_text, mut escaped) = (false, false);
    for (at, byte) in bytes.iter().enumerate() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' if in_text => escaped = true,
            b'"' => in_text = !in_text,
            b'}' if !in_text => return &bytes[at + 1..],
            _ => {}
        }
    }
    &[]
}

pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let aside = path.with_extension("json.new");
    let written = create(&aside)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            // On the disk before it takes the place of the old one.
            file.sync_all()
        })
        .and_then(|()| fs::rename(&aside, path));
    if written.is_err() {
        let _ = fs::remove_file(&aside);
    }
    written
}

/// Closed to other users of the computer from the start.
fn create(path: &Path) -> io::Result<File> {
    // Left over if Parrot was stopped while it wrote.
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn folder_and_path() -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings_store.json");
        (folder, path)
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_change_is_there_after_the_next_start() {
        let (folder, path) = folder_and_path();
        let file = SettingsFile::open(path.clone());
        assert!(!file.was_damaged());
        assert_eq!(file.get(), None);

        let settings = json!({ "autostart_enabled": false });
        assert!(file.set(settings.clone()).unwrap());
        assert!(!file.set(settings.clone()).unwrap());

        let file = SettingsFile::open(path);
        assert!(!file.was_damaged());
        assert_eq!(file.get(), Some(settings));
        assert_eq!(names(folder.path()), ["settings_store.json"]);
    }

    #[cfg(unix)]
    #[test]
    fn it_is_closed_to_others_from_the_start() {
        use std::os::unix::fs::PermissionsExt;
        let (_folder, path) = folder_and_path();
        SettingsFile::open(path.clone()).set(json!({})).unwrap();
        let mode = fs::metadata(path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn what_else_is_in_the_file_stays() {
        let (_folder, path) = folder_and_path();
        fs::write(&path, r#"{"settings":{"a":1},"other":2}"#).unwrap();
        SettingsFile::open(path.clone())
            .set(json!({ "a": 3 }))
            .unwrap();
        let values: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(values, json!({ "settings": { "a": 3 }, "other": 2 }));
    }

    #[test]
    fn a_damaged_file_is_kept_and_never_overwritten() {
        let (folder, path) = folder_and_path();
        let damaged = [
            r#"{"settings":{"auto_upd"#,
            "",
            "[]",
            r#"{"settings":"none"}"#,
            "{}",
        ];
        for (n, text) in damaged.iter().enumerate() {
            fs::write(&path, text).unwrap();
            let file = SettingsFile::open(path.clone());
            assert!(file.was_damaged(), "{text}");
            assert_eq!(file.get(), None);
            file.set(json!({ "a": n })).unwrap();
            let kept = path.with_extension(format!("damaged-{}.json", n + 1));
            assert_eq!(&fs::read_to_string(kept).unwrap(), text);
            assert!(!SettingsFile::open(path.clone()).was_damaged());
        }
        assert_eq!(names(folder.path()).len(), damaged.len() + 1);
    }

    #[test]
    fn a_damaged_file_counts_until_there_are_new_settings() {
        let (_folder, path) = folder_and_path();
        fs::write(&path, "{").unwrap();
        assert!(SettingsFile::open(path.clone()).was_set_aside());
        // That start couldn't write anything.
        let next = SettingsFile::open(path.clone());
        assert!(next.was_damaged() && next.was_set_aside() && !next.is_saved());
        next.set(serde_json::json!({ "a": 1 })).unwrap();
        assert!(next.is_saved());
        assert!(!SettingsFile::open(path).was_damaged());
    }

    #[test]
    fn no_ai_key_is_left_in_a_damaged_file() {
        let damaged = [
            // Cut off after the keys, and in the middle of them.
            r#"{"settings":{"a":1,"post_process_api_keys":{"openai":"sk-}\"secret"},"b":2"#,
            r#"{"settings":{"a":1,"post_process_api_keys":{"openai":"sk-secr"#,
        ];
        for text in damaged {
            let (folder, path) = folder_and_path();
            fs::write(&path, text).unwrap();
            assert!(SettingsFile::open(path.clone()).was_set_aside());
            let kept = fs::read_to_string(path.with_extension("damaged-1.json")).unwrap();
            assert!(kept.starts_with(r#"{"settings":{"a":1,"#), "{kept}");
            assert!(!kept.contains("sk-") && !kept.contains("secr"), "{kept}");
            assert_eq!(kept.contains(r#""b":2"#), text.contains(r#""b":2"#));
            assert_eq!(names(folder.path()).len(), 1);
        }
    }

    /// Stands in for a full disk: the new file can't be made.
    #[test]
    fn the_old_settings_stay_if_the_new_ones_cannot_be_written() {
        let (folder, path) = folder_and_path();
        let file = SettingsFile::open(path.clone());
        file.set(json!({ "a": 1 })).unwrap();

        let in_the_way = path.with_extension("json.new");
        fs::create_dir(&in_the_way).unwrap();
        assert!(file.set(json!({ "a": 2 })).is_err());
        // They hold until Parrot quits, and are written once that works again.
        assert_eq!(file.get(), Some(json!({ "a": 2 })));
        assert_eq!(
            SettingsFile::open(path.clone()).get(),
            Some(json!({ "a": 1 }))
        );

        fs::remove_dir(&in_the_way).unwrap();
        assert!(file.set(json!({ "a": 2 })).unwrap());
        assert_eq!(SettingsFile::open(path).get(), Some(json!({ "a": 2 })));
        assert_eq!(names(folder.path()), ["settings_store.json"]);
    }

    #[test]
    fn whatever_is_in_the_file_is_either_read_or_kept() {
        let mut random = crate::random_test_data::Random::new();
        let good = br#"{"settings":{"auto_update":false,"bindings":{"a":[1,2,{"b":null}]}}}"#;
        for _ in 0..300 {
            let (_folder, path) = folder_and_path();
            let bytes = random.damage(good);
            fs::write(&path, &bytes).unwrap();
            let file = SettingsFile::open(path.clone());
            if file.was_damaged() {
                let kept = path.with_extension("damaged-1.json");
                assert_eq!(fs::read(kept).unwrap(), bytes, "{random:?}");
            } else {
                assert!(file.get().is_some_and(|s| s.is_object()), "{random:?}");
            }
        }
    }
}
