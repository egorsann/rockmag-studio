//! Update checker and self-updater for ARM Curve Studio.
//!
//! Queries GitHub Releases (`egorsann/arm-curve-studio`), compares versions, verifies SHA-256
//! against the attached `.sha256` asset (or GitHub's digest), swaps the binary in place,
//! and offers a restart.

use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub const REPO: &str = "egorsann/arm-curve-studio";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

pub fn asset_name() -> &'static str {
    if cfg!(windows) {
        "arm-curve-studio-windows-x64.exe"
    } else {
        "arm-curve-studio-linux-x64"
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub page: String,
    pub url: String,
    pub sha_url: Option<String>,
    pub digest: Option<String>,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Downloading,
    Ready(String),
    Offline(String),
    Failed(String),
}

enum Msg {
    Checked(Result<Option<Release>, String>),
    Installed(Result<String, String>),
}

pub struct Updater {
    pub state: State,
    pub window: bool,
    pub restart_on_exit: bool,
    pub manual: bool,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    pub done: Arc<AtomicU64>,
    pub total: Arc<AtomicU64>,
}

impl Default for Updater {
    fn default() -> Self {
        let (tx, rx) = channel();
        Updater {
            state: State::Idle,
            window: false,
            restart_on_exit: false,
            manual: false,
            tx,
            rx,
            done: Arc::new(AtomicU64::new(0)),
            total: Arc::new(AtomicU64::new(0)),
        }
    }
}

static EXE: OnceLock<PathBuf> = OnceLock::new();

pub fn exe_path() -> Option<PathBuf> {
    if EXE.get().is_none() {
        if let Ok(p) = std::env::current_exe() {
            let _ = EXE.set(p);
        }
    }
    EXE.get().cloned()
}

#[allow(dead_code)] // Used by the standalone binary target
pub fn clean_leftovers() {
    if let Some(exe) = exe_path() {
        let _ = std::fs::remove_file(old_path(&exe));
        let _ = std::fs::remove_file(new_path(&exe));
    }
}

fn old_path(exe: &Path) -> PathBuf {
    let mut s = exe.as_os_str().to_owned();
    s.push(".old");
    PathBuf::from(s)
}

fn new_path(exe: &Path) -> PathBuf {
    let mut s = exe.as_os_str().to_owned();
    s.push(".new");
    PathBuf::from(s)
}

impl Updater {
    pub fn check(&mut self, ctx: &egui::Context, manual: bool) {
        if matches!(self.state, State::Checking | State::Downloading) {
            return;
        }
        self.state = State::Checking;
        self.manual = manual;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let r = fetch_latest();
            let _ = tx.send(Msg::Checked(r));
            ctx.request_repaint();
        });
    }

    pub fn install(&mut self, ctx: &egui::Context, rel: Release) {
        if matches!(self.state, State::Downloading) {
            return;
        }
        self.state = State::Downloading;
        self.done.store(0, Ordering::Relaxed);
        self.total.store(rel.size, Ordering::Relaxed);
        let (tx, ctx, done, total) = (
            self.tx.clone(),
            ctx.clone(),
            self.done.clone(),
            self.total.clone(),
        );
        std::thread::spawn(move || {
            let r = download_and_replace(&rel, &done, &total).map(|_| rel.version.clone());
            let _ = tx.send(Msg::Installed(r));
            ctx.request_repaint();
        });
    }

    pub fn poll(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Checked(Ok(Some(r))) => self.state = State::Available(r),
                Msg::Checked(Ok(None)) => self.state = State::UpToDate,
                Msg::Checked(Err(e)) => self.state = State::Offline(e),
                Msg::Installed(Ok(v)) => self.state = State::Ready(v),
                Msg::Installed(Err(e)) => self.state = State::Failed(e),
            }
        }
    }
}

pub fn spawn_new() {
    if let Some(exe) = exe_path() {
        let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
        let _ = std::process::Command::new(exe).args(args).spawn();
    }
}

fn agent(secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(secs)))
        .user_agent(format!("ARM-Curve-Studio/{CURRENT} (update check)"))
        .build()
        .into()
}

fn fetch_latest() -> Result<Option<Release>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let body = agent(15)
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(404) => "No release published yet.".to_string(),
            ureq::Error::StatusCode(403) | ureq::Error::StatusCode(429) => {
                "GitHub is limiting requests from this network; try again later.".to_string()
            }
            e => format!("No connection to GitHub ({e})."),
        })?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    parse_release(&body, CURRENT, asset_name())
}

pub fn parse_release(json: &str, current: &str, asset: &str) -> Result<Option<Release>, String> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("Unreadable answer from GitHub ({e})."))?;
    let tag = v["tag_name"]
        .as_str()
        .ok_or("The release has no version tag.")?;
    let (Some(new), Some(cur)) = (parse_version(tag), parse_version(current)) else {
        return Err(format!("Cannot read version '{tag}'."));
    };
    if new <= cur || v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true)
    {
        return Ok(None);
    }
    let assets = v["assets"].as_array().cloned().unwrap_or_default();
    let find = |name: &str| assets.iter().find(|a| a["name"].as_str() == Some(name));
    let mut matched = find(asset);
    if matched.is_none() && asset == "arm-curve-studio-windows-x64.exe" {
        matched = find("ARM Curve Studio.exe");
    }
    let Some(a) = matched else {
        return Ok(None);
    };
    let matched_name = a["name"].as_str().unwrap_or(asset);
    let url = a["browser_download_url"]
        .as_str()
        .ok_or("The release file has no download link.")?
        .to_string();
    let digest = a["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .map(|d| d.to_ascii_lowercase());
    let sha_url = find(&format!("{matched_name}.sha256"))
        .and_then(|s| s["browser_download_url"].as_str())
        .map(|s| s.to_string());
    Ok(Some(Release {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        notes: v["body"].as_str().unwrap_or("").trim().to_string(),
        page: v["html_url"].as_str().unwrap_or("").to_string(),
        url,
        sha_url,
        digest,
        size: a["size"].as_u64().unwrap_or(0),
    }))
}

pub fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let core = s.split(['-', '+']).next()?;
    let mut it = core.split('.');
    let major = it.next()?.parse().ok()?;
    let minor = it.next().map_or(Some(0), |p| p.parse().ok())?;
    let patch = it.next().map_or(Some(0), |p| p.parse().ok())?;
    if it.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn parse_sha_file(text: &str) -> Option<String> {
    let h = text.split_whitespace().next()?.to_ascii_lowercase();
    (h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())).then_some(h)
}

pub fn looks_like_executable(head: &[u8]) -> bool {
    if cfg!(windows) {
        head.starts_with(b"MZ")
    } else {
        head.starts_with(b"\x7fELF")
    }
}

fn download_and_replace(
    rel: &Release,
    done: &AtomicU64,
    total: &AtomicU64,
) -> Result<(), String> {
    let exe = exe_path().ok_or("Cannot find where the program is located.")?;
    let want = match (&rel.sha_url, &rel.digest) {
        (Some(u), _) => {
            let t = agent(30)
                .get(u)
                .call()
                .map_err(|e| format!("Checksum download failed ({e})."))?
                .body_mut()
                .read_to_string()
                .map_err(|e| e.to_string())?;
            parse_sha_file(&t).ok_or("The release checksum file is unreadable.")?
        }
        (None, Some(d)) => d.clone(),
        (None, None) => {
            return Err("The release carries no SHA-256 checksum, so it was not installed.".into())
        }
    };

    let tmp = new_path(&exe);
    let got = save_checked(rel, &tmp, done, total);
    let sum = match got {
        Ok(s) => s,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
    };
    if sum != want {
        let _ = std::fs::remove_file(&tmp);
        return Err("Downloaded file failed SHA-256 verification; nothing was installed.".into());
    }
    let mut head = [0u8; 4];
    let ok = std::fs::File::open(&tmp)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && looks_like_executable(&head);
    if !ok {
        let _ = std::fs::remove_file(&tmp);
        return Err("Downloaded file is not a valid executable for this system.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
    }
    swap(&exe, &tmp).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

fn save_checked(
    rel: &Release,
    tmp: &Path,
    done: &AtomicU64,
    total: &AtomicU64,
) -> Result<String, String> {
    let dir_hint = "The folder of the program cannot be written to (put the program in a folder you own, or download the new version by hand)";
    let mut out = std::fs::File::create(tmp).map_err(|e| format!("{dir_hint}: {e}"))?;
    let mut resp = agent(600)
        .get(&rel.url)
        .call()
        .map_err(|e| format!("Download failed ({e})."))?;
    if let Some(n) = resp.body().content_length() {
        total.store(n, Ordering::Relaxed);
    }
    let mut reader = resp.body_mut().with_config().limit(1 << 30).reader();
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Download interrupted ({e})."))?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        out.write_all(&buf[..n])
            .map_err(|e| format!("Cannot write the new file ({e})."))?;
        done.fetch_add(n as u64, Ordering::Relaxed);
    }
    out.flush().map_err(|e| e.to_string())?;
    out.sync_all().ok();
    Ok(hex(&hash.finalize()))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn swap(exe: &Path, new: &Path) -> Result<(), String> {
    if cfg!(windows) {
        let old = old_path(exe);
        let _ = std::fs::remove_file(&old);
        std::fs::rename(exe, &old).map_err(|e| {
            format!("Cannot replace the running program ({e}); put it in a folder you own.")
        })?;
        if let Err(e) = std::fs::rename(new, exe) {
            let _ = std::fs::rename(&old, exe);
            return Err(format!("Cannot put the new program in place ({e})."));
        }
        Ok(())
    } else {
        std::fs::rename(new, exe).map_err(|e| {
            format!("Cannot replace the program ({e}); put it in a folder you own.")
        })
    }
}

pub fn mb(n: u64) -> String {
    format!("{:.1} MB", n as f64 / 1_048_576.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_numbers() {
        assert_eq!(parse_version("v0.3.0"), Some((0, 3, 0)));
        assert_eq!(parse_version("1.2"), Some((1, 2, 0)));
        assert_eq!(parse_version("V2.4.5-beta1"), Some((2, 4, 5)));
        assert!(parse_version("v0.10.0") > parse_version("v0.9.9"));
        assert_eq!(parse_version("not-a-ver"), None);
    }

    fn release_json(tag: &str) -> String {
        format!(
            r#"{{"tag_name":"{tag}","html_url":"https://github.com/egorsann/arm-curve-studio/releases/tag/{tag}","body":"Release notes","draft":false,"prerelease":false,
            "assets":[
              {{"name":"arm-curve-studio-windows-x64.exe","size":123456,"browser_download_url":"https://example.invalid/win.exe","digest":"sha256:BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB"}},
              {{"name":"arm-curve-studio-windows-x64.exe.sha256","size":90,"browser_download_url":"https://example.invalid/win.sha256"}},
              {{"name":"arm-curve-studio-linux-x64","size":456789,"browser_download_url":"https://example.invalid/linux"}},
              {{"name":"arm-curve-studio-linux-x64.sha256","size":90,"browser_download_url":"https://example.invalid/linux.sha256"}}]}}"#
        )
    }

    #[test]
    fn parse_release_matching_and_fallback() {
        let r = parse_release(
            &release_json("v0.5.0"),
            "0.4.0",
            "arm-curve-studio-windows-x64.exe",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.version, "0.5.0");
        assert_eq!(r.sha_url.as_deref(), Some("https://example.invalid/win.sha256"));
        assert_eq!(r.digest.as_deref(), Some(&"b".repeat(64) as &str));

        assert_eq!(
            parse_release(
                &release_json("v0.5.0"),
                "0.5.0",
                "arm-curve-studio-windows-x64.exe"
            )
            .unwrap(),
            None
        );

        let legacy = r#"{"tag_name":"v0.5.0","html_url":"https://x","body":"","draft":false,"prerelease":false,"assets":[{"name":"ARM Curve Studio.exe","size":10,"browser_download_url":"https://x/old.exe"}]}"#;
        assert!(
            parse_release(legacy, "0.2.0", "arm-curve-studio-windows-x64.exe")
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn checksum_and_swap() {
        let h = "a".repeat(64);
        assert_eq!(
            parse_sha_file(&format!("{h}  arm-curve-studio-windows-x64.exe\n")),
            Some(h)
        );
        assert_eq!(parse_sha_file("short file.exe"), None);

        let dir = std::env::temp_dir().join(format!("arm-curve-update-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("prog");
        std::fs::write(&exe, b"OLD").unwrap();
        let new = new_path(&exe);
        std::fs::write(&new, b"NEW").unwrap();
        swap(&exe, &new).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"NEW");
        assert!(!new.exists());
        std::fs::remove_dir_all(&dir).ok();
    }
}
