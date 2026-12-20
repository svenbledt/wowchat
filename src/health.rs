//! Heartbeat file for the Docker health check: the session touches it, `--healthcheck` reads its age.

use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use tracing::warn;

pub const HEARTBEAT_PATH: &str = "/tmp/wowchat-heartbeat";
/// Twice the 60 s read-idle timeout: a live connection always beats within it.
pub const MAX_AGE: Duration = Duration::from_secs(120);
const WRITE_EVERY: Duration = Duration::from_secs(10);

pub struct Heartbeat {
    path: PathBuf,
    last: Option<Instant>,
    warned: bool,
}

impl Heartbeat {
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            last: None,
            warned: false,
        }
    }

    pub fn beat(&mut self, now: Instant) {
        if self
            .last
            .is_some_and(|last| now.saturating_duration_since(last) < WRITE_EVERY)
        {
            return;
        }
        self.last = Some(now);
        let touched = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&self.path)
            .and_then(|f| f.set_modified(SystemTime::now()));
        if let Err(e) = touched
            && !self.warned
        {
            self.warned = true;
            warn!("cannot write the health heartbeat {}: {e}", self.path.display());
        }
    }
}

#[must_use]
pub fn is_fresh(path: &Path, max_age: Duration, now: SystemTime) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .is_ok_and(|modified| now.duration_since(modified).unwrap_or_default() <= max_age)
}
