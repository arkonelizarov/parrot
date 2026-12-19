//! Which model files on disk were compared with the catalog. A model can be there
//! without Parrot having downloaded it, so each file is hashed before its first use.
//! What came out is kept, as hashing a model at every start would take seconds, and
//! holds for as long as the file has the same size and modification time.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::UNIX_EPOCH;

use anyhow::Result;
use log::{info, warn};
use serde::{Deserialize, Serialize};

const RECORD: &str = "checked-files.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Checked {
    size: u64,
    /// In nanoseconds since 1970.
    modified: u64,
    sha256: String,
}

pub struct CheckedFiles {
    record: PathBuf,
    files: Mutex<HashMap<PathBuf, Checked>>,
}

impl CheckedFiles {
    pub fn new(models_dir: &Path) -> Self {
        let record = models_dir.join(RECORD);
        let files = fs::read(&record)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        Self {
            record,
            files: Mutex::new(files),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<PathBuf, Checked>> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the file was found to be another one than `expected`. Quick: one that
    /// wasn't hashed yet, or has changed since, isn't known to be wrong.
    pub fn is_wrong(&self, path: &Path, expected: Option<&str>) -> bool {
        let Some(expected) = expected else {
            return false;
        };
        self.known(path).is_some_and(|sha256| sha256 != expected)
    }

    fn known(&self, path: &Path) -> Option<String> {
        let (size, modified) = look_of(path).ok()?;
        self.lock()
            .get(path)
            .filter(|file| file.size == size && file.modified == modified)
            .map(|file| file.sha256.clone())
    }

    /// Whether the file is `expected`, reading all of it unless that is known. Can
    /// take seconds.
    pub fn check(&self, path: &Path, expected: &str) -> Result<bool> {
        if let Some(sha256) = self.known(path) {
            return Ok(sha256 == expected);
        }
        let before = look_of(path)?;
        let sha256 = super::ModelManager::compute_sha256(path)?;
        anyhow::ensure!(
            look_of(path)? == before,
            "{} changed while it was checked",
            path.display()
        );
        let right = sha256 == expected;
        if right {
            info!("{} is the file in the catalog", path.display());
        } else {
            warn!(
                "{} isn't the file in the catalog: expected {expected}, got {sha256}",
                path.display()
            );
        }
        self.keep(path, before, sha256);
        Ok(right)
    }

    /// Remembers a file that was hashed as it was downloaded.
    pub fn downloaded(&self, path: &Path, sha256: &str) {
        if let Ok(look) = look_of(path) {
            self.keep(path, look, sha256.to_string());
        }
    }

    fn keep(&self, path: &Path, (size, modified): (u64, u64), sha256: String) {
        let mut files = self.lock();
        files.retain(|path, _| path.exists());
        files.insert(
            path.to_path_buf(),
            Checked {
                size,
                modified,
                sha256,
            },
        );
        // Without the record, the file is only hashed again after the next start.
        if let Err(e) = self.save(&files) {
            warn!("Could not save which models were checked: {e}");
        }
    }

    /// Written aside first, so that it is never half a file.
    fn save(&self, files: &HashMap<PathBuf, Checked>) -> std::io::Result<()> {
        let aside = self.record.with_extension("json.new");
        fs::write(&aside, serde_json::to_vec(files)?)?;
        crate::private_files::close_file(&aside)?;
        fs::rename(&aside, &self.record)
    }
}

/// Of the file itself, not of a link to it, as the shared cache has them.
fn look_of(path: &Path) -> std::io::Result<(u64, u64)> {
    let file = fs::metadata(path)?;
    let modified = file
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map_or(0, |at| at.as_nanos() as u64);
    Ok((file.len(), modified))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    /// `printf model | shasum -a 256`
    const MODEL: &str = "9372c470eeadd5ecd9c3c74c2b3cb633f8e2f2fad799250a0f70d652b6b825e4";

    fn set_modified(path: &Path, at: SystemTime) {
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(at).unwrap();
    }

    #[test]
    fn a_file_is_wrong_only_once_it_was_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model.gguf");
        fs::write(&path, "other").unwrap();
        let files = CheckedFiles::new(dir.path());
        assert!(!files.is_wrong(&path, Some(MODEL)));
        assert!(!files.check(&path, MODEL).unwrap());
        assert!(files.is_wrong(&path, Some(MODEL)));
        // One the catalog doesn't list is the user's own.
        assert!(!files.is_wrong(&path, None));
    }

    #[test]
    fn remembers_across_starts_until_the_file_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model.gguf");
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        fs::write(&path, "model").unwrap();
        set_modified(&path, at);
        assert!(CheckedFiles::new(dir.path()).check(&path, MODEL).unwrap());

        // The same size and time, so it isn't read again: this is what is trusted.
        let files = CheckedFiles::new(dir.path());
        fs::write(&path, "nodel").unwrap();
        set_modified(&path, at);
        assert!(files.check(&path, MODEL).unwrap());

        set_modified(&path, at + Duration::from_secs(1));
        assert!(!files.check(&path, MODEL).unwrap());
        assert!(CheckedFiles::new(dir.path()).is_wrong(&path, Some(MODEL)));
    }

    #[test]
    fn a_damaged_record_only_means_reading_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model.gguf");
        fs::write(&path, "model").unwrap();
        fs::write(dir.path().join(RECORD), "{").unwrap();
        assert!(CheckedFiles::new(dir.path()).check(&path, MODEL).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_stands_for_the_file_it_leads_to() {
        let dir = tempfile::tempdir().unwrap();
        let (blob, link) = (dir.path().join("blob"), dir.path().join("model.gguf"));
        fs::write(&blob, "model").unwrap();
        std::os::unix::fs::symlink(&blob, &link).unwrap();
        let files = CheckedFiles::new(dir.path());
        assert!(files.check(&link, MODEL).unwrap());
        fs::write(&blob, "something else").unwrap();
        assert!(!files.check(&link, MODEL).unwrap());
    }
}
