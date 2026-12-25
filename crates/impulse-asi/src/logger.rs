use std::fs::File;
use std::io::Write;
use std::sync::Mutex;

use crate::storage::ModsDir;

static LOG_FILE: Mutex<Option<File>> = Mutex::new(None);

pub fn configure(dir: Option<&ModsDir>, enabled: bool) {
    if let Ok(mut file) = LOG_FILE.lock() {
        if !enabled {
            *file = None;
        } else if file.is_none() {
            *file = dir.and_then(|dir| dir.open_log().ok());
        }
    }
}

pub fn info(msg: &str) {
    write_line("INFO", msg);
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
