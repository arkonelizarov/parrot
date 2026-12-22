//! The version as Apple writes it: "1.0.2 (12)". The first part is the version
//! (`CFBundleShortVersionString`), the number in brackets the build
//! (`CFBundleVersion`, `bundle.macOS.bundleVersion` in `tauri.conf.json`). Every
//! release raises the build by one, and it never goes back, so it counts them all.

use tauri::AppHandle;

/// "1.0.2 (12)", or only the version where there is no build.
pub fn label(version: &str, build: Option<u64>) -> String {
    match build {
        Some(build) => format!("{version} ({build})"),
        None => version.to_string(),
    }
}

/// The build of this copy of Parrot, from `tauri.conf.json`, which also writes
/// it to Info.plist. It doesn't read the copy installed before: that is replaced.
pub fn build(app: &AppHandle) -> Option<u64> {
    parse_build(app.config().bundle.macos.bundle_version.as_deref())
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

    #[test]
    fn the_build_in_the_config_is_a_number() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let build = config["bundle"]["macOS"]["bundleVersion"].as_str();
        assert!(parse_build(build).is_some(), "{build:?}");
    }
}
