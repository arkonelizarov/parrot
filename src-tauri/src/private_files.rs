//! Keeps what Parrot stores to the user it belongs to: dictations, recordings,
//! settings and the log can't be read by another user of the computer.

use std::path::Path;
use tauri::AppHandle;

/// Closes the folders, which also covers the files added to them later, and the
/// files that are already there.
pub fn close_to_others(app: &AppHandle) {
    let folders = [
        crate::portable::app_data_dir(app),
        crate::portable::app_data_dir(app).map(|dir| dir.join("recordings")),
        crate::portable::app_log_dir(app),
    ];
    for folder in folders.into_iter().flatten() {
        if let Err(e) = close_folder(&folder) {
            log::warn!("Could not close {} to others: {e}", folder.display());
        }
    }
}

/// The folder and the files directly in it. Links are left alone: what they lead
/// to isn't Parrot's.
#[cfg(unix)]
fn close_folder(folder: &Path) -> std::io::Result<()> {
    if !folder.symlink_metadata()?.is_dir() {
        return Ok(());
    }
    set_mode(folder, 0o700)?;
    for entry in std::fs::read_dir(folder)?.flatten() {
        if entry.file_type()?.is_file() {
            // Gone by now is fine, such as a file of the database's.
            match close_file(&entry.path()) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
    }
    Ok(())
}

/// Other systems keep a user's application data to them by themselves.
#[cfg(not(unix))]
fn close_folder(_folder: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(unix)]
pub fn close_file(file: &Path) -> std::io::Result<()> {
    set_mode(file, 0o600)
}

#[cfg(not(unix))]
pub fn close_file(_file: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if path.metadata()?.permissions().mode() & 0o777 == mode {
        return Ok(());
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn a_folder_and_its_files_are_closed_but_not_what_links_lead_to() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("data");
        let file = folder.join("history.db");
        let outside = temp.path().join("outside");
        fs::create_dir(&folder).unwrap();
        for path in [&file, &outside] {
            fs::write(path, "text").unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o644)).unwrap();
        }
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink(&outside, folder.join("link")).unwrap();

        close_folder(&folder).unwrap();

        assert_eq!(mode(&folder), 0o700);
        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(&outside), 0o644);
        assert_eq!(fs::read_to_string(&file).unwrap(), "text");
    }
}
