//! When the relay may start after a gateway `Ready`: once every guild's data has arrived.

use std::collections::HashSet;
use std::time::{Duration, Instant};

/// A guild whose data never arrives (say, it fails to parse) must not stall the relay for good.
const GUILD_WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opened {
    AllGuilds,
    TimedOut { missing: usize },
}

#[derive(Debug, Default)]
pub struct ReadyGate {
    pending: HashSet<u64>,
    deadline: Option<Instant>,
    open: bool,
}

impl ReadyGate {
    pub fn on_ready(&mut self, guilds: impl IntoIterator<Item = u64>, now: Instant) {
        self.pending = guilds.into_iter().collect();
        self.deadline = Some(now + GUILD_WAIT);
        self.open = false;
    }

    pub fn on_guild(&mut self, id: u64) {
        self.pending.remove(&id);
    }

    /// `Some` exactly once per `Ready`, when the gate opens.
    pub fn poll(&mut self, now: Instant) -> Option<Opened> {
        let deadline = self.deadline?;
        let opened = if self.pending.is_empty() {
            Opened::AllGuilds
        } else if now >= deadline {
            Opened::TimedOut {
                missing: self.pending.len(),
            }
        } else {
            return None;
        };
        self.deadline = None;
        self.open = true;
        Some(opened)
    }

    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// While shut after a `Ready`: when `poll` opens it regardless.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        self.deadline
    }
}
