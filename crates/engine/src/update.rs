//! Updates: asks GitHub for ArchiveCraft's latest release, downloads the file that fits this copy,
//! checks it against the release's `SHA256SUMS.txt`, puts it in place and starts the new version.
//!
//! How a copy updates depends on how it was installed ([`InstallKind`]):
//! - Windows installer (MSI): the new MSI runs with a progress bar once the app has quit, then
//!   starts ArchiveCraft again.
//! - Windows portable zip, Linux tar.gz (`scripts/install.sh`): the programs next to the running
//!   one are swapped for the new ones.
//! - AppImage: the AppImage file is swapped for the new one.
//! - A system package (`.deb` in /usr) belongs to the package manager: only the release page is
//!   offered.

use crate::model::{ExtractOptions, Overwrite};
use crate::{Ctl, Error, Result};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

/// Where ArchiveCraft's releases are published.
pub const REPO: &str = "KaanAlper/archivecraft";

/// For trying the update path by hand: pretend this build is this version, so the published
/// release counts as newer. Not set in normal use.
pub const PRETEND_VERSION_ENV: &str = "ARCHIVECRAFT_UPDATE_AS_VERSION";

/// One file of a release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

/// The newest published release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Latest {
    /// Its version, without a leading `v` (`0.3.0`).
    pub version: String,
    /// Its page, where the downloads are.
    pub url: String,
    pub assets: Vec<Asset>,
}

/// What a check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    UpToDate { current: String },
    Newer { current: String, latest: Latest },
}

/// How this copy of ArchiveCraft was installed, which decides how it updates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallKind {
    /// Installed by the MSI (or the ArtCraft Launcher, which uses it).
    WindowsInstaller,
    /// Unzipped from the portable zip into `dir`.
    WindowsPortable { dir: PathBuf },
    /// Running from the AppImage at `path`.
    AppImage { path: PathBuf },
    /// Unpacked from the tar.gz into `dir` (e.g. `~/.local/bin` by `scripts/install.sh`).
    Tarball { dir: PathBuf },
    /// Owned by a package manager or otherwise not ours to replace: open the release page.
    Managed,
}

impl InstallKind {
    /// Whether this copy can download and install an update by itself.
    pub fn can_self_update(&self) -> bool {
        !matches!(self, InstallKind::Managed)
    }
}

/// This build's version, or [`PRETEND_VERSION_ENV`] when set.
pub fn current_version() -> String {
    std::env::var(PRETEND_VERSION_ENV).ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
}

/// Asks GitHub for the latest release of [`REPO`] and compares it with `current`.
pub fn check(current: &str) -> Result<Check> {
    let latest = latest_release()?;
    Ok(if is_newer(&latest.version, current) {
        Check::Newer { current: current.to_string(), latest }
    } else {
        Check::UpToDate { current: current.to_string() }
    })
}

fn agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        // A download may take long; only a stall of a minute ends it.
        .timeout_recv_body(None)
        .build()
        .into()
}

fn get(url: &str) -> Result<ureq::http::Response<ureq::Body>> {
    agent()
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", concat!("ArchiveCraft/", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|e| Error::other(format!("GitHub could not be reached: {e}")))
}

/// The latest release of [`REPO`], from the GitHub API.
pub fn latest_release() -> Result<Latest> {
    let mut response = get(&format!("https://api.github.com/repos/{REPO}/releases/latest"))?;
    let body = response.body_mut().read_to_string().map_err(|e| Error::other(format!("the answer from GitHub could not be read: {e}")))?;
    parse_latest(&body)
}

/// Reads `tag_name`, `html_url` and `assets` from a GitHub "latest release" answer.
pub fn parse_latest(json: &str) -> Result<Latest> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| Error::other(format!("unexpected answer from GitHub: {e}")))?;
    let tag = v.get("tag_name").and_then(|t| t.as_str()).ok_or_else(|| Error::other("GitHub's answer has no release tag"))?;
    let url = v.get("html_url").and_then(|t| t.as_str()).unwrap_or_default();
    let url = if url.is_empty() { format!("https://github.com/{REPO}/releases/latest") } else { url.to_string() };
    let assets = v
        .get("assets")
        .and_then(|a| a.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|a| {
                    Some(Asset {
                        name: a.get("name")?.as_str()?.to_string(),
                        url: a.get("browser_download_url")?.as_str()?.to_string(),
                        size: a.get("size").and_then(|s| s.as_u64()).unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Latest { version: tag.trim_start_matches(['v', 'V']).to_string(), url, assets })
}

/// Whether version `a` is newer than `b`, comparing the dotted numbers (`0.10.0` > `0.9.3`). A
/// leading `v` is ignored; so is a pre-release or build suffix (`-rc.1`, `+abc`).
pub fn is_newer(a: &str, b: &str) -> bool {
    numbers(a) > numbers(b)
}

fn numbers(v: &str) -> Vec<u64> {
    let core = v.trim().trim_start_matches(['v', 'V']).split(['-', '+']).next().unwrap_or_default();
    let mut n: Vec<u64> = core.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    while n.len() < 3 {
        n.push(0);
    }
    n
}

// ---------------------------------------------------------------- how this copy was installed

/// Works out how the running copy was installed.
pub fn install_kind() -> InstallKind {
    let Ok(exe) = std::env::current_exe() else { return InstallKind::Managed };
    let exe = fs::canonicalize(&exe).unwrap_or(exe);
    kind_for(&exe, std::env::var_os("APPIMAGE").map(PathBuf::from), cfg!(windows))
}

fn kind_for(exe: &Path, appimage: Option<PathBuf>, windows: bool) -> InstallKind {
    let Some(dir) = exe.parent() else { return InstallKind::Managed };
    if windows {
        let name = |p: Option<&Path>| p.and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_ascii_lowercase());
        // The MSI installs into ...\ArtCraft\ArchiveCraft\.
        if name(Some(dir)).as_deref() == Some("archivecraft") && name(dir.parent()).as_deref() == Some("artcraft") {
            return InstallKind::WindowsInstaller;
        }
        return InstallKind::WindowsPortable { dir: dir.to_path_buf() };
    }
    if let Some(path) = appimage.filter(|p| p.is_file()) {
        return InstallKind::AppImage { path };
    }
    if dir.starts_with("/usr") || dir.starts_with("/opt") || dir.starts_with("/nix") || dir.starts_with("/app") {
        return InstallKind::Managed;
    }
    InstallKind::Tarball { dir: dir.to_path_buf() }
}

/// The release file this kind of install updates from.
pub fn asset_for<'a>(kind: &InstallKind, latest: &'a Latest) -> Option<&'a Asset> {
    let v = &latest.version;
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "aarch64" => "aarch64",
        _ => return None,
    };
    let name = match kind {
        InstallKind::WindowsInstaller => format!("archivecraft-{v}-windows-x64.msi"),
        InstallKind::WindowsPortable { .. } => format!("archivecraft-{v}-windows-x64-portable.zip"),
        InstallKind::AppImage { .. } => format!("archivecraft-{v}-linux-{arch}.AppImage"),
        InstallKind::Tarball { .. } => format!("archivecraft-{v}-linux-{arch}.tar.gz"),
        InstallKind::Managed => return None,
    };
    latest.assets.iter().find(|a| a.name == name)
}

// ---------------------------------------------------------------- download

/// Progress of a download, shared with the window that shows it.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub cancel: AtomicBool,
}

/// Downloads `asset` into `dir`, then checks it against the release's `SHA256SUMS.txt`. Returns
/// the downloaded file. A cancel, a short download or a wrong checksum removes the file.
pub fn download(latest: &Latest, asset: &Asset, dir: &Path, progress: &Progress) -> Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let target = dir.join(&asset.name);
    let part = dir.join(format!("{}.part", asset.name));
    let result = fetch(&asset.url, &part, progress).and_then(|n| {
        if asset.size > 0 && n != asset.size {
            return Err(Error::other(format!("the download stopped early ({n} of {} bytes)", asset.size)));
        }
        let sums = latest
            .assets
            .iter()
            .find(|a| a.name == "SHA256SUMS.txt")
            .ok_or_else(|| Error::other("the release has no SHA256SUMS.txt to check against"))?;
        let mut response = get(&sums.url)?;
        let text = response.body_mut().read_to_string().map_err(|e| Error::other(format!("SHA256SUMS.txt could not be read: {e}")))?;
        let expected = expected_sum(&text, &asset.name).ok_or_else(|| Error::other(format!("SHA256SUMS.txt has no line for {}", asset.name)))?;
        let actual = sha256_file(&part)?;
        if actual != expected {
            return Err(Error::other(format!("{} does not match its checksum; it was not installed", asset.name)));
        }
        Ok(())
    });
    match result {
        Ok(()) => {
            fs::rename(&part, &target)?;
            Ok(target)
        }
        Err(e) => {
            let _ = fs::remove_file(&part);
            Err(e)
        }
    }
}

fn fetch(url: &str, to: &Path, progress: &Progress) -> Result<u64> {
    let mut response = get(url)?;
    if let Some(n) = response.body().content_length() {
        progress.total.store(n, Ordering::Relaxed);
    }
    let mut reader = response.body_mut().with_config().limit(u64::MAX).reader();
    let mut out = fs::File::create(to)?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    loop {
        if progress.cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let n = reader.read(&mut buf).map_err(|e| Error::other(format!("the download failed: {e}")))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        done += n as u64;
        progress.done.store(done, Ordering::Relaxed);
    }
    out.sync_all()?;
    Ok(done)
}

/// The checksum `SHA256SUMS.txt` (as written by `sha256sum`) gives for `name`, in lower case.
pub fn expected_sum(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (sum, file) = line.trim().split_once(char::is_whitespace)?;
        (file.trim().trim_start_matches('*') == name).then(|| sum.to_ascii_lowercase())
    })
}

/// The SHA-256 of a file, as lower-case hex.
pub fn sha256_file(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

// ---------------------------------------------------------------- install and restart

/// What the app does once [`install`] returns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AfterInstall {
    /// Start this program and quit.
    Relaunch(PathBuf),
    /// The installer was started and will start ArchiveCraft again itself: just quit.
    Quit,
}

const PROGRAMS: &[&str] = &["archivecraft", "archivecraft-cli"];

fn exe_name(base: &str) -> String {
    if cfg!(windows) { format!("{base}.exe") } else { base.to_string() }
}

/// Puts the downloaded `file` in place for `kind`. The running program is left untouched until
/// it quits; on Windows it is renamed aside (a running .exe can be renamed but not replaced).
pub fn install(kind: &InstallKind, file: &Path) -> Result<AfterInstall> {
    match kind {
        InstallKind::WindowsInstaller => start_msi(file),
        InstallKind::WindowsPortable { dir } | InstallKind::Tarball { dir } => {
            let unpacked = file.with_extension("unpacked");
            let _ = fs::remove_dir_all(&unpacked);
            let mut o = ExtractOptions::to(&unpacked);
            o.overwrite = Overwrite::Always;
            crate::ops::extract(file, &o, None, &Ctl::new())?;
            for base in PROGRAMS {
                let name = exe_name(base);
                let new = unpacked.join(&name);
                if new.is_file() {
                    replace(&new, &dir.join(&name))?;
                }
            }
            let _ = fs::remove_dir_all(&unpacked);
            let _ = fs::remove_file(file);
            Ok(AfterInstall::Relaunch(dir.join(exe_name("archivecraft"))))
        }
        InstallKind::AppImage { path } => {
            replace(file, path)?;
            Ok(AfterInstall::Relaunch(path.clone()))
        }
        InstallKind::Managed => Err(Error::other("this copy is managed by the system's package manager")),
    }
}

/// Puts `new` where `target` is. The old file is renamed to `<name>.old` first and removed by
/// [`clean_leftovers`] on a later start.
fn replace(new: &Path, target: &Path) -> Result<()> {
    let old = target.with_file_name(format!("{}.old", target.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
    let _ = fs::remove_file(&old);
    if target.exists() {
        fs::rename(target, &old)?;
    }
    if let Err(e) = fs::copy(new, target) {
        // Put the old program back rather than leave none.
        let _ = fs::rename(&old, target);
        return Err(e.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(target, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// Removes the `.old` programs an earlier update left beside the running one.
pub fn clean_leftovers() {
    let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) else { return };
    for base in PROGRAMS {
        let _ = fs::remove_file(dir.join(format!("{}.old", exe_name(base))));
    }
    if let Ok(path) = std::env::var("APPIMAGE") {
        let _ = fs::remove_file(format!("{path}.old"));
    }
}

#[cfg(windows)]
fn start_msi(msi: &Path) -> Result<AfterInstall> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let exe = std::env::current_exe()?;
    // Waits a moment for the app to quit, installs with a progress bar, then starts the app again.
    let script = format!("timeout /t 2 /nobreak >nul & msiexec /i \"{}\" /passive /norestart & start \"\" \"{}\"", msi.display(), exe.display());
    std::process::Command::new("cmd").args(["/C", &script]).creation_flags(CREATE_NO_WINDOW).spawn()?;
    Ok(AfterInstall::Quit)
}

#[cfg(not(windows))]
fn start_msi(_: &Path) -> Result<AfterInstall> {
    Err(Error::other("an MSI can only be installed on Windows"))
}

/// Starts `program` on its own, without waiting for it.
pub fn relaunch(program: &Path) -> Result<()> {
    std::process::Command::new(program).spawn()?;
    Ok(())
}

/// The folder updates are downloaded to.
pub fn download_dir() -> PathBuf {
    std::env::temp_dir().join("archivecraft-update")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_by_number() {
        assert!(is_newer("0.10.0", "0.9.3"));
        assert!(is_newer("v0.3.0", "0.2.0"));
        assert!(is_newer("1.0", "0.99.99"));
        assert!(!is_newer("0.2.0", "0.2.0"));
        assert!(!is_newer("0.2.0-rc.1", "0.2.0"));
        assert!(!is_newer("0.1.9", "0.2.0"));
    }

    #[test]
    fn reads_a_github_answer() {
        let json = r#"{"tag_name":"v0.3.1","html_url":"https://github.com/KaanAlper/archivecraft/releases/tag/v0.3.1",
            "assets":[{"name":"archivecraft-0.3.1-linux-x86_64.tar.gz","browser_download_url":"https://example.invalid/a.tar.gz","size":42},
                      {"name":"SHA256SUMS.txt","browser_download_url":"https://example.invalid/s","size":1}]}"#;
        let l = parse_latest(json).unwrap();
        assert_eq!(l.version, "0.3.1");
        assert_eq!(l.url, "https://github.com/KaanAlper/archivecraft/releases/tag/v0.3.1");
        assert_eq!(l.assets.len(), 2);
        assert_eq!(l.assets[0].size, 42);
        assert!(parse_latest(r#"{"message":"Not Found"}"#).is_err());
    }

    #[test]
    fn finds_the_checksum_line() {
        let sums = "abc123  archivecraft-0.3.0-windows-x64.msi\nDEF456 *archivecraft-0.3.0-linux-x86_64.tar.gz\n";
        assert_eq!(expected_sum(sums, "archivecraft-0.3.0-windows-x64.msi").as_deref(), Some("abc123"));
        assert_eq!(expected_sum(sums, "archivecraft-0.3.0-linux-x86_64.tar.gz").as_deref(), Some("def456"));
        assert_eq!(expected_sum(sums, "other"), None);
    }

    #[test]
    fn tells_how_a_copy_was_installed() {
        let tmp = tempfile::tempdir().unwrap();
        let img = tmp.path().join("ArchiveCraft.AppImage");
        fs::write(&img, b"x").unwrap();
        assert_eq!(kind_for(Path::new("/tmp/.mount_x/usr/bin/archivecraft"), Some(img.clone()), false), InstallKind::AppImage { path: img });
        assert_eq!(kind_for(Path::new("/usr/bin/archivecraft"), None, false), InstallKind::Managed);
        assert_eq!(
            kind_for(Path::new("/home/a/.local/bin/archivecraft"), None, false),
            InstallKind::Tarball { dir: PathBuf::from("/home/a/.local/bin") }
        );
        assert_eq!(
            kind_for(Path::new("/c/Users/a/AppData/Local/Programs/ArtCraft/ArchiveCraft/archivecraft.exe"), None, true),
            InstallKind::WindowsInstaller
        );
        assert_eq!(
            kind_for(Path::new("/c/Tools/ac/archivecraft.exe"), None, true),
            InstallKind::WindowsPortable { dir: PathBuf::from("/c/Tools/ac") }
        );
    }

    #[test]
    fn replace_keeps_the_old_program_aside() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("archivecraft");
        let new = tmp.path().join("new");
        fs::write(&target, b"old").unwrap();
        fs::write(&new, b"new").unwrap();
        replace(&new, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert_eq!(fs::read(tmp.path().join("archivecraft.old")).unwrap(), b"old");
    }

    #[test]
    fn checksums_a_file() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("x");
        fs::write(&f, b"abc").unwrap();
        assert_eq!(sha256_file(&f).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
