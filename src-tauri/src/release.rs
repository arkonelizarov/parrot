//! Takes a newer Parrot from GitHub and puts it in the place of an older one, without
//! Tauri. What is downloaded is unpacked aside, on the disk Parrot is on, and checked
//! there. The two then change places in one step, so that at any
//! moment there is a whole Parrot, whatever ends this process or the Mac.

use std::fs::{self, File};
use std::io::{self, Error, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

use reqwest::{Client, Url};
use serde_json::Value;

use crate::updates::{
    feed_build, fits_this_system, is_newer_build, numbers, CHECK_TIMEOUT, DOWNLOAD_TIMEOUT,
    MAX_DOWNLOAD,
};

/// `latest.json` has a few hundred words.
const MAX_FEED: usize = 1024 * 1024;

/// What macOS must confirm about an update: it's Parrot, from its developer, and
/// Apple has checked it.
const REQUIREMENT: &str = "=identifier \"co.superdone.parrot\" and anchor apple generic \
    and certificate leaf[subject.OU] = \"6HY86HTCHT\" and notarized";

/// What `tauri.conf.json` says about this program, where its releases are and who signs
/// them.
pub struct Source {
    pub identifier: String,
    pub version: String,
    pub build: String,
    feed: String,
    key: String,
}

pub fn source() -> &'static Source {
    static SOURCE: OnceLock<Source> = OnceLock::new();
    SOURCE.get_or_init(|| {
        let config: Value = serde_json::from_str(include_str!("../tauri.conf.json"))
            .expect("tauri.conf.json is JSON");
        let updater = &config["plugins"]["updater"];
        let text = |value: &Value| value.as_str().expect("it is set").to_string();
        Source {
            identifier: text(&config["identifier"]),
            version: text(&config["version"]),
            build: text(&config["bundle"]["macOS"]["bundleVersion"]),
            feed: text(&updater["endpoints"][0]),
            key: text(&updater["pubkey"]),
        }
    })
}

/// A version as two parts, "1.0.2" and 12. A copy up to 1.0.0 has no build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub version: String,
    pub build: Option<u64>,
}

impl Installed {
    /// "1.0.2 (12)".
    pub fn label(&self) -> String {
        crate::version::label(&self.version, self.build)
    }
}

/// A release that is newer than the installed Parrot and runs on this Mac.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub build: u64,
    url: Url,
    signature: String,
}

impl Release {
    /// "1.0.2 (12)".
    pub fn label(&self) -> String {
        crate::version::label(&self.version, Some(self.build))
    }

    /// Asks GitHub. `None` if there is nothing newer for this Mac.
    pub async fn newer_than(installed: &Installed, system: &str) -> io::Result<Option<Self>> {
        let feed = Url::parse(&source().feed).map_err(Error::other)?;
        let feed = fetch(&client(CHECK_TIMEOUT)?, feed, MAX_FEED).await?;
        let feed = serde_json::from_slice(&feed)
            .map_err(|_| Error::other("the list of releases can't be read"))?;
        Self::in_feed(&feed, installed, system)
    }

    fn in_feed(feed: &Value, installed: &Installed, system: &str) -> io::Result<Option<Self>> {
        let version = feed["version"].as_str().unwrap_or_default();
        let number = numbers(version).ok_or_else(|| Error::other("the release has no version"))?;
        // An unknown version is older than any.
        let is_newer = numbers(&installed.version).is_none_or(|installed| number > installed);
        let Some(build) = feed_build(feed).filter(|_| is_newer_build(feed, installed.build)) else {
            return Ok(None);
        };
        if !is_newer || !fits_this_system(feed, system) {
            return Ok(None);
        }
        let file = &feed["platforms"][format!("darwin-{}", std::env::consts::ARCH)];
        let (Some(url), Some(signature)) = (file["url"].as_str(), file["signature"].as_str())
        else {
            return Err(Error::other("the release has nothing for this Mac"));
        };
        Ok(Some(Self {
            version: version.to_string(),
            build,
            url: Url::parse(url).map_err(|_| Error::other("the release has a wrong address"))?,
            signature: signature.to_string(),
        }))
    }

    /// Downloads the archive, and lets through only what our key has signed.
    async fn download(&self) -> io::Result<Vec<u8>> {
        let client = client(DOWNLOAD_TIMEOUT)?;
        let archive = fetch(&client, self.url.clone(), MAX_DOWNLOAD).await?;
        check_signature(&archive, &self.signature, &source().key)?;
        Ok(archive)
    }

    /// Downloads and checks it, so that all that is left is to change places with
    /// `bundle`.
    pub async fn prepare(self, bundle: &Path) -> io::Result<Ready> {
        let archive = self.download().await?;
        let bundle = bundle.to_path_buf();
        tokio::task::spawn_blocking(move || Ready::new(&archive, self, &bundle, REQUIREMENT))
            .await
            .map_err(Error::other)?
    }
}

/// An update that has been checked and waits next to the Parrot it is for. Dropping it
/// deletes it.
pub struct Ready {
    release: Release,
    app: PathBuf,
    bundle: PathBuf,
    requirement: &'static str,
    /// Last, so that it goes when nothing uses it any more.
    _folder: Folder,
}

impl Ready {
    fn new(
        archive: &[u8],
        release: Release,
        bundle: &Path,
        requirement: &'static str,
    ) -> io::Result<Self> {
        // Not a link to it: that would change places instead of what it leads to.
        let bundle = bundle.canonicalize()?;
        let folder = Folder::next_to(&bundle)?;
        let app = unpack(archive, &folder.0)?;
        verify_app(&app, &release.version, release.build, requirement)?;
        // Otherwise the Mac could lose its power with the new name on the disk, but not
        // yet what is in it.
        write_to_disk(&app)?;
        Ok(Self {
            release,
            app,
            bundle,
            requirement,
            _folder: folder,
        })
    }

    pub fn release(&self) -> &Release {
        &self.release
    }

    /// Checks it once more, for when it has waited.
    pub fn check(&self) -> io::Result<()> {
        let Release { version, build, .. } = &self.release;
        verify_app(&self.app, version, *build, self.requirement)
    }

    /// Changes places with the installed Parrot, which is then deleted. If this fails,
    /// that one is still there.
    pub fn put_in_place(self) -> io::Result<()> {
        change_places(&self.app, &self.bundle)?;
        // So that Finder and the Dock look at it anew. It works without that too.
        let _ = File::open(&self.bundle)
            .and_then(|bundle| bundle.set_modified(std::time::SystemTime::now()));
        Ok(())
    }
}

/// A folder of its own that is deleted with everything in it.
struct Folder(PathBuf);

impl Folder {
    /// macOS keeps one for this on every disk. Places can only be changed on the same.
    fn next_to(bundle: &Path) -> io::Result<Self> {
        use objc2_foundation::{
            NSFileManager, NSSearchPathDirectory, NSSearchPathDomainMask, NSString, NSURL,
        };
        let path = bundle
            .to_str()
            .ok_or_else(|| Error::other("the path isn't text"))?;
        let folder = NSFileManager::defaultManager()
            .URLForDirectory_inDomain_appropriateForURL_create_error(
                NSSearchPathDirectory::ItemReplacementDirectory,
                NSSearchPathDomainMask::UserDomainMask,
                Some(&NSURL::fileURLWithPath(&NSString::from_str(path))),
                true,
            )
            .map_err(|e| Error::other(e.localizedDescription().to_string()))?
            .path()
            .ok_or_else(|| Error::other("there is no folder for the update"))?;
        let folder = Self(folder.to_string().into());
        if fs::metadata(&folder.0)?.dev() != fs::metadata(bundle)?.dev() {
            return Err(Error::other("there is no folder on the disk of Parrot"));
        }
        Ok(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.0) {
            log::warn!("Could not delete the folder of an update: {e}");
        }
    }
}

/// Both must be there, and both still are if this fails.
fn change_places(one: &Path, other: &Path) -> io::Result<()> {
    let text = |path: &Path| std::ffi::CString::new(path.as_os_str().as_bytes());
    let (one, other) = (text(one)?, text(other)?);
    // SAFETY: both strings are valid and end with a zero for the whole call.
    match unsafe { libc::renamex_np(one.as_ptr(), other.as_ptr(), libc::RENAME_SWAP) } {
        0 => Ok(()),
        _ => Err(Error::last_os_error()),
    }
}

fn write_to_disk(path: &Path) -> io::Result<()> {
    let kind = path.symlink_metadata()?.file_type();
    if kind.is_symlink() {
        return Ok(());
    }
    if kind.is_dir() {
        for entry in fs::read_dir(path)? {
            write_to_disk(&entry?.path())?;
        }
    }
    File::open(path)?.sync_all()
}

fn client(limit: Duration) -> io::Result<Client> {
    Client::builder()
        .user_agent(concat!("Parrot/", env!("CARGO_PKG_VERSION")))
        // Also where GitHub sends it on to.
        .https_only(true)
        .timeout(limit)
        .build()
        .map_err(Error::other)
}

/// Gives up as soon as there is more than `limit`.
pub async fn fetch(client: &Client, url: Url, limit: usize) -> io::Result<Vec<u8>> {
    let response = client.get(url).send().await.map_err(Error::other)?;
    let mut response = response.error_for_status().map_err(Error::other)?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(Error::other)? {
        if bytes.len() + chunk.len() > limit {
            return Err(Error::other("it is bigger than it can be"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// The signature and the key are as Tauri writes them: the text of a minisign file, in
/// Base64.
fn check_signature(signed: &[u8], signature: &str, key: &str) -> io::Result<()> {
    let wrong = |_| Error::other("it isn't signed with Parrot's key");
    let key = minisign_verify::PublicKey::decode(&from_base64(key)?).map_err(wrong)?;
    let signature = minisign_verify::Signature::decode(&from_base64(signature)?).map_err(wrong)?;
    key.verify(signed, &signature, false).map_err(wrong)
}

/// Whether Parrot's own key has signed it.
pub fn check_our_signature(signed: &[u8], signature: &str) -> io::Result<()> {
    check_signature(signed, signature, &source().key)
}

fn from_base64(text: &str) -> io::Result<String> {
    use objc2::AnyThread;
    use objc2_foundation::{NSData, NSDataBase64DecodingOptions, NSString};
    NSData::initWithBase64EncodedString_options(
        NSData::alloc(),
        &NSString::from_str(text),
        NSDataBase64DecodingOptions::empty(),
    )
    .and_then(|bytes| String::from_utf8(bytes.to_vec()).ok())
    .ok_or_else(|| Error::other("the signature can't be read"))
}

/// Unpacks the one app of an archive into `folder`, which is empty.
fn unpack(archive: &[u8], folder: &Path) -> io::Result<PathBuf> {
    let mut unpack = Command::new("/usr/bin/tar")
        .args(["-xzf", "-", "-C"])
        .arg(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let written = unpack
        .stdin
        .take()
        .map_or(Ok(()), |mut stdin| stdin.write_all(archive));
    if !unpack.wait()?.success() {
        return Err(Error::other("the update can't be unpacked"));
    }
    written?;

    let mut entries = fs::read_dir(folder)?;
    let (Some(app), None) = (entries.next().transpose()?, entries.next()) else {
        return Err(Error::other("the update isn't a single app"));
    };
    // A link would have something else checked than what is installed.
    if !app.file_type()?.is_dir() {
        return Err(Error::other("the update isn't an app"));
    }
    Ok(app.path())
}

/// The signature with our key covers the archive, but not which version it is: the feed
/// only says so. Without this, whoever can change the feed could pass off an old Parrot
/// as a new one. The app is unpacked aside, so a wrong one never touches the installed
/// copy.
pub fn verify(archive: &[u8], version: &str, build: u64) -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let app = unpack(archive, folder.path())?;
    verify_app(&app, version, build, REQUIREMENT)
}

fn verify_app(app: &Path, version: &str, build: u64, requirement: &str) -> io::Result<()> {
    let signature = Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict", "-R"])
        .arg(requirement)
        .arg(app)
        .output()?;
    if !signature.status.success() {
        return Err(Error::other(format!(
            "the update isn't from Parrot's developer: {}",
            String::from_utf8_lossy(&signature.stderr).trim()
        )));
    }
    // Part of what the signature covers.
    let read = |key: &str| crate::version::plist_value(app, key);
    let found = format!(
        "{} ({})",
        read("CFBundleShortVersionString")?,
        read("CFBundleVersion")?
    );
    let promised = crate::version::label(version, Some(build));
    if found != promised {
        return Err(Error::other(format!(
            "the update is Parrot {found}, not {promised}"
        )));
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const IDENTIFIER: &str = "co.superdone.parrot";

    fn signed_app(folder: &Path, version: &str, identifier: &str) -> PathBuf {
        app_with_build(folder, version, 7, identifier)
    }

    /// Parrot as `update` puts it in place.
    pub fn made_up_app(folder: &Path, version: &str, build: u64) -> PathBuf {
        app_with_build(folder, version, build, IDENTIFIER)
    }

    pub fn made_up_release(version: &str, build: u64) -> Release {
        Release {
            build,
            ..release(version)
        }
    }

    /// What `prepare` returns, without a download.
    pub fn made_up_update(release: Release, bundle: &Path) -> io::Result<Ready> {
        let folder = tempfile::tempdir()?;
        made_up_app(folder.path(), &release.version, release.build);
        Ready::new(&archive_in(folder.path()), release, bundle, PARROT)
    }

    /// An app signed without a developer, as anyone can make one.
    fn app_with_build(folder: &Path, version: &str, build: u64, identifier: &str) -> PathBuf {
        let app = folder.join("Parrot.app");
        let contents = app.join("Contents");
        fs::create_dir_all(contents.join("MacOS")).unwrap();
        fs::copy("/usr/bin/true", contents.join("MacOS/Parrot")).unwrap();
        fs::write(
            contents.join("Info.plist"),
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>
                <key>CFBundleExecutable</key><string>Parrot</string>
                <key>CFBundleIdentifier</key><string>{identifier}</string>
                <key>CFBundlePackageType</key><string>APPL</string>
                <key>CFBundleShortVersionString</key><string>{version}</string>
                <key>CFBundleVersion</key><string>{build}</string>
                </dict></plist>"#
            ),
        )
        .unwrap();
        let signed = std::process::Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-"])
            .arg(&app)
            .output()
            .unwrap();
        assert!(signed.status.success(), "{signed:?}");
        app
    }

    #[test]
    fn takes_only_the_version_it_was_promised() {
        let folder = tempfile::tempdir().unwrap();
        let app = signed_app(folder.path(), "0.1.9", IDENTIFIER);
        let parrot = "=identifier \"co.superdone.parrot\"";

        verify_app(&app, "0.1.9", 7, parrot).unwrap();
        let old = verify_app(&app, "0.3.0", 7, parrot)
            .unwrap_err()
            .to_string();
        assert!(old.contains("is Parrot 0.1.9 (7), not 0.3.0 (7)"), "{old}");
        let older = verify_app(&app, "0.1.9", 8, parrot)
            .unwrap_err()
            .to_string();
        assert!(
            older.contains("is Parrot 0.1.9 (7), not 0.1.9 (8)"),
            "{older}"
        );

        fs::write(app.join("Contents/Info.plist"), "changed").unwrap();
        assert!(verify_app(&app, "0.1.9", 7, parrot).is_err());
    }

    #[test]
    fn takes_an_update_only_under_its_own_identifier() {
        // The test apps have no developer, so only the part about the identifier.
        let (name, developer) = REQUIREMENT.split_once(" and ").unwrap();
        assert!(developer.starts_with("anchor apple generic"), "{developer}");
        for (identifier, good) in [
            (IDENTIFIER, true),
            ("co.superdone.say", false),
            ("co.superdone.parrot2", false),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let app = signed_app(folder.path(), "0.4.0", identifier);
            assert_eq!(verify_app(&app, "0.4.0", 7, name).is_ok(), good);
            assert!(verify_app(&app, "0.4.0", 7, REQUIREMENT).is_err());
        }
    }

    #[test]
    fn takes_an_update_only_from_its_developer() {
        let folder = tempfile::tempdir().unwrap();
        signed_app(folder.path(), "0.3.0", IDENTIFIER);
        let archive = std::process::Command::new("/usr/bin/tar")
            .args(["-czf", "-", "-C"])
            .arg(folder.path())
            .arg("Parrot.app")
            .output()
            .unwrap()
            .stdout;

        let stranger = verify(&archive, "0.3.0", 7).unwrap_err().to_string();
        assert!(
            stranger.contains("isn't from Parrot's developer"),
            "{stranger}"
        );
        assert!(verify(b"not an archive", "0.3.0", 7).is_err());
    }

    /// An archive with these files, or with links where there is a target.
    fn archive_of(entries: &[(&str, Option<&str>)]) -> Vec<u8> {
        let mut archive = Vec::new();
        for (name, target) in entries {
            let mut header = [0u8; 512];
            let mut put = |at: usize, text: &str| {
                header[at..at + text.len()].copy_from_slice(text.as_bytes());
            };
            put(0, name);
            put(100, "0000755");
            put(108, "0000000");
            put(116, "0000000");
            put(124, "00000000000");
            put(136, "00000000000");
            put(148, "        ");
            put(156, if target.is_some() { "2" } else { "0" });
            put(157, target.unwrap_or_default());
            put(257, "ustar\x0000");
            let sum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
            header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
            archive.extend_from_slice(&header);
        }
        archive.extend_from_slice(&[0; 1024]);
        archive
    }

    #[test]
    fn takes_nothing_but_a_single_app_from_the_archive() {
        let refused = |entries: &[(&str, Option<&str>)]| {
            verify(&archive_of(entries), "0.3.0", 7)
                .unwrap_err()
                .to_string()
        };
        let app = ("Parrot.app/Contents/Info.plist", None);
        assert!(refused(&[app]).contains("isn't from Parrot's developer"));
        assert!(refused(&[app, ("More.app/file", None)]).contains("isn't a single app"));
        assert!(refused(&[]).contains("isn't a single app"));
        assert!(refused(&[("Parrot.app", Some("/Applications"))]).contains("isn't an app"));
        assert!(refused(&[("Parrot.app", None)]).contains("isn't an app"));
    }

    #[test]
    fn unpacks_nothing_outside_its_own_folder() {
        let outside = tempfile::tempdir().unwrap();
        let target = outside.path().to_str().unwrap();
        // The folder it unpacks into is next to this one.
        let neighbor = outside.path().file_name().unwrap().to_str().unwrap();
        let entries = [
            vec![(format!("../{neighbor}/file"), None)],
            vec![(format!("{target}/file"), None)],
            vec![
                ("Parrot.app".to_string(), Some(target)),
                ("Parrot.app/file".to_string(), None),
            ],
        ];
        for entries in entries {
            let entries: Vec<_> = entries.iter().map(|(n, t)| (n.as_str(), *t)).collect();
            assert!(verify(&archive_of(&entries), "0.3.0", 7).is_err());
            let found = fs::read_dir(outside.path()).unwrap().count();
            assert_eq!(found, 0, "{entries:?}");
        }
    }

    #[test]
    fn a_damaged_archive_is_never_taken() {
        let mut random = crate::random_test_data::Random::new();
        let good = archive_of(&[("Parrot.app/Contents/Info.plist", None)]);
        for _ in 0..20 {
            assert!(
                verify(&random.damage(&good), "0.3.0", 7).is_err(),
                "{random:?}"
            );
        }
    }

    /// Run before a release: PARROT_ARCHIVE=Parrot.app.tar.gz PARROT_VERSION=0.3.0 PARROT_BUILD=21
    #[test]
    #[ignore = "needs a notarized build"]
    fn takes_the_release() {
        let archive = fs::read(std::env::var("PARROT_ARCHIVE").unwrap()).unwrap();
        let version = std::env::var("PARROT_VERSION").unwrap();
        let build = std::env::var("PARROT_BUILD").unwrap().parse().unwrap();
        verify(&archive, &version, build).unwrap();
        assert!(verify(&archive, "99.0.0", build).is_err());
        assert!(verify(&archive, &version, build + 1).is_err());
    }

    const PARROT: &str = "=identifier \"co.superdone.parrot\"";

    fn release(version: &str) -> Release {
        Release {
            version: version.into(),
            build: 7,
            url: Url::parse("https://example.com/").unwrap(),
            signature: String::new(),
        }
    }

    fn archive_with(version: &str) -> Vec<u8> {
        let folder = tempfile::tempdir().unwrap();
        signed_app(folder.path(), version, IDENTIFIER);
        archive_in(folder.path())
    }

    fn archive_in(folder: &Path) -> Vec<u8> {
        Command::new("/usr/bin/tar")
            .args(["-czf", "-", "-C"])
            .arg(folder)
            .arg("Parrot.app")
            .output()
            .unwrap()
            .stdout
    }

    fn version_of(app: &Path) -> String {
        crate::version::plist_value(app, "CFBundleShortVersionString").unwrap()
    }

    #[test]
    fn a_checked_update_takes_the_place_of_the_old_one() {
        let folder = tempfile::tempdir().unwrap();
        let bundle = signed_app(folder.path(), "1.0.0", IDENTIFIER);
        let ready = Ready::new(&archive_with("1.1.0"), release("1.1.0"), &bundle, PARROT).unwrap();
        ready.check().unwrap();
        // Nothing has happened to the installed one so far.
        assert_eq!(version_of(&bundle), "1.0.0");
        let aside = ready._folder.0.clone();
        assert!(aside.exists());

        ready.put_in_place().unwrap();
        assert_eq!(version_of(&bundle), "1.1.0");
        verify_app(&bundle, "1.1.0", 7, PARROT).unwrap();
        // The old one went with it, and nothing was left next to the app.
        assert!(!aside.exists());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn whatever_goes_wrong_the_old_one_stays() {
        let folder = tempfile::tempdir().unwrap();
        let bundle = signed_app(folder.path(), "1.0.0", IDENTIFIER);
        let intact = || verify_app(&bundle, "1.0.0", 7, PARROT).unwrap();
        let new = |archive: &[u8], version: &str, requirement| {
            Ready::new(archive, release(version), &bundle, requirement)
        };
        let archive = archive_with("1.1.0");

        // Not an archive, one cut off in the middle of the app, another version, and another developer.
        assert!(new(b"nothing", "1.1.0", PARROT).is_err());
        assert!(new(&archive[..1000], "1.1.0", PARROT).is_err());
        assert!(new(&archive, "1.2.0", PARROT).is_err());
        assert!(new(&archive, "1.1.0", REQUIREMENT).is_err());
        intact();

        // Changed while it waited.
        let ready = new(&archive, "1.1.0", PARROT).unwrap();
        fs::write(ready.app.join("Contents/MacOS/Parrot"), "changed").unwrap();
        assert!(ready.check().is_err());
        let aside = ready._folder.0.clone();
        drop(ready);
        assert!(!aside.exists());
        intact();

        // Gone while it waited, as when macOS cleans up.
        let ready = new(&archive, "1.1.0", PARROT).unwrap();
        fs::remove_dir_all(&ready.app).unwrap();
        assert!(ready.check().is_err());
        assert!(ready.put_in_place().is_err());
        intact();

        // The folder of the app can't be changed.
        let ready = new(&archive, "1.1.0", PARROT).unwrap();
        let mode = |mode| {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(folder.path(), fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(0o500);
        let refused = ready.put_in_place();
        mode(0o700);
        assert!(refused.is_err());
        intact();
    }

    #[test]
    fn an_update_does_not_bring_back_a_deleted_app() {
        let folder = tempfile::tempdir().unwrap();
        let bundle = signed_app(folder.path(), "1.0.0", IDENTIFIER);
        let ready = Ready::new(&archive_with("1.1.0"), release("1.1.0"), &bundle, PARROT).unwrap();
        fs::remove_dir_all(&bundle).unwrap();
        assert!(ready.put_in_place().is_err());
        assert!(!bundle.exists());
    }

    #[test]
    fn a_link_to_the_app_stays_a_link() {
        let folder = tempfile::tempdir().unwrap();
        let bundle = signed_app(folder.path(), "1.0.0", IDENTIFIER);
        let elsewhere = tempfile::tempdir().unwrap();
        let link = elsewhere.path().join("Parrot.app");
        std::os::unix::fs::symlink(&bundle, &link).unwrap();
        Ready::new(&archive_with("1.1.0"), release("1.1.0"), &link, PARROT)
            .unwrap()
            .put_in_place()
            .unwrap();
        assert!(link.symlink_metadata().unwrap().is_symlink());
        assert_eq!(version_of(&bundle), "1.1.0");
    }

    /// Somebody may open Parrot, or the Mac may go off, at any moment.
    #[test]
    fn there_is_a_whole_app_at_every_moment() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let folder = tempfile::tempdir().unwrap();
        let [bundle, other] = ["Parrot.app", "aside"].map(|name| folder.path().join(name));
        for (app, text) in [(&bundle, "one"), (&other, "two")] {
            fs::create_dir(app).unwrap();
            fs::write(app.join("version"), text).unwrap();
        }
        let done = AtomicBool::new(false);
        let seen = std::thread::scope(|scope| {
            let look = scope.spawn(|| {
                let mut seen = std::collections::HashSet::new();
                while !done.load(Ordering::SeqCst) || seen.is_empty() {
                    seen.insert(fs::read_to_string(bundle.join("version")).unwrap());
                }
                seen
            });
            for _ in 0..5000 {
                change_places(&other, &bundle).unwrap();
            }
            done.store(true, Ordering::SeqCst);
            look.join().unwrap()
        });
        assert!(seen.iter().all(|text| text == "one" || text == "two"));
        // An even number of times, so both are back.
        assert_eq!(fs::read_to_string(bundle.join("version")).unwrap(), "one");
    }

    fn feed(version: &str, build: u64) -> Value {
        serde_json::json!({
            "version": version,
            "build": build,
            "minimum_system_version": "14.0",
            "platforms": { (format!("darwin-{}", std::env::consts::ARCH)): {
                "url": "https://example.com/Parrot.app.tar.gz",
                "signature": "abc",
            } },
        })
    }

    #[test]
    fn takes_only_what_is_newer_and_runs_here() {
        let installed = Installed {
            version: "1.1.0".into(),
            build: Some(22),
        };
        let found = |feed: &Value, system: &str| Release::in_feed(feed, &installed, system);
        let label = |feed: &Value, system: &str| {
            found(feed, system).unwrap().map(|release| release.label())
        };
        assert_eq!(label(&feed("1.2.0", 23), "15.1"), Some("1.2.0 (23)".into()));
        assert_eq!(
            label(&feed("1.10.0", 23), "15.1"),
            Some("1.10.0 (23)".into())
        );
        // The same, an older version, an older build, and an older macOS.
        assert_eq!(label(&feed("1.1.0", 22), "15.1"), None);
        assert_eq!(label(&feed("1.0.9", 23), "15.1"), None);
        assert_eq!(label(&feed("1.1.0", 23), "15.1"), None);
        assert_eq!(label(&feed("1.2.0", 22), "15.1"), None);
        assert_eq!(label(&feed("1.2.0", 23), "13.7"), None);

        for (path, value) in [
            ("/version", Value::Null),
            ("/version", "../1".into()),
            ("/platforms", Value::Null),
        ] {
            let mut broken = feed("1.2.0", 23);
            *broken.pointer_mut(path).unwrap() = value;
            assert!(found(&broken, "15.1").is_err(), "{path}");
        }
    }

    #[test]
    fn whatever_the_feed_says_is_either_understood_or_refused() {
        let mut random = crate::random_test_data::Random::new();
        let good = serde_json::to_vec(&feed("1.2.0", 23)).unwrap();
        let installed = Installed {
            version: "1.1.0".into(),
            build: Some(22),
        };
        for _ in 0..2000 {
            if let Ok(feed) = serde_json::from_slice(&random.damage(&good)) {
                let _ = Release::in_feed(&feed, &installed, "15.1");
            }
        }
    }

    /// Made for this test with `tauri signer`, over the word "Parrot".
    const TEST_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDUyQTE5Q0MzRTU1OUQ2NzkKUldSNTFsbmx3NXloVXZFSUNMQjNySFEwd1BWQmx5WEtEaWpMVVhsanBBbFY3ZkNlZi9ERWkySGcK";
    const TEST_SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVSNTFsbmx3NXloVXRHWk85RzFwYWFCak9WK0U5RHJMVXRqSjFucjZzeW5qc2Vkdnk2em1jTW8vQnZDdHlwbVdwVzFYbnh2bmhaT05hbFVqbVFxemo1VWYyeHQ0M1dtcUFzPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk4NTAyMjUzCWZpbGU6ZgpDR09wVlBNSGFDQ0lwdkxsTFdWM0ZRTHBDcWZrMFlyK24yWmdaSm04Qm9mTEUxQ2tKcnlpekpTVW5ZY280dVRSV0RYWVJmVnVnUXZNa2xGTVhQQXFBdz09Cg==";

    #[test]
    fn takes_only_what_our_key_has_signed() {
        check_signature(b"Parrot", TEST_SIGNATURE, TEST_KEY).unwrap();
        assert!(check_signature(b"parrot", TEST_SIGNATURE, TEST_KEY).is_err());
        assert!(check_signature(b"Parrot", TEST_SIGNATURE, &source().key).is_err());
        assert!(check_signature(b"Parrot", "", TEST_KEY).is_err());
        assert!(check_signature(b"Parrot", "no Base64", TEST_KEY).is_err());
    }

    /// The whole way, with the latest release, over an app that only this test knows.
    #[test]
    #[ignore = "downloads the latest release from GitHub"]
    fn updates_to_the_latest_release() {
        let folder = tempfile::tempdir().unwrap();
        let bundle = signed_app(folder.path(), "0.0.1", IDENTIFIER);
        let installed = Installed {
            version: "0.0.1".into(),
            build: Some(7),
        };
        let release = tauri::async_runtime::block_on(async {
            let release = Release::newer_than(&installed, "99.0").await.unwrap();
            let ready = release.unwrap().prepare(&bundle).await.unwrap();
            let release = ready.release().clone();
            ready.put_in_place().unwrap();
            release
        });
        verify_app(&bundle, &release.version, release.build, REQUIREMENT).unwrap();
    }

    /// Answers one request with `body`.
    fn serve(status: &'static str, body: Vec<u8>) -> Url {
        use std::io::Read;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", server.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let head = format!("HTTP/1.1 {status}\r\nConnection: close\r\n\r\n");
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        });
        Url::parse(&url).unwrap()
    }

    #[test]
    fn a_download_has_a_limit() {
        let run = |url: Url, limit| {
            let client = Client::builder().no_proxy().build().unwrap();
            tauri::async_runtime::block_on(fetch(&client, url, limit))
        };
        assert_eq!(
            run(serve("200 OK", vec![7; 1000]), 1000).unwrap().len(),
            1000
        );
        assert!(run(serve("200 OK", vec![7; 1001]), 1000).is_err());
        assert!(run(serve("404 Not Found", vec![7; 10]), 1000).is_err());
    }

    #[test]
    fn nothing_is_taken_without_encryption() {
        let url = serve("200 OK", vec![7; 10]);
        let client = client(Duration::from_secs(5)).unwrap();
        let taken = tauri::async_runtime::block_on(fetch(&client, url, 1000));
        assert!(taken.is_err());
    }
}
