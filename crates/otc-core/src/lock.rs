use std::fs::{self, File, OpenOptions};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use fs2::FileExt;

use crate::sanitize_id_for_filename;

pub struct SessionLock {
    file: File,
}

impl SessionLock {
    pub fn try_acquire(state_dir: &Path, session_id: &str, timeout: Duration) -> Option<Self> {
        let locks_dir = state_dir.join("locks");
        fs::create_dir_all(&locks_dir).ok()?;
        let lock_path = locks_dir.join(format!("{}.lock", sanitize_id_for_filename(session_id)));
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)
            .ok()?;

        let deadline = Instant::now() + timeout;
        loop {
            match file.try_lock_exclusive() {
                Ok(()) => return Some(Self { file }),
                Err(_) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(15));
                }
                Err(_) => return None,
            }
        }
    }
}

impl Drop for SessionLock {
    fn drop(&mut self) {
        let _ = FileExt::unlock(&self.file);
    }
}
