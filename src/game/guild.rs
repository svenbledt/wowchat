//! Guild query and roster (GamePacketHandler.scala `handleGuildQuery`, TBC `parseGuildRoster`).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::reader::Reader;

#[derive(Debug, Clone, PartialEq)]
pub struct GuildMember {
    pub name: String,
    pub online: bool,
    pub class: u8,
    pub level: u8,
    pub zone: u32,
    /// Fractional days since the last logout; 0 while online.
    pub last_logoff_days: f32,
    pub public_note: String,
    pub officer_note: String,
}

/// What the bridge knows of the guild after each roster answer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GuildSnapshot {
    pub name: String,
    pub ranks: BTreeMap<u8, String>,
    pub motd: Option<String>,
    pub members: BTreeMap<u64, GuildMember>,
}

/// SMSG_GUILD_QUERY: the guild's name and its non-empty rank names by index.
#[must_use]
pub fn parse_guild_query_wotlk(body: &[u8]) -> Option<(String, BTreeMap<u8, String>)> {
    let mut r = Reader::new(body);
    r.skip(4)?;
    let name = r.cstring()?;
    let mut ranks = BTreeMap::new();
    for i in 0..10u8 {
        let rank = r.cstring()?;
        if !rank.is_empty() {
            ranks.insert(i, rank);
        }
    }
    Some((name, ranks))
}

/// SMSG_GUILD_ROSTER (TBC and WotLK): the guild MOTD and the members by guid.
#[must_use]
pub fn parse_roster_tbc(body: &[u8]) -> Option<(String, BTreeMap<u64, GuildMember>)> {
    let mut r = Reader::new(body);
    let count = r.u32()?;
    let motd = r.cstring()?;
    r.cstring()?;
    let ranks = r.u32()?;
    r.skip(usize::try_from(ranks).ok()?.checked_mul(8 + 48)?)?;
    let mut members = BTreeMap::new();
    for _ in 0..count {
        let guid = r.u64()?;
        let online = r.u8()? != 0;
        let name = r.cstring()?;
        r.skip(4)?;
        let level = r.u8()?;
        let class = r.u8()?;
        r.skip(1)?;
        let zone = r.u32()?;
        let last_logoff_days = if online { 0.0 } else { f32::from_bits(r.u32()?) };
        let public_note = r.cstring()?;
        let officer_note = r.cstring()?;
        members.insert(
            guid,
            GuildMember {
                name,
                online,
                class,
                level,
                zone,
                last_logoff_days,
                public_note,
                officer_note,
            },
        );
    }
    Some((motd, members))
}

/// The session's guild knowledge, and the Scala rule that roster requests are 60 s apart.
#[derive(Debug, Default)]
pub struct GuildState {
    snapshot: GuildSnapshot,
    last_request: Option<Instant>,
}

const ROSTER_GAP: Duration = Duration::from_secs(60);

impl GuildState {
    /// Whether a roster request may go out now; stamps it if so.
    pub fn request_roster(&mut self, now: Instant) -> bool {
        if self
            .last_request
            .is_some_and(|at| now.duration_since(at) < ROSTER_GAP)
        {
            return false;
        }
        self.last_request = Some(now);
        true
    }

    /// An immediate request (after a guild event) that the timer then waits 60 s from.
    pub fn stamp_request(&mut self, now: Instant) {
        self.last_request = Some(now);
    }

    pub fn on_query(&mut self, name: String, ranks: BTreeMap<u8, String>) {
        self.snapshot.name = name;
        self.snapshot.ranks = ranks;
    }

    pub fn on_roster(&mut self, motd: String, members: BTreeMap<u64, GuildMember>) -> Arc<GuildSnapshot> {
        self.snapshot.motd = Some(motd);
        self.snapshot.members = members;
        Arc::new(self.snapshot.clone())
    }

    #[must_use]
    pub fn snapshot(&self) -> &GuildSnapshot {
        &self.snapshot
    }
}
