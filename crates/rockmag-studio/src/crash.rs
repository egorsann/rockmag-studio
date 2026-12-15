//! Panic logger writing `crash.log` next to settings.txt.

use std::path::PathBuf;
use std::sync::Mutex;

static LAST: Mutex<Option<String>> = Mutex::new(None);

pub fn log_path() -> PathBuf {
    crate::prefs::config_dir().join("crash.log")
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
        if let Ok(mut g) = LAST.lock() {
            *g = Some(text.clone());
        }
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

pub fn take_last() -> Option<String> {
    LAST.lock().ok().and_then(|mut g| g.take())
}
