//! The log file on macOS. `tauri-plugin-log` makes a new one each time the old one is
//! full, open to other users of the Mac until Parrot starts again. This one never is.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// Starts over once it is full, so there is never more than one file.
pub struct LogFile {
    path: PathBuf,
    max_size: u64,
    /// What belongs to the line being written.
    line: Vec<u8>,
    file: Option<(File, u64)>,
}

impl LogFile {
    /// The file is made with the first line.
    pub fn new(path: PathBuf, max_size: u64) -> Self {
        Self {
            path,
            max_size,
            line: Vec::new(),
            file: None,
        }
    }

    fn open(&mut self) -> io::Result<&mut (File, u64)> {
        let full = |size: u64, more: usize| size > 0 && size + more as u64 > self.max_size;
        let (file, size) = match self.file.take() {
            Some(open) => open,
            None => append_to(&self.path)?,
        };
        let open = if full(size, self.line.len()) {
            drop(file);
            std::fs::remove_file(&self.path)?;
            append_to(&self.path)?
        } else {
            (file, size)
        };
        Ok(self.file.insert(open))
    }
}

fn append_to(path: &Path) -> io::Result<(File, u64)> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)?;
    // One that was already there keeps its mode.
    crate::private_files::close_file(path)?;
    let size = file.metadata()?.len();
    Ok((file, size))
}

impl Write for LogFile {
    fn write(&mut self, text: &[u8]) -> io::Result<usize> {
        self.line.extend_from_slice(text);
        Ok(text.len())
    }

    /// The logger calls it after every line.
    fn flush(&mut self) -> io::Result<()> {
        if self.line.is_empty() {
            return Ok(());
        }
        let opened = self.open().map(|_| ());
        let line = std::mem::take(&mut self.line);
        opened?;
        if let Some((file, size)) = &mut self.file {
            file.write_all(&line)?;
            *size += line.len() as u64;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn stays_closed_to_others_when_it_starts_over() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("logs/handy.log");
        let mut log = LogFile::new(path.clone(), 10);
        let mut add = |text: &str| {
            log.write_all(text.as_bytes()).unwrap();
            log.flush().unwrap();
            assert_eq!(mode(&path), 0o600);
            std::fs::read_to_string(&path).unwrap()
        };
        assert_eq!(add("one\n"), "one\n");
        assert_eq!(add("two\n"), "one\ntwo\n");
        assert_eq!(add("three\n"), "three\n");
        // Longer than the file may be, but still one whole line.
        assert_eq!(add("a longer line\n"), "a longer line\n");
    }

    #[test]
    fn goes_on_with_the_file_that_is_there_and_closes_it() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("handy.log");
        std::fs::write(&path, "old\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let mut log = LogFile::new(path.clone(), 100);
        log.write_all(b"new\n").unwrap();
        log.flush().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "old\nnew\n");
        assert_eq!(mode(&path), 0o600);
    }
}
