//! WotLK 3.3.5 and CoA (GamePacketHandlerWotLK.scala and what it inherits).

use std::collections::BTreeMap;

use bytes::{BufMut as _, Bytes, BytesMut};

use super::{AuthInput, Character, ParsedChat, Protocol, Roster};
use crate::config::Expansion;
use crate::crypto::header::WotlkCrypt;
use crate::game::guild::{self, GuildEventKind, GuildSnapshot, WhoEntry};
use crate::game::opcodes::{self, Op};
use crate::game::reader::Reader;
use crate::game::warden::{Warden, WardenHandler};
use crate::game::{GameCodec, auth, chat};

pub struct Wotlk;

impl Protocol for Wotlk {
    fn auth_session(&self, a: &AuthInput<'_>) -> Option<Bytes> {
        let seed = a.challenge.get(4..8)?;
        let server_seed = u32::from_be_bytes([seed[0], seed[1], seed[2], seed[3]]);
        Some(auth::auth_session_wotlk(
            a.account,
            a.build,
            a.realm_id,
            server_seed,
            a.client_seed,
            a.session_key,
        ))
    }

    fn auth_result(&self, body: &[u8]) -> (Option<u8>, Option<u32>) {
        let mut r = Reader::new(body);
        let code = r.u8();
        if code != Some(0x1B) {
            return (code, None);
        }
        if r.remaining() >= 13 {
            r.skip(10);
        }
        (code, Some(r.u32().unwrap_or(0)))
    }

    fn find_character(&self, body: &[u8], wanted_lower: &str) -> Option<Character> {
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
            r.skip(4 + 4 + 1 + 12 + 19 * 9 + 4 * 9)?;
        }
        None
    }

    fn player_login(&self, guid: u64) -> Bytes {
        Bytes::copy_from_slice(&guid.to_le_bytes())
    }

    fn join_channel(&self, id: u32, name: &str) -> Bytes {
        let mut b = BytesMut::with_capacity(8 + name.len());
        b.put_u32_le(id);
        b.put_slice(&[0, 1]);
        b.put_slice(name.as_bytes());
        b.put_slice(&[0, 0]);
        b.freeze()
    }

    fn parse_chat(
        &self,
        op: Op,
        body: &[u8],
        self_guid: u64,
        wants: &dyn Fn(u8, Option<&str>) -> bool,
    ) -> Option<ParsedChat> {
        if let Some((guid, id)) = chat::parse_guild_achievement_wotlk(body) {
            return Some(ParsedChat::Achievement { guid, id });
        }
        let id = opcodes::id(Expansion::Wotlk, op)?;
        chat::parse_chat_wotlk(id, body, self_guid, wants).map(ParsedChat::Message)
    }

    fn build_chat(&self, tp: u8, lang: i32, text: &str, target: Option<&str>) -> Option<(u16, Bytes)> {
        let opcode = opcodes::chat_opcode(Expansion::Wotlk, tp)?;
        Some((opcode, chat::build_chat(tp, lang, text, target)))
    }

    fn name_query(&self, guid: u64) -> Bytes {
        Bytes::copy_from_slice(&guid.to_le_bytes())
    }

    fn parse_name(&self, body: &[u8]) -> Option<(u64, String, u8)> {
        chat::parse_name_query_wotlk(body)
    }

    fn parse_invalidate(&self, body: &[u8]) -> Option<u64> {
        Reader::new(body).u64()
    }

    fn who(&self, name: &str) -> Bytes {
        guild::build_who(name)
    }

    fn parse_who(&self, body: &[u8]) -> Option<Vec<WhoEntry>> {
        guild::parse_who_wotlk(body)
    }

    fn guild_query(&self, guild_guid: u64, _self_guid: u64) -> Bytes {
        Bytes::copy_from_slice(&u32::try_from(guild_guid).unwrap_or(0).to_le_bytes())
    }

    fn parse_guild_query(&self, body: &[u8]) -> Option<(String, BTreeMap<u8, String>)> {
        guild::parse_guild_query_wotlk(body)
    }

    fn guild_roster(&self) -> Bytes {
        Bytes::new()
    }

    fn parse_roster(&self, body: &[u8]) -> Option<Roster> {
        guild::parse_roster_tbc(body)
    }

    fn parse_guild_event(
        &self,
        _op: Op,
        body: &[u8],
        _roster: &GuildSnapshot,
    ) -> Option<(GuildEventKind, Vec<String>)> {
        guild::parse_guild_event(body, false)
    }

    fn parse_motd(&self, body: &[u8]) -> Vec<String> {
        let mut r = Reader::new(body);
        let mut lines = Vec::new();
        for _ in 0..r.u32().unwrap_or(0) {
            let Some(text) = r.cstring() else { break };
            lines.push(text);
        }
        lines
    }

    fn parse_notification(&self, body: &[u8]) -> Option<String> {
        Reader::new(body).cstring()
    }

    fn parse_server_message(&self, body: &[u8]) -> Option<String> {
        chat::parse_server_message(body)
    }

    fn time_sync(&self) -> bool {
        true
    }

    fn codec(&self) -> GameCodec {
        GameCodec::new(Box::new(WotlkCrypt::default()), true)
    }

    fn warden(&self, session_key: &[u8]) -> Box<dyn WardenHandler> {
        Box::new(Warden::new(session_key))
    }
}
