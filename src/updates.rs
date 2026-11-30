//! The app's own updates (the source's src/bun/updates.ts and lib/app-update.ts, desktop#456), on the stable channel:
//! the builds the release workflow makes with `DUVET_CHANNEL=stable` (.github/workflows/release.yml). Any other build
//! checks nothing.
//!
//! 30 s after the start, then every 6 hours, the app fetches the signed manifest of its platform from the rolling
//! `desktop-gpui-stable` release of duvetchat/releases. It takes it only when it verifies under the public key it ships
//! (update-manifest), is for this platform and is newer than this version. Then it downloads each file the manifest
//! names into `.duvet-update` beside the executable, checking each one's size and SHA-256 as it comes. The title strip
//! then offers "Restart to update", which puts the files in place (the running ones renamed to `.old`, which the next
//! start deletes), opens the new executable and quits: nothing restarts by itself. Where the executable's folder can't
//! be written, it offers "Download update" instead, which opens the release's page.
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use gpui::{App, AppContext as _};
use sha2::{Digest, Sha256};
use update_manifest::Manifest;

/// The Ed25519 public key that signs the app's updates, its 32 raw bytes in base64. The release workflow signs with the
/// private half, the repository secret DESKTOP_GPUI_UPDATE_SIGNING_KEY; a copy of it is kept offline. A new key reaches
/// installed apps only through an update signed with this one.
pub const UPDATE_PUBLIC_KEY: &str = "MgILNFMTFWC9FyI1NBWKqlFto9Zqif1uej08IFvJtgg=";

/// Where the release's files are, and its page, for a version the app can't put in place itself.
const BASE_URL: &str = "https://github.com/duvetchat/releases/releases/download/desktop-gpui-stable";
pub const RELEASE_PAGE: &str = "https://github.com/duvetchat/releases/releases/tag/desktop-gpui-stable";

/// The release's address: DUVET_UPDATE_URL names another (a test's server); what's there still has to verify under the
/// key the app ships.
fn base_url() -> String {
    std::env::var("DUVET_UPDATE_URL").ok().filter(|u| !u.is_empty()).unwrap_or_else(|| BASE_URL.to_string()).trim_end_matches('/').to_string()
}

const FIRST_CHECK: Duration = Duration::from_secs(30);
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// The staging folder beside the executable, and the suffix of the files an update replaced.
const STAGING: &str = ".duvet-update";
const OLD: &str = ".old";

/// The channel this build was made for (the release workflow's DUVET_CHANNEL); none for a build of anyone else's.
pub fn channel() -> Option<&'static str> {
    option_env!("DUVET_CHANNEL").filter(|c| !c.is_empty())
}

/// The release files' prefix for this build: its channel, system and architecture (stable-win-x64 and the like).
pub fn platform(channel: &str) -> String {
    let os = if cfg!(windows) {
        "win"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
    format!("{channel}-{os}-{arch}")
}

/// What the title strip offers: restart into a version verified here, or download it.
#[derive(Clone, Debug, PartialEq)]
pub enum How {
    Restart,
    Download,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub version: String,
    pub how: How,
}

#[derive(Default)]
struct State {
    offer: Option<Offer>,
    /// The manifest of the version downloaded and checked, which Restart puts in place.
    verified: Option<Manifest>,
    /// Restart was pressed: the app is about to close.
    restarting: bool,
}

fn state() -> MutexGuard<'static, State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

pub fn offer() -> Option<Offer> {
    state().offer.clone()
}

pub fn restarting() -> bool {
    state().restarting
}

/// The executable, and its folder, which the manifest's paths are relative to.
fn exe() -> Option<(PathBuf, PathBuf)> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    Some((exe, dir))
}

/// The manifest's path of the executable: what Restart puts in the running executable's place, whatever it's named.
fn is_executable(path: &str) -> bool {
    path == "duvet-desktop" || path == "duvet-desktop.exe"
}

/// Where a manifest's file goes.
fn target(dir: &Path, exe: &Path, path: &str) -> PathBuf {
    if is_executable(path) { exe.to_path_buf() } else { dir.join(path) }
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Checks a while after the start, then every few hours, on a release build's channel only. What an earlier update
/// left goes first.
pub fn start(cx: &mut App) {
    let Some(channel) = channel() else { return };
    let channel = channel.to_string();
    cx.spawn(async move |cx| {
        cx.background_spawn(async { clean_up() }).await;
        cx.background_executor().timer(FIRST_CHECK).await;
        loop {
            let c = channel.clone();
            if let Err(e) = cx.background_spawn(async move { check(&c) }).await {
                log::warn!("[update] {e}");
            }
            if cx.update(|cx| cx.refresh_windows()).is_err() || offer().is_some() {
                break;
            }
            cx.background_executor().timer(CHECK_EVERY).await;
        }
    })
    .detach();
}

/// The files an earlier update replaced (kept as `.old` while they ran), and what an update left staged.
fn clean_up() {
    let Some((exe, dir)) = exe() else { return };
    let mut old = vec![with_suffix(&exe, OLD)];
    if let Ok(entries) = std::fs::read_dir(dir.join("native/core")) {
        for platform in entries.flatten() {
            if let Ok(files) = std::fs::read_dir(platform.path()) {
                old.extend(files.flatten().map(|f| f.path()).filter(|p| p.to_string_lossy().ends_with(OLD)));
            }
        }
    }
    for path in old.into_iter().filter(|p| p.exists()) {
        if let Err(e) = std::fs::remove_file(&path) {
            log::warn!("[update] {} wasn't deleted: {e}", path.display());
        }
    }
    let staging = dir.join(STAGING);
    if staging.exists() {
        if let Err(e) = std::fs::remove_dir_all(&staging) {
            log::warn!("[update] {} wasn't deleted: {e}", staging.display());
        }
    }
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(15)).timeout_read(Duration::from_secs(60)).redirects(5).build()
}

/// The manifest signed for this platform, when it verifies, is for this platform and is newer than this version; else
/// why not.
fn signed_manifest(channel: &str) -> Result<Manifest, String> {
    let prefix = platform(channel);
    let res = agent().get(&format!("{}/{prefix}-update.json", base_url())).call().map_err(|e| format!("no signed manifest: {e}"))?;
    let mut body = vec![];
    res.into_reader().take(64 * 1024).read_to_end(&mut body).map_err(|e| e.to_string())?;
    let json: serde_json::Value = serde_json::from_slice(&body).map_err(|_| "the manifest isn't JSON".to_string())?;
    let manifest = update_manifest::parse(&json).ok_or("the manifest isn't well formed")?;
    let public = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, UPDATE_PUBLIC_KEY).map_err(|e| e.to_string())?;
    if !update_manifest::verifies(&public, &manifest) {
        return Err("the manifest's signature doesn't verify".into());
    }
    if manifest.facts.platform != prefix {
        return Err(format!("the manifest is for {}", manifest.facts.platform));
    }
    let current = env!("CARGO_PKG_VERSION");
    if !update_manifest::is_newer(&manifest.facts.version, current) {
        return Err(format!("version {} isn't newer than {current}", manifest.facts.version));
    }
    if !manifest.facts.files.iter().any(|f| is_executable(&f.path)) {
        return Err("the manifest names no executable".into());
    }
    Ok(manifest)
}

/// Whether the app can put files in its own folders: each target's folder takes a file of its own.
fn can_apply(manifest: &Manifest) -> bool {
    let Some((exe, dir)) = exe() else { return false };
    manifest.facts.files.iter().all(|f| {
        let Some(folder) = target(&dir, &exe, &f.path).parent().map(Path::to_path_buf) else { return false };
        if std::fs::create_dir_all(&folder).is_err() {
            return false;
        }
        let probe = folder.join(".duvet-update-probe");
        let ok = std::fs::write(&probe, b"").is_ok();
        if ok {
            if let Err(e) = std::fs::remove_file(&probe) {
                log::warn!("[update] {} wasn't deleted: {e}", probe.display());
            }
        }
        ok
    })
}

/// Looks for a newer version, and offers it once its files are here and checked.
fn check(channel: &str) -> Result<(), String> {
    if offer().is_some() {
        return Ok(());
    }
    let manifest = signed_manifest(channel)?;
    let version = manifest.facts.version.clone();
    if !can_apply(&manifest) {
        state().offer = Some(Offer { version, how: How::Download });
        return Ok(());
    }
    let (_, dir) = exe().ok_or("the app's folder isn't known")?;
    let staging = dir.join(STAGING).join(&version);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    for (n, file) in manifest.facts.files.iter().enumerate() {
        let staged = staging.join(n.to_string());
        if let Err(e) = download(file, &staged) {
            if let Err(rm) = std::fs::remove_dir_all(&staging) {
                log::warn!("[update] {} wasn't deleted: {rm}", staging.display());
            }
            return Err(format!("{} didn't download: {e}", file.name));
        }
    }
    let mut s = state();
    s.verified = Some(manifest);
    s.offer = Some(Offer { version, how: How::Restart });
    Ok(())
}

/// A file of the release, its size and SHA-256 checked as it comes; one that isn't the file signed is deleted.
fn download(file: &update_manifest::File, to: &Path) -> Result<(), String> {
    let res = agent().get(&format!("{}/{}", base_url(), file.name)).call().map_err(|e| e.to_string())?;
    let mut reader = res.into_reader().take(file.size + 1);
    let mut out = std::fs::File::create(to).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut size = 0u64;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        size += n as u64;
        hasher.update(&buf[..n]);
        std::io::Write::write_all(&mut out, &buf[..n]).map_err(|e| e.to_string())?;
    }
    drop(out);
    let sha: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if size != file.size || sha != file.sha256 {
        if let Err(e) = std::fs::remove_file(to) {
            log::warn!("[update] {} wasn't deleted: {e}", to.display());
        }
        return Err("it isn't the file signed".into());
    }
    Ok(())
}

/// The title strip's button: the verified version goes in place and the app opens again on it, or the release's page
/// opens.
pub fn take(cx: &mut App) {
    let Some(offer) = offer() else { return };
    if restarting() {
        return;
    }
    if offer.how == How::Download {
        cx.open_url(RELEASE_PAGE);
        return;
    }
    state().restarting = true;
    cx.refresh_windows();
    match apply() {
        Ok(()) => cx.quit(),
        Err(e) => {
            log::error!("[update] the update wasn't applied: {e}");
            // Offered again, it can be tried again.
            state().restarting = false;
            cx.refresh_windows();
        }
    }
}

/// Each staged file in place, the running ones renamed to `.old` first; all put back as they were when one fails. Then
/// the new executable opens, with the same arguments.
fn apply() -> Result<(), String> {
    let manifest = state().verified.clone().ok_or("no update is ready")?;
    let (exe, dir) = exe().ok_or("the app's folder isn't known")?;
    let staging = dir.join(STAGING).join(&manifest.facts.version);
    let mut done: Vec<(PathBuf, Option<PathBuf>)> = vec![];
    let result = (|| -> Result<(), String> {
        for (n, file) in manifest.facts.files.iter().enumerate() {
            let to = target(&dir, &exe, &file.path);
            if let Some(folder) = to.parent() {
                std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
            }
            let old = with_suffix(&to, OLD);
            let kept = if to.exists() {
                if old.exists() {
                    std::fs::remove_file(&old).map_err(|e| format!("{}: {e}", old.display()))?;
                }
                std::fs::rename(&to, &old).map_err(|e| format!("{}: {e}", to.display()))?;
                Some(old)
            } else {
                None
            };
            done.push((to.clone(), kept));
            std::fs::rename(staging.join(n.to_string()), &to).map_err(|e| format!("{}: {e}", to.display()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mode = if is_executable(&file.path) { 0o755 } else { 0o644 };
                std::fs::set_permissions(&to, std::fs::Permissions::from_mode(mode)).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    })();
    if let Err(e) = result {
        for (to, kept) in done.into_iter().rev() {
            if to.exists() {
                if let Err(rm) = std::fs::remove_file(&to) {
                    log::warn!("[update] {} wasn't deleted: {rm}", to.display());
                }
            }
            if let Some(old) = kept {
                if let Err(back) = std::fs::rename(&old, &to) {
                    log::error!("[update] {} wasn't put back: {back}", to.display());
                }
            }
        }
        return Err(e);
    }
    std::process::Command::new(&exe).args(std::env::args_os().skip(1)).spawn().map_err(|e| format!("the new version didn't open: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_platform_names_the_system() {
        let p = platform("stable");
        assert!(["stable-win-x64", "stable-linux-x64", "stable-macos-arm64", "stable-macos-x64", "stable-linux-arm64", "stable-win-arm64"].contains(&p.as_str()));
    }

    #[test]
    fn the_shipped_key_reads() {
        let key = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, UPDATE_PUBLIC_KEY).unwrap();
        assert_eq!(key.len(), 32);
    }

    #[test]
    fn the_executable_goes_in_the_running_ones_place() {
        let (exe, dir) = (PathBuf::from("/opt/x/Duvet"), PathBuf::from("/opt/x"));
        assert_eq!(target(&dir, &exe, "duvet-desktop"), exe);
        assert_eq!(target(&dir, &exe, "native/core/linux-x64/libduvet_e2e_ffi.so"), dir.join("native/core/linux-x64/libduvet_e2e_ffi.so"));
        assert_eq!(with_suffix(&exe, OLD), PathBuf::from("/opt/x/Duvet.old"));
    }
}
