//! TBC 2.4.3 (GamePacketHandlerTBC.scala): Vanilla wherever Scala does not override it.

use std::collections::BTreeMap;

use bytes::Bytes;

use super::vanilla::{Vanilla, server_seed};
use super::{
    AuthInput, Character, ParsedChat, Protocol, Roster, find_character, join_channel_tbc, parse_motd,
};
use crate::config::Expansion;
use crate::crypto::header::TbcCrypt;
use crate::game::guild::{self, GuildEventKind, GuildSnapshot, WhoEntry};
use crate::game::opcodes::{self, Op};
use crate::game::warden::WardenHandler;
use crate::game::{GameCodec, auth, chat};

pub struct Tbc;

const BASE: Vanilla = Vanilla;

impl Protocol for Tbc {
    fn auth_session(&self, a: &AuthInput<'_>) -> Option<Bytes> {
        Some(auth::auth_session_base(
            a.account,
            a.build,
            server_seed(a.challenge)?,
            a.client_seed,
            a.session_key,
            &auth::ADDON_INFO_TBC,
        ))
    }

    fn auth_result(&self, body: &[u8]) -> (Option<u8>, Option<u32>) {
        BASE.auth_result(body)
    }

    fn find_character(&self, body: &[u8], wanted_lower: &str) -> Option<Character> {
        find_character(body, wanted_lower, 4 + 1 + 12 + 19 * 9 + 9)
    }

    fn player_login(&self, guid: u64) -> Bytes {
        BASE.player_login(guid)
    }

    fn join_channel(&self, id: u32, name: &str) -> Bytes {
        join_channel_tbc(id, name)
    }

    fn parse_chat(
        &self,
        _op: Op,
        body: &[u8],
        self_guid: u64,
        wants: &dyn Fn(u8, Option<&str>) -> bool,
    ) -> Option<ParsedChat> {
        chat::parse_chat_tbc(body, false, self_guid, wants).map(ParsedChat::Message)
    }

    fn build_chat(&self, tp: u8, lang: i32, text: &str, target: Option<&str>) -> Option<(u16, Bytes)> {
        let opcode = opcodes::chat_opcode(Expansion::Tbc, tp)?;
        Some((opcode, chat::build_chat(tp, lang, text, target)))
    }

    fn name_query(&self, guid: u64) -> Bytes {
        BASE.name_query(guid)
    }

    fn parse_name(&self, body: &[u8]) -> Option<(u64, String, u8)> {
        BASE.parse_name(body)
    }

    fn parse_invalidate(&self, body: &[u8]) -> Option<u64> {
        BASE.parse_invalidate(body)
    }

    fn who(&self, name: &str) -> Bytes {
        BASE.who(name)
    }

    fn parse_who(&self, body: &[u8]) -> Option<Vec<WhoEntry>> {
        guild::parse_who(body, true)
    }

    fn guild_query(&self, guild_guid: u64, self_guid: u64) -> Bytes {
        BASE.guild_query(guild_guid, self_guid)
    }

    fn parse_guild_query(&self, body: &[u8]) -> Option<(String, BTreeMap<u8, String>)> {
        BASE.parse_guild_query(body)
    }

    fn guild_roster(&self) -> Bytes {
        BASE.guild_roster()
    }

    fn parse_roster(&self, body: &[u8]) -> Option<Roster> {
        guild::parse_roster_tbc(body)
    }

    fn parse_guild_event(
        &self,
        op: Op,
        body: &[u8],
        roster: &GuildSnapshot,
    ) -> Option<(GuildEventKind, Vec<String>)> {
        BASE.parse_guild_event(op, body, roster)
    }

    fn parse_motd(&self, body: &[u8]) -> Vec<String> {
        parse_motd(body)
    }

    fn parse_notification(&self, body: &[u8]) -> Option<String> {
        BASE.parse_notification(body)
    }

    fn parse_server_message(&self, body: &[u8]) -> Option<String> {
        BASE.parse_server_message(body)
    }

    fn keep_alive(&self) -> bool {
        true
    }

    fn time_sync(&self) -> bool {
        true
    }

    fn codec(&self) -> GameCodec {
        GameCodec::new(Box::new(TbcCrypt::default()), false)
    }

    fn warden(&self, session_key: &[u8]) -> Box<dyn WardenHandler> {
        BASE.warden(session_key)
    }
}
