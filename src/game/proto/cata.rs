//! Cataclysm 4.3.4 (GamePacketHandlerCataclysm15595.scala): WotLK wherever Scala does not override it.

use std::collections::BTreeMap;

use bytes::Bytes;

use super::wotlk::Wotlk;
use super::{AuthInput, Character, ParsedChat, Protocol, Roster, auth_result};
use crate::config::Expansion;
use crate::crypto::header::WotlkCrypt;
use crate::game::bits::{BitReader, BitWriter};
use crate::game::chat::tp;
use crate::game::guild::{self, GuildEventKind, GuildMember, GuildSnapshot, WhoEntry};
use crate::game::opcodes::{self, Op};
use crate::game::warden::WardenHandler;
use crate::game::{GameCodec, auth};

pub struct Cata;

const BASE: Wotlk = Wotlk;
const AUTH_FAILED: u8 = 0x0D;

impl Protocol for Cata {
    fn auth_session(&self, a: &AuthInput<'_>) -> Option<Bytes> {
        let seed = a.challenge.get(32..36)?;
        let server_seed = u32::from_be_bytes([seed[0], seed[1], seed[2], seed[3]]);
        Some(auth::auth_session_cata(
            a.account,
            a.build,
            a.realm_id,
            server_seed,
            a.client_seed,
            a.session_key,
        ))
    }

    fn auth_result(&self, body: &[u8]) -> (Option<u8>, Option<u32>) {
        let skip = match body.len() {
            17.. => 16,
            2.. => 1,
            _ => return (Some(AUTH_FAILED), None),
        };
        auth_result(&body[skip..])
    }

    fn find_character(&self, body: &[u8], wanted_lower: &str) -> Option<Character> {
        find_character(body, wanted_lower)
    }

    fn player_login(&self, guid: u64) -> Bytes {
        let g = guid.to_le_bytes();
        let mut w = BitWriter::default();
        w.bit_seq(&g, &[2, 3, 0, 6, 4, 5, 1, 7]);
        w.xor_byte_seq(&g, &[2, 7, 0, 3, 5, 6, 1, 4]);
        w.finish()
    }

    fn join_channel(&self, id: u32, name: &str) -> Bytes {
        let mut w = BitWriter::default();
        w.u32_le(id);
        w.bit(false);
        w.bit(false);
        w.bits(len_u32(name), 8);
        w.bits(0, 8);
        w.flush();
        w.bytes(name.as_bytes());
        w.finish()
    }

    fn parse_chat(
        &self,
        op: Op,
        body: &[u8],
        self_guid: u64,
        wants: &dyn Fn(u8, Option<&str>) -> bool,
    ) -> Option<ParsedChat> {
        BASE.parse_chat(op, body, self_guid, wants)
    }

    fn build_chat(&self, tp: u8, lang: i32, text: &str, target: Option<&str>) -> Option<(u16, Bytes)> {
        let opcode = opcodes::chat_opcode(Expansion::Cataclysm, tp)?;
        let mut w = BitWriter::default();
        w.bytes(&lang.to_le_bytes());
        if let Some(t) = target {
            w.bits(len_u32(t), 10);
        }
        w.bits(len_u32(text), 9);
        w.flush();
        match target {
            Some(t) if tp == tp::WHISPER => {
                w.bytes(t.as_bytes());
                w.bytes(text.as_bytes());
            }
            _ => {
                w.bytes(text.as_bytes());
                w.bytes(target.unwrap_or_default().as_bytes());
            }
        }
        Some((opcode, w.finish()))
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
        BASE.parse_who(body)
    }

    fn guild_query(&self, guild_guid: u64, self_guid: u64) -> Bytes {
        let mut b = Vec::with_capacity(16);
        b.extend_from_slice(&guild_guid.to_le_bytes());
        b.extend_from_slice(&self_guid.to_le_bytes());
        Bytes::from(b)
    }

    fn parse_guild_query(&self, body: &[u8]) -> Option<(String, BTreeMap<u8, String>)> {
        BASE.parse_guild_query(body.get(4..)?)
    }

    fn guild_roster(&self) -> Bytes {
        Bytes::from_static(&[0; 18])
    }

    fn parse_roster(&self, body: &[u8]) -> Option<Roster> {
        parse_roster(body)
    }

    fn parse_guild_event(
        &self,
        _op: Op,
        body: &[u8],
        _roster: &GuildSnapshot,
    ) -> Option<(GuildEventKind, Vec<String>)> {
        guild::parse_guild_event(body, true)
    }

    fn parse_motd(&self, body: &[u8]) -> Vec<String> {
        BASE.parse_motd(body)
    }

    fn parse_notification(&self, body: &[u8]) -> Option<String> {
        let mut r = BitReader::new(body);
        let len = r.bits(13)?;
        r.string(usize::try_from(len).ok()?)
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
        GameCodec::new(Box::new(WotlkCrypt::default()), true).with_expansion(Expansion::Cataclysm)
    }

    fn warden(&self, session_key: &[u8]) -> Box<dyn WardenHandler> {
        BASE.warden(session_key)
    }

    fn wow_connection(&self) -> Option<Bytes> {
        Some(Bytes::from_static(
            b"RLD OF WARCRAFT CONNECTION - CLIENT TO SERVER\0",
        ))
    }
}

/// Scala writes the length's low bits only, so an overlong name is cut the same way.
fn len_u32(s: &str) -> u32 {
    u32::try_from(s.len()).unwrap_or(u32::MAX)
}

fn usize_of(v: u32) -> Option<usize> {
    usize::try_from(v).ok()
}

/// The bit masks of one character, read before any character's bytes.
struct CharBits {
    guid: [u8; 8],
    guild: [u8; 8],
    name_len: usize,
}

fn find_character(body: &[u8], wanted_lower: &str) -> Option<Character> {
    let mut r = BitReader::new(body);
    r.bits(24)?;
    let count = usize_of(r.bits(17)?)?;
    let mut chars = Vec::with_capacity(count.min(64));
    for _ in 0..count {
        let (mut guid, mut guild_guid) = ([0u8; 8], [0u8; 8]);
        r.bit_seq(&mut guid, &[3])?;
        r.bit_seq(&mut guild_guid, &[1, 7, 2])?;
        let name_len = usize_of(r.bits(7)?)?;
        r.bit_seq(&mut guid, &[4, 7])?;
        r.bit_seq(&mut guild_guid, &[3])?;
        r.bit_seq(&mut guid, &[5])?;
        r.bit_seq(&mut guild_guid, &[6])?;
        r.bit_seq(&mut guid, &[1])?;
        r.bit_seq(&mut guild_guid, &[5, 4])?;
        r.bit()?;
        r.bit_seq(&mut guid, &[0, 2, 6])?;
        r.bit_seq(&mut guild_guid, &[0])?;
        chars.push(CharBits {
            guid,
            guild: guild_guid,
            name_len,
        });
    }
    for mut c in chars {
        r.skip(1 + 207 + 4)?;
        r.xor_byte_seq(&mut c.guild, &[2])?;
        r.skip(2)?;
        r.xor_byte_seq(&mut c.guild, &[3])?;
        r.skip(9)?;
        r.xor_byte_seq(&mut c.guid, &[4])?;
        r.skip(4)?;
        r.xor_byte_seq(&mut c.guild, &[5])?;
        r.skip(4)?;
        r.xor_byte_seq(&mut c.guild, &[6])?;
        r.skip(4)?;
        r.xor_byte_seq(&mut c.guid, &[3])?;
        r.skip(9)?;
        r.xor_byte_seq(&mut c.guid, &[7])?;
        r.skip(1)?;
        let name = r.string(c.name_len)?;
        r.skip(1)?;
        r.xor_byte_seq(&mut c.guid, &[0, 2])?;
        r.xor_byte_seq(&mut c.guild, &[1, 7])?;
        r.skip(5)?;
        let race = r.u8()?;
        r.skip(1)?;
        r.xor_byte_seq(&mut c.guid, &[6])?;
        r.xor_byte_seq(&mut c.guild, &[4, 0])?;
        r.xor_byte_seq(&mut c.guid, &[5, 1])?;
        if name.to_lowercase() == wanted_lower {
            return Some(Character {
                guid: u64::from_le_bytes(c.guid),
                name,
                race,
                guild_guid: u64::from_le_bytes(c.guild),
            });
        }
        r.skip(4)?;
    }
    None
}

struct MemberBits {
    guid: [u8; 8],
    public_len: usize,
    officer_len: usize,
    name_len: usize,
}

fn parse_roster(body: &[u8]) -> Option<Roster> {
    let mut r = BitReader::new(body);
    let motd_len = usize_of(r.bits(11)?)?;
    let count = usize_of(r.bits(18)?)?;
    let mut bits = Vec::with_capacity(count.min(1024));
    for _ in 0..count {
        let mut guid = [0u8; 8];
        r.bit_seq(&mut guid, &[3, 4])?;
        r.bits(2)?;
        let public_len = usize_of(r.bits(8)?)?;
        let officer_len = usize_of(r.bits(8)?)?;
        r.bit_seq(&mut guid, &[0])?;
        let name_len = usize_of(r.bits(7)?)?;
        r.bit_seq(&mut guid, &[1, 2, 6, 5, 7])?;
        bits.push(MemberBits {
            guid,
            public_len,
            officer_len,
            name_len,
        });
    }
    let info_len = usize_of(r.bits(12)?)?;
    let mut members = BTreeMap::new();
    for mut m in bits {
        let class = r.u8()?;
        r.skip(4)?;
        r.xor_byte_seq(&mut m.guid, &[0])?;
        r.skip(40)?;
        r.xor_byte_seq(&mut m.guid, &[2])?;
        let flags = r.u8()?;
        let zone = r.u32_le()?;
        r.skip(8)?;
        r.xor_byte_seq(&mut m.guid, &[7])?;
        r.skip(4)?;
        let public_note = r.string(m.public_len)?;
        r.xor_byte_seq(&mut m.guid, &[3])?;
        let level = r.u8()?;
        r.skip(4)?;
        r.xor_byte_seq(&mut m.guid, &[5, 4])?;
        r.skip(1)?;
        r.xor_byte_seq(&mut m.guid, &[1])?;
        let last_logoff_days = f32::from_bits(r.u32_le()?);
        let officer_note = r.string(m.officer_len)?;
        r.xor_byte_seq(&mut m.guid, &[6])?;
        let name = r.string(m.name_len)?;
        members.insert(
            u64::from_le_bytes(m.guid),
            GuildMember {
                name,
                online: flags & 0x01 != 0,
                class,
                level,
                zone,
                last_logoff_days,
                public_note,
                officer_note,
            },
        );
    }
    r.skip(info_len)?;
    Some((r.string(motd_len)?, members))
}
