//! What differs between expansions, behind one trait (one GamePacketHandler*.scala each).

use std::collections::BTreeMap;

use bytes::Bytes;

use super::GameCodec;
use super::events::ChatMessage;
use super::guild::{GuildEventKind, GuildMember, GuildSnapshot, WhoEntry};
use super::opcodes::Op;
use super::warden::WardenHandler;
use crate::config::Expansion;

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
    fn time_sync(&self) -> bool;
    fn codec(&self) -> GameCodec;
    fn warden(&self, session_key: &[u8]) -> Box<dyn WardenHandler>;
}

#[must_use]
pub fn for_expansion(e: Expansion) -> Box<dyn Protocol> {
    match e {
        Expansion::Wotlk | Expansion::Vanilla | Expansion::Tbc | Expansion::Cataclysm | Expansion::Mop => {
            Box::new(wotlk::Wotlk)
        }
    }
}
