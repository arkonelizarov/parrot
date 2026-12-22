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

/// The build of this copy of Parrot.
pub fn build(app: &AppHandle) -> Option<u64> {
    app.config()
        .bundle
        .macos
        .bundle_version
        .as_deref()
        .and_then(|build| build.trim().parse().ok())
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
}
