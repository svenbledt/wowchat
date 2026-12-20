//! What differs between expansions, behind one trait (one GamePacketHandler*.scala each).

use std::collections::BTreeMap;

use bytes::{BufMut as _, Bytes, BytesMut};

use super::GameCodec;
use super::events::ChatMessage;
use super::guild::{GuildEventKind, GuildMember, GuildSnapshot, WhoEntry};
use super::opcodes::Op;
use super::reader::Reader;
use super::warden::WardenHandler;
use crate::config::Expansion;

pub mod cata;
pub mod mop;
pub mod tbc;
pub mod vanilla;
pub mod wotlk;

pub struct AuthInput<'a> {
    pub account: &'a [u8],
    pub build: u16,
    pub realm_id: u32,
    /// The whole SMSG_AUTH_CHALLENGE body; each expansion finds its server seed in it.
    pub challenge: &'a [u8],
    pub client_seed: u32,
    pub session_key: &'a [u8; 40],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Character {
    pub guid: u64,
    pub name: String,
    pub race: u8,
    pub guild_guid: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedChat {
    Message(ChatMessage),
    Achievement { guid: u64, id: u32 },
}

/// Roster answer: the guild MOTD and the members by guid.
pub type Roster = (String, BTreeMap<u64, GuildMember>);

/// Chat-type numbers in and out are the bridge's (TBC) numbering; each protocol renumbers.
pub trait Protocol: Send + Sync {
    /// `None` when the challenge is too short to hold the server seed.
    fn auth_session(&self, a: &AuthInput<'_>) -> Option<Bytes>;
    /// The auth result code (0x0C is OK) and, when queued, the queue position.
    fn auth_result(&self, body: &[u8]) -> (Option<u8>, Option<u32>);
    fn find_character(&self, body: &[u8], wanted_lower: &str) -> Option<Character>;
    fn player_login(&self, guid: u64) -> Bytes;
    fn join_channel(&self, id: u32, name: &str) -> Bytes;
    fn parse_chat(
        &self,
        op: Op,
        body: &[u8],
        self_guid: u64,
        wants: &dyn Fn(u8, Option<&str>) -> bool,
    ) -> Option<ParsedChat>;
    /// The opcode and body, or `None` for a chat type this expansion cannot send.
    fn build_chat(&self, tp: u8, lang: i32, text: &str, target: Option<&str>) -> Option<(u16, Bytes)>;
    fn name_query(&self, guid: u64) -> Bytes;
    fn parse_name(&self, body: &[u8]) -> Option<(u64, String, u8)>;
    fn parse_invalidate(&self, body: &[u8]) -> Option<u64>;
    fn who(&self, name: &str) -> Bytes;
    fn parse_who(&self, body: &[u8]) -> Option<Vec<WhoEntry>>;
    fn guild_query(&self, guild_guid: u64, self_guid: u64) -> Bytes;
    fn parse_guild_query(&self, body: &[u8]) -> Option<(String, BTreeMap<u8, String>)>;
    fn guild_roster(&self) -> Bytes;
    fn parse_roster(&self, body: &[u8]) -> Option<Roster>;
    /// SMSG_GUILD_EVENT, or one of MoP's per-event packets, which name members by guid.
    fn parse_guild_event(
        &self,
        op: Op,
        body: &[u8],
        roster: &GuildSnapshot,
    ) -> Option<(GuildEventKind, Vec<String>)>;
    fn parse_motd(&self, body: &[u8]) -> Vec<String>;
    fn parse_notification(&self, body: &[u8]) -> Option<String>;
    fn parse_server_message(&self, body: &[u8]) -> Option<String>;
    /// Whether CMSG_KEEP_ALIVE is sent (TBC and later).
    fn keep_alive(&self) -> bool;
    fn time_sync(&self) -> bool;
    fn codec(&self) -> GameCodec;
    /// The answer to Cataclysm's WOW_CONNECTION greeting.
    fn wow_connection(&self) -> Option<Bytes> {
        None
    }
    fn warden(&self, session_key: &[u8]) -> Box<dyn WardenHandler>;
}

#[must_use]
pub fn for_expansion(e: Expansion) -> Box<dyn Protocol> {
    match e {
        Expansion::Vanilla => Box::new(vanilla::Vanilla),
        Expansion::Tbc => Box::new(tbc::Tbc),
        Expansion::Cataclysm => Box::new(cata::Cata),
        Expansion::Mop => Box::new(mop::Mop),
        Expansion::Wotlk => Box::new(wotlk::Wotlk),
    }
}

/// `parseAuthResponse` and the queue position Scala logs for AUTH_WAIT_QUEUE.
pub(super) fn auth_result(body: &[u8]) -> (Option<u8>, Option<u32>) {
    let mut r = Reader::new(body);
    let code = r.u8();
    if code != Some(0x1B) {
        return (code, None);
    }
    if r.remaining() >= 14 {
        r.skip(10);
    }
    (code, Some(r.u32().unwrap_or(0)))
}

/// SMSG_CHAR_ENUM up to Cataclysm; `tail` is what follows the guild id of one character.
fn find_character(body: &[u8], wanted_lower: &str, tail: usize) -> Option<Character> {
    let mut r = Reader::new(body);
    for _ in 0..r.u8()? {
        let guid = r.u64()?;
        let name = r.cstring()?;
        let race = r.u8()?;
        r.skip(8 + 4 + 4 + 12)?;
        let guild_guid = u64::from(r.u32()?);
        if name.to_lowercase() == wanted_lower {
            return Some(Character {
                guid,
                name,
                race,
                guild_guid,
            });
        }
        r.skip(tail)?;
    }
    None
}

/// Scala writes `guildGuid.toInt`: the low 32 bits.
fn guild_query(guild_guid: u64) -> Bytes {
    Bytes::copy_from_slice(&guild_guid.to_le_bytes()[..4])
}

fn join_channel_tbc(id: u32, name: &str) -> Bytes {
    let mut b = BytesMut::with_capacity(8 + name.len());
    b.put_u32_le(id);
    b.put_slice(&[0, 1]);
    b.put_slice(name.as_bytes());
    b.put_slice(&[0, 0]);
    b.freeze()
}

/// SMSG_MOTD (TBC and later): a line count, then the lines.
pub(super) fn parse_motd(body: &[u8]) -> Vec<String> {
    let mut r = Reader::new(body);
    let mut lines = Vec::new();
    for _ in 0..r.u32().unwrap_or(0) {
        let Some(text) = r.cstring() else { break };
        lines.push(text);
    }
    lines
}
