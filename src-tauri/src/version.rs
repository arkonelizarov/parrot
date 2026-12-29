//! The version as Apple writes it: "1.0.2 (12)". The first part is the version
//! (`CFBundleShortVersionString`), the number in brackets the build
//! (`CFBundleVersion`, `bundle.macOS.bundleVersion` in `tauri.conf.json`). Every
//! release raises the build by one, and it never goes back, so it counts them all.

use tauri::AppHandle;

#[cfg(target_os = "macos")]
use crate::updates::bundle_of;

/// "1.0.2 (12)", or only the version where there is no build.
pub fn label(version: &str, build: Option<u64>) -> String {
    match build {
        Some(build) => format!("{version} ({build})"),
        None => version.to_string(),
    }
}

/// The build of the Parrot that is running, from `tauri.conf.json`, which also
/// writes it to Info.plist.
fn build(app: &AppHandle) -> Option<u64> {
    parse_build(app.config().bundle.macos.bundle_version.as_deref())
}

/// The build an update would replace: what is on the disk now, which may be
/// newer than what is running if someone put it there by hand.
pub fn installed_build(app: &AppHandle) -> Option<u64> {
    #[cfg(target_os = "macos")]
    if let Some(on_disk) = std::env::current_exe()
        .ok()
        .and_then(|binary| build_of(bundle_of(&binary)?))
    {
        return Some(on_disk);
    }
    build(app)
}

/// The version on the disk, which is what an update would replace.
#[cfg(target_os = "macos")]
pub fn installed(app: &AppHandle) -> crate::release::Installed {
    let on_disk = std::env::current_exe()
        .ok()
        .and_then(|binary| plist_value(bundle_of(&binary)?, "CFBundleShortVersionString").ok())
        .filter(|version| !version.is_empty());
    crate::release::Installed {
        version: on_disk.unwrap_or_else(|| app.package_info().version.to_string()),
        build: installed_build(app),
    }
}

/// This program, however old the app on the disk has become.
#[cfg(target_os = "macos")]
pub fn own() -> crate::release::Installed {
    let source = crate::release::source();
    crate::release::Installed {
        version: source.version.clone(),
        build: parse_build(Some(&source.build)),
    }
}

/// The app in `bundle`, read anew every time.
#[cfg(target_os = "macos")]
pub fn on_disk(bundle: &std::path::Path) -> crate::release::Installed {
    crate::release::Installed {
        version: plist_value(bundle, "CFBundleShortVersionString").unwrap_or_default(),
        build: build_of(bundle),
    }
}

/// The build in the Info.plist of `app`, read anew every time.
#[cfg(target_os = "macos")]
fn build_of(app: &std::path::Path) -> Option<u64> {
    let build = plist_value(app, "CFBundleVersion").ok()?;
    parse_build(Some(&build))
}

#[cfg(target_os = "macos")]
pub fn plist_value(app: &std::path::Path, key: &str) -> std::io::Result<String> {
    let plist = std::process::Command::new("/usr/libexec/PlistBuddy")
        .args(["-c", &format!("Print :{key}")])
        .arg(app.join("Contents/Info.plist"))
        .output()?;
    Ok(String::from_utf8_lossy(&plist.stdout).trim().to_string())
}

/// A build is a number. Up to 1.0.0 Parrot's was its version, "1.0.0", which
/// counts as none: then any release with a build is newer.
fn parse_build(build: Option<&str>) -> Option<u64> {
    build.and_then(|build| build.trim().parse().ok())
}

/// "1.0.2 (12)" for this copy of Parrot.
pub fn this(app: &AppHandle) -> String {
    label(&app.package_info().version.to_string(), build(app))
}

/// The version of this copy of Parrot as people see it: "1.0.2 (12)".
#[tauri::command]
#[specta::specta]
pub fn app_version(app: AppHandle) -> String {
    this(&app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_build_in_brackets() {
        assert_eq!(label("1.0.2", Some(12)), "1.0.2 (12)");
        assert_eq!(label("1.0.2", None), "1.0.2");
    }

    #[test]
    fn a_version_in_place_of_a_build_is_none() {
        assert_eq!(parse_build(Some("21")), Some(21));
        assert_eq!(parse_build(Some("1.0.0")), None);
        assert_eq!(parse_build(Some("")), None);
        assert_eq!(parse_build(None), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_build_on_the_disk_is_read_anew() {
        let folder = tempfile::tempdir().unwrap();
        let app = folder.path();
        assert_eq!(build_of(app), None);
        std::fs::create_dir(app.join("Contents")).unwrap();
        for (written, build) in [("21", Some(21)), ("22", Some(22)), ("1.0.0", None)] {
            std::fs::write(
                app.join("Contents/Info.plist"),
                format!(
                    r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>
                    <key>CFBundleVersion</key><string>{written}</string></dict></plist>"#
                ),
            )
            .unwrap();
            assert_eq!(build_of(app), build);
        }
        std::fs::write(app.join("Contents/Info.plist"), "damaged").unwrap();
        assert_eq!(build_of(app), None);
    }

    #[test]
    fn the_build_in_the_config_is_a_number() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let build = config["bundle"]["macOS"]["bundleVersion"].as_str();
        assert!(parse_build(build).is_some(), "{build:?}");
    }
}
