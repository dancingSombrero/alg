//! A small log file in the app's log folder: what ran, how it ended, and the
//! technical text behind the messages the window shows.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use jiff::Timestamp;

/// Past this the file becomes `alg.old.log`, replacing the one before it.
const MAX_BYTES: u64 = 1_000_000;

pub struct Log {
    dir: PathBuf,
    max: u64,
    lock: Mutex<()>,
}

impl Log {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            max: MAX_BYTES,
            lock: Mutex::new(()),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Adds a line. Logging never fails the work it describes.
    pub fn line(&self, text: &str) {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = self.write(text);
    }

    fn write(&self, text: &str) -> std::io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let path = self.dir.join("alg.log");
        if fs::metadata(&path).is_ok_and(|m| m.len() > self.max) {
            fs::rename(&path, self.dir.join("alg.old.log"))?;
        }
        let now = Timestamp::now().strftime("%Y-%m-%dT%H:%M:%SZ");
        let mut f = OpenOptions::new().create(true).append(true).open(path)?;
        writeln!(f, "{now} {}", text.replace('\n', " | "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_and_rotates() {
        let dir = std::env::temp_dir().join(format!("alg-log-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut log = Log::new(dir.join("logs"));
        log.max = 100;
        log.line("one\ntwo");
        log.line(&"x".repeat(100));
        let first = fs::read_to_string(log.dir().join("alg.log")).unwrap();
        assert!(first.lines().count() == 2 && first.contains("Z one | two"));
        log.line("three");
        let now = fs::read_to_string(log.dir().join("alg.log")).unwrap();
        assert!(now.ends_with("Z three\n") && now.lines().count() == 1);
        assert_eq!(
            fs::read_to_string(log.dir().join("alg.old.log")).unwrap(),
            first
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
