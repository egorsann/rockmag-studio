//! Panic logger writing `crash.log` next to settings.txt.

use std::path::{Path, PathBuf};

pub fn log_path() -> PathBuf {
    crate::prefs::config_dir().join("crash.log")
}

/// The one-line message of the most recent panic, kept next to `crash.log` so the next start can show it even though
/// nothing survives in memory. Removed after being read, so a crash is announced exactly once.
fn marker_in(dir: &Path) -> PathBuf {
    dir.join("crash.last")
}

pub fn write_marker(dir: &Path, text: &str) {
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(marker_in(dir), format!("{text}\n"));
}

/// Reads and removes the marker of `dir`; `None` when there is no unread crash.
pub fn take_unread_from(dir: &Path) -> Option<String> {
    let p = marker_in(dir);
    let t = std::fs::read_to_string(&p).ok()?;
    let _ = std::fs::remove_file(&p);
    let t = t.trim().to_string();
    (!t.is_empty()).then_some(t)
}

/// The message of the most recent crash that has not been shown yet (the marker file is removed after reading).
pub fn take_unread() -> Option<String> {
    take_unread_from(&crate::prefs::config_dir())
}

fn payload_text(info: &std::panic::PanicHookInfo<'_>) -> String {
    let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = info.payload().downcast_ref::<String>() {
        s.clone()
    } else {
        "panic".to_string()
    };
    match info.location() {
        Some(l) => format!(
            "{msg} (at {}:{})",
            l.file()
                .replace('\\', "/")
                .rsplit("/crates/")
                .next()
                .unwrap_or(l.file()),
            l.line()
        ),
        None => msg,
    }
}

pub fn install() {
    std::panic::set_hook(Box::new(|info| {
        let text = payload_text(info);
        let thread = std::thread::current();
        let bt = std::backtrace::Backtrace::force_capture();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let line = format!(
            "[unix {stamp}] RockMag Studio {} on {} / thread {}: {text}\n{bt}\n\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            thread.name().unwrap_or("?")
        );
        let p = log_path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
            write_marker(d, &text);
        }
        if std::fs::metadata(&p).map_or(false, |m| m.len() > 256 * 1024) {
            let _ = std::fs::remove_file(&p);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
            use std::io::Write;
            let _ = f.write_all(line.as_bytes());
        }
    }));
}
