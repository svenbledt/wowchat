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
    parse_roster(body, 8 + 48, true)
}

/// Vanilla ranks are 4 bytes and members have no byte after the class.
#[must_use]
pub fn parse_roster_vanilla(body: &[u8]) -> Option<(String, BTreeMap<u64, GuildMember>)> {
    parse_roster(body, 4, false)
}

fn parse_roster(
    body: &[u8],
    rank_len: usize,
    tbc_byte: bool,
) -> Option<(String, BTreeMap<u64, GuildMember>)> {
    let mut r = Reader::new(body);
    let count = r.u32()?;
    let motd = r.cstring()?;
    r.cstring()?;
    let ranks = r.u32()?;
    r.skip(usize::try_from(ranks).ok()?.checked_mul(rank_len)?)?;
    let mut members = BTreeMap::new();
    for _ in 0..count {
        let guid = r.u64()?;
        let online = r.u8()? != 0;
        let name = r.cstring()?;
        r.skip(4)?;
        let level = r.u8()?;
        let class = r.u8()?;
        if tbc_byte {
            r.skip(1)?;
        }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuildEventKind {
    Promoted,
    Demoted,
    Motd,
    Joined,
    Left,
    Removed,
    Online,
    Offline,
}

impl GuildEventKind {
    #[must_use]
    pub fn config_key(self) -> &'static str {
        match self {
            Self::Promoted => "promoted",
            Self::Demoted => "demoted",
            Self::Motd => "motd",
            Self::Joined => "joined",
            Self::Left => "left",
            Self::Removed => "removed",
            Self::Online => "online",
            Self::Offline => "offline",
        }
    }
}

/// SMSG_GUILD_EVENT: `u8 event, u8 count, count × cstring`; Cataclysm numbers its events differently.
#[must_use]
pub fn parse_guild_event(body: &[u8], cataclysm: bool) -> Option<(GuildEventKind, Vec<String>)> {
    let mut r = Reader::new(body);
    let id = r.u8()?;
    let kind = match (cataclysm, id) {
        (false, 0x00) | (true, 0x01) => GuildEventKind::Promoted,
        (false, 0x01) | (true, 0x02) => GuildEventKind::Demoted,
        (false, 0x02) | (true, 0x03) => GuildEventKind::Motd,
        (false, 0x03) | (true, 0x04) => GuildEventKind::Joined,
        (false, 0x04) | (true, 0x05) => GuildEventKind::Left,
        (false, 0x05) | (true, 0x06) => GuildEventKind::Removed,
        (false, 0x0C) | (true, 0x10) => GuildEventKind::Online,
        (false, 0x0D) | (true, 0x11) => GuildEventKind::Offline,
        _ => return None,
    };
    let count = r.u8()?;
    let strings = (0..count).map(|_| r.cstring()).collect::<Option<Vec<_>>>()?;
    Some((kind, strings))
}

/// What the session does about one guild event (`handleGuildEvent`).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct EventOutcome {
    /// Pass it to the bridge, which posts it if that notification is enabled.
    pub notify: bool,
    /// (target, text) of the welcome whisper.
    pub whisper: Option<(String, String)>,
    /// (bot level, minimum level) when a welcome whisper was due but the bot is too low.
    pub whisper_refused: Option<(u32, u32)>,
    pub refresh: bool,
}

#[must_use]
pub fn event_outcome(
    kind: GuildEventKind,
    strings: &[String],
    character: &str,
    roster: &GuildSnapshot,
    welcome: Option<&crate::config::WelcomeMessageConfig>,
) -> EventOutcome {
    if strings.iter().all(|s| s.trim().is_empty()) {
        return EventOutcome::default();
    }
    if kind != GuildEventKind::Motd && strings.first().is_some_and(|s| s.eq_ignore_ascii_case(character)) {
        return EventOutcome::default();
    }
    let mut out = EventOutcome {
        notify: true,
        refresh: true,
        ..EventOutcome::default()
    };
    if kind == GuildEventKind::Joined
        && let Some(w) = welcome.filter(|w| w.enabled)
        && let Some(name) = strings.first()
    {
        let level = roster
            .members
            .values()
            .find(|m| m.name.eq_ignore_ascii_case(character))
            .map_or(0, |m| u32::from(m.level));
        if level >= w.min_level {
            out.whisper = Some((name.clone(), w.message.replace("%user", name)));
        } else {
            out.whisper_refused = Some((level, w.min_level));
        }
    }
    out
}

/// The hourly announcement's text: `\\`, `\'` and `\"` unescaped in that order.
#[must_use]
pub fn hourly_text(message: &str) -> String {
    message
        .replace("\\\\", "\\")
        .replace("\\'", "'")
        .replace("\\\"", "\"")
}

/// One `SMSG_WHO` result; class, race and zone are ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WhoEntry {
    pub name: String,
    pub guild: String,
    pub level: u32,
    pub class: u8,
    pub race: u32,
    pub zone: u32,
}

/// CMSG_WHO for one name: any level 0-100, any race and class, no zones or extra strings.
#[must_use]
pub fn build_who(name: &str) -> bytes::Bytes {
    use bytes::BufMut as _;
    let mut b = bytes::BytesMut::with_capacity(26 + name.len());
    b.put_u32_le(0);
    b.put_u32_le(100);
    b.put_slice(name.as_bytes());
    b.put_slice(&[0, 0]);
    b.put_u32_le(u32::MAX);
    b.put_u32_le(u32::MAX);
    b.put_u32_le(0);
    b.put_u32_le(0);
    b.freeze()
}

/// SMSG_WHO (TBC and WotLK carry a gender byte before the zone).
#[must_use]
pub fn parse_who_wotlk(body: &[u8]) -> Option<Vec<WhoEntry>> {
    parse_who(body, true)
}

/// SMSG_WHO; Vanilla has no gender byte.
#[must_use]
pub fn parse_who(body: &[u8], gender: bool) -> Option<Vec<WhoEntry>> {
    let mut r = Reader::new(body);
    let count = r.u32()?;
    r.u32()?;
    (0..count)
        .map(|_| {
            let name = r.cstring()?;
            let guild = r.cstring()?;
            let level = r.u32()?;
            let class = u8::try_from(r.u32()? & 0xFF).ok()?;
            let race = r.u32()?;
            if gender {
                r.skip(1)?;
            }
            let zone = r.u32()?;
            Some(WhoEntry {
                name,
                guild,
                level,
                class,
                race,
                zone,
            })
        })
        .collect()
}
