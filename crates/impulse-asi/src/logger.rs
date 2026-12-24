use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

static LOG_FILE: Mutex<Option<File>> = Mutex::new(None);
static LOG_ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn init(path: PathBuf, enabled: bool) {
    LOG_ENABLED.store(enabled, std::sync::atomic::Ordering::SeqCst);
    let _ = fs::create_dir_all(path.parent().unwrap_or_else(|| std::path::Path::new(".")));
    if let Ok(file) = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&path)
    {
        if let Ok(mut guard) = LOG_FILE.lock() {
            *guard = Some(file);
        }
    }
}

pub fn set_debug_enabled(enabled: bool) {
    LOG_ENABLED.store(enabled, std::sync::atomic::Ordering::SeqCst);
}

pub fn info(msg: &str) {
    if LOG_ENABLED.load(std::sync::atomic::Ordering::SeqCst) {
        write_line("INFO", msg);
    }
}

pub fn always(msg: &str) {
    write_line("IMPULSE", msg);
}

pub fn warn(msg: &str) {
    write_line("WARN", msg);
}

fn write_line(level: &str, msg: &str) {
    if let Ok(mut guard) = LOG_FILE.lock() {
        if let Some(file) = guard.as_mut() {
            let _ = writeln!(file, "[{level}] {msg}");
            let _ = file.flush();
        }
    }
}
