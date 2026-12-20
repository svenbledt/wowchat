//! Vanilla 1.12 (GamePacketHandler.scala, the base every other handler extends).

use std::collections::BTreeMap;

use bytes::{BufMut as _, Bytes, BytesMut};

use super::{AuthInput, Character, ParsedChat, Protocol, Roster, auth_result, find_character, guild_query};
use crate::config::Expansion;
use crate::crypto::header::BasicCrypt;
use crate::game::guild::{self, GuildEventKind, GuildSnapshot, WhoEntry};
use crate::game::opcodes::{self, Op};
use crate::game::reader::Reader;
use crate::game::warden::{Warden, WardenHandler};
use crate::game::{GameCodec, auth, chat};

pub struct Vanilla;

/// The server seed is the first four bytes of the challenge.
pub(super) fn server_seed(challenge: &[u8]) -> Option<u32> {
    let seed = challenge.get(..4)?;
    Some(u32::from_be_bytes([seed[0], seed[1], seed[2], seed[3]]))
}

impl Protocol for Vanilla {
    fn auth_session(&self, a: &AuthInput<'_>) -> Option<Bytes> {
        let server_seed = server_seed(a.challenge)?;
        Some(auth::auth_session_base(
            a.account,
            a.build,
            server_seed,
            a.client_seed,
            a.session_key,
            &auth::ADDON_INFO_BASE,
        ))
    }

    fn auth_result(&self, body: &[u8]) -> (Option<u8>, Option<u32>) {
        auth_result(body)
    }

    fn find_character(&self, body: &[u8], wanted_lower: &str) -> Option<Character> {
        find_character(body, wanted_lower, 4 + 1 + 12 + 19 * 5 + 5)
    }

    fn player_login(&self, guid: u64) -> Bytes {
        Bytes::copy_from_slice(&guid.to_le_bytes())
    }

    fn join_channel(&self, _id: u32, name: &str) -> Bytes {
        let mut b = BytesMut::with_capacity(2 + name.len());
        b.put_slice(name.as_bytes());
        b.put_slice(&[0, 0]);
        b.freeze()
    }

    fn parse_chat(
        &self,
        _op: Op,
        body: &[u8],
        self_guid: u64,
        wants: &dyn Fn(u8, Option<&str>) -> bool,
    ) -> Option<ParsedChat> {
        chat::parse_chat_vanilla(body, self_guid, wants).map(ParsedChat::Message)
    }

    fn build_chat(&self, tp: u8, lang: i32, text: &str, target: Option<&str>) -> Option<(u16, Bytes)> {
        let opcode = opcodes::chat_opcode(Expansion::Vanilla, tp)?;
        let wire = opcodes::to_wire(Expansion::Vanilla, tp);
        Some((opcode, chat::build_chat(wire, lang, text, target)))
    }

    fn name_query(&self, guid: u64) -> Bytes {
        Bytes::copy_from_slice(&guid.to_le_bytes())
    }

    fn parse_name(&self, body: &[u8]) -> Option<(u64, String, u8)> {
        chat::parse_name_query_base(body)
    }

    fn parse_invalidate(&self, body: &[u8]) -> Option<u64> {
        Reader::new(body).u64()
    }

    fn who(&self, name: &str) -> Bytes {
        guild::build_who(name)
    }

    fn parse_who(&self, body: &[u8]) -> Option<Vec<WhoEntry>> {
        guild::parse_who(body, false)
    }

    fn guild_query(&self, guild_guid: u64, _self_guid: u64) -> Bytes {
        guild_query(guild_guid)
    }

    fn parse_guild_query(&self, body: &[u8]) -> Option<(String, BTreeMap<u8, String>)> {
        guild::parse_guild_query_wotlk(body)
    }

    fn guild_roster(&self) -> Bytes {
        Bytes::new()
    }

    fn parse_roster(&self, body: &[u8]) -> Option<Roster> {
        guild::parse_roster_vanilla(body)
    }

    fn parse_guild_event(
        &self,
        _op: Op,
        body: &[u8],
        _roster: &GuildSnapshot,
    ) -> Option<(GuildEventKind, Vec<String>)> {
        guild::parse_guild_event(body, false)
    }

    fn parse_motd(&self, _body: &[u8]) -> Vec<String> {
        Vec::new()
    }

    fn parse_notification(&self, body: &[u8]) -> Option<String> {
        Reader::new(body).cstring()
    }

    fn parse_server_message(&self, body: &[u8]) -> Option<String> {
        chat::parse_server_message(body)
    }

    fn keep_alive(&self) -> bool {
        false
    }

    fn time_sync(&self) -> bool {
        false
    }

    fn codec(&self) -> GameCodec {
        GameCodec::new(Box::new(BasicCrypt::default()), false)
    }

    fn warden(&self, session_key: &[u8]) -> Box<dyn WardenHandler> {
        Box::new(Warden::new(session_key))
    }
}
