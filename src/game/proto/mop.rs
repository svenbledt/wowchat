//! MoP 5.4.8 (GamePacketHandlerMoP18414.scala): Cataclysm wherever Scala does not override it.

use std::collections::BTreeMap;

use bytes::Bytes;
use tracing::error;

use super::cata::Cata;
use super::{AuthInput, Character, ParsedChat, Protocol, Roster};
use crate::config::Expansion;
use crate::crypto::header::MopCrypt;
use crate::game::bits::{BitReader, BitWriter};
use crate::game::chat::tp;
use crate::game::events::ChatMessage;
use crate::game::guild::{self, GuildEventKind, GuildMember, GuildSnapshot, WhoEntry};
use crate::game::opcodes::{self, Op};
use crate::game::warden::{MopWarden, WardenHandler};
use crate::game::{GameCodec, auth};

pub struct Mop;

const BASE: Cata = Cata;
const AUTH_OK: u8 = 0x0C;
const AUTH_FAILED: u8 = 0x0D;

fn n(v: u32) -> Option<usize> {
    usize::try_from(v).ok()
}

fn bits_len(s: &[u8]) -> u32 {
    u32::try_from(s.len()).unwrap_or(u32::MAX)
}

impl Protocol for Mop {
    fn auth_session(&self, a: &AuthInput<'_>) -> Option<Bytes> {
        let seed = a.challenge.get(35..39)?;
        let server_seed = u32::from_be_bytes([seed[0], seed[1], seed[2], seed[3]]);
        Some(auth::auth_session_mop(
            a.account,
            a.build,
            a.realm_id,
            server_seed,
            a.client_seed,
            a.session_key,
        ))
    }

    fn auth_result(&self, body: &[u8]) -> (Option<u8>, Option<u32>) {
        let code = BitReader::new(body)
            .bit()
            .map(|ok| if ok { AUTH_OK } else { AUTH_FAILED });
        (code, None)
    }

    fn find_character(&self, body: &[u8], wanted_lower: &str) -> Option<Character> {
        find_character(body, wanted_lower)
    }

    fn player_login(&self, guid: u64) -> Bytes {
        let g = guid.to_le_bytes();
        let mut w = BitWriter::default();
        w.u32_le(0x4348_0000);
        w.bit_seq(&g, &[1, 4, 7, 3, 2, 6, 5, 0]);
        w.xor_byte_seq(&g, &[5, 1, 0, 6, 2, 4, 7, 3]);
        w.finish()
    }

    fn join_channel(&self, id: u32, name: &str) -> Bytes {
        let mut w = BitWriter::default();
        w.u32_le(id);
        w.bit(false);
        w.bits(bits_len(name.as_bytes()), 7);
        w.bits(0, 7);
        w.bit(false);
        w.flush();
        w.bytes(name.as_bytes());
        w.finish()
    }

    fn parse_chat(
        &self,
        _op: Op,
        body: &[u8],
        self_guid: u64,
        wants: &dyn Fn(u8, Option<&str>) -> bool,
    ) -> Option<ParsedChat> {
        parse_chat(body, self_guid, wants)
    }

    fn build_chat(&self, tp: u8, lang: i32, text: &str, target: Option<&str>) -> Option<(u16, Bytes)> {
        let opcode = opcodes::chat_opcode(Expansion::Mop, tp)?;
        let target = target.map(str::as_bytes);
        let mut w = BitWriter::default();
        w.bytes(&lang.to_le_bytes());
        if let Some(t) = target.filter(|_| tp == tp::CHANNEL) {
            w.bits(bits_len(t), 9);
        }
        w.bits(bits_len(text.as_bytes()), 8);
        if tp == tp::WHISPER {
            w.bits(bits_len(target.unwrap_or_default()), 9);
        }
        w.flush();
        match target {
            Some(t) if tp == tp::WHISPER => {
                w.bytes(t);
                w.bytes(text.as_bytes());
            }
            _ => {
                w.bytes(text.as_bytes());
                w.bytes(target.unwrap_or_default());
            }
        }
        Some((opcode, w.finish()))
    }

    fn name_query(&self, guid: u64) -> Bytes {
        let g = guid.to_le_bytes();
        let mut w = BitWriter::default();
        w.bit_seq(&g, &[4]);
        w.bit(false);
        w.bit_seq(&g, &[6, 0, 7, 1]);
        w.bit(false);
        w.bit_seq(&g, &[5, 2, 3]);
        w.flush();
        w.xor_byte_seq(&g, &[7, 5, 1, 2, 6, 3, 0, 4]);
        w.finish()
    }

    fn parse_name(&self, body: &[u8]) -> Option<(u64, String, u8)> {
        parse_name(body)
    }

    fn parse_invalidate(&self, body: &[u8]) -> Option<u64> {
        let mut r = BitReader::new(body);
        let mut g = [0u8; 8];
        r.bit_seq(&mut g, &[6, 3, 1, 2, 7, 5, 0, 4])?;
        r.xor_byte_seq(&mut g, &[7, 1, 2, 3, 6, 0, 4, 5])?;
        Some(u64::from_le_bytes(g))
    }

    /// Scala writes `name.length`, the UTF-16 length, as the name's 6-bit size.
    fn who(&self, name: &str) -> Bytes {
        let mut w = BitWriter::default();
        w.u32_le(u32::MAX);
        w.u32_le(u32::MAX);
        w.u32_le(100);
        w.u32_le(0);
        w.bit(true);
        w.bit(true);
        w.bit(false);
        w.bits(0, 9);
        w.bit(true);
        w.bits(u32::try_from(name.encode_utf16().count()).unwrap_or(0), 6);
        w.bits(0, 4);
        w.bits(0, 9);
        w.bits(0, 7);
        w.bits(0, 3);
        w.flush();
        w.bytes(name.as_bytes());
        w.finish()
    }

    fn parse_who(&self, body: &[u8]) -> Option<Vec<WhoEntry>> {
        parse_who(body)
    }

    fn guild_query(&self, guild_guid: u64, self_guid: u64) -> Bytes {
        let (p, g) = (self_guid.to_le_bytes(), guild_guid.to_le_bytes());
        let mut w = BitWriter::default();
        w.bit_seq(&p, &[7, 3, 4]);
        w.bit_seq(&g, &[3, 4]);
        w.bit_seq(&p, &[2, 6]);
        w.bit_seq(&g, &[2, 5]);
        w.bit_seq(&p, &[1, 5]);
        w.bit_seq(&g, &[7]);
        w.bit_seq(&p, &[0]);
        w.bit_seq(&g, &[1, 6, 0]);
        w.xor_byte_seq(&p, &[7]);
        w.xor_byte_seq(&g, &[2, 4, 7]);
        w.xor_byte_seq(&p, &[6, 0]);
        w.xor_byte_seq(&g, &[6, 0, 3]);
        w.xor_byte_seq(&p, &[2]);
        w.xor_byte_seq(&g, &[5]);
        w.xor_byte_seq(&p, &[3]);
        w.xor_byte_seq(&g, &[1]);
        w.xor_byte_seq(&p, &[4, 1, 5]);
        w.finish()
    }

    fn parse_guild_query(&self, body: &[u8]) -> Option<(String, BTreeMap<u8, String>)> {
        parse_guild_query(body)
    }

    fn guild_roster(&self) -> Bytes {
        BASE.guild_roster()
    }

    fn parse_roster(&self, body: &[u8]) -> Option<Roster> {
        parse_roster(body)
    }

    fn parse_guild_event(
        &self,
        op: Op,
        body: &[u8],
        roster: &GuildSnapshot,
    ) -> Option<(GuildEventKind, Vec<String>)> {
        match op {
            Op::SmsgGuildMotd => {
                let mut r = BitReader::new(body);
                let len = n(r.bits(10)?)?;
                Some((GuildEventKind::Motd, vec![r.string(len)?]))
            }
            Op::SmsgGuildRanksUpdate => match rank_change(body, roster)? {
                Ok(event) => Some(event),
                Err(line) => {
                    error!("{line}");
                    None
                }
            },
            Op::SmsgGuildInviteAccept => invite_accept(body),
            Op::SmsgGuildMemberLogged => member_logged(body),
            Op::SmsgGuildLeave => leave(body),
            _ => guild::parse_guild_event(body, false),
        }
    }

    fn parse_motd(&self, body: &[u8]) -> Vec<String> {
        parse_motd(body).unwrap_or_default()
    }

    fn parse_notification(&self, body: &[u8]) -> Option<String> {
        let mut r = BitReader::new(body);
        let len = n(r.bits(12)?)?;
        r.string(len)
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
        GameCodec::new(Box::new(MopCrypt::default()), false).with_expansion(Expansion::Mop)
    }

    fn warden(&self, session_key: &[u8]) -> Box<dyn WardenHandler> {
        Box::new(MopWarden::new(session_key))
    }

    fn wow_connection(&self) -> Option<Bytes> {
        BASE.wow_connection()
    }
}

struct CharBits {
    guid: [u8; 8],
    guild: [u8; 8],
    name_len: usize,
}

fn find_character(body: &[u8], wanted_lower: &str) -> Option<Character> {
    let mut r = BitReader::new(body);
    r.bits(21)?;
    let count = n(r.bits(16)?)?;
    let mut chars = Vec::with_capacity(count.min(64));
    for _ in 0..count {
        let (mut guid, mut guild_guid) = ([0u8; 8], [0u8; 8]);
        r.bit_seq(&mut guild_guid, &[4])?;
        r.bit_seq(&mut guid, &[0])?;
        r.bit_seq(&mut guild_guid, &[3])?;
        r.bit_seq(&mut guid, &[3, 7])?;
        r.bits(2)?;
        r.bit_seq(&mut guid, &[6])?;
        r.bit_seq(&mut guild_guid, &[6])?;
        let name_len = n(r.bits(6)?)?;
        r.bit_seq(&mut guid, &[1])?;
        r.bit_seq(&mut guild_guid, &[1, 0])?;
        r.bit_seq(&mut guid, &[4])?;
        r.bit_seq(&mut guild_guid, &[7])?;
        r.bit_seq(&mut guid, &[2, 5])?;
        r.bit_seq(&mut guild_guid, &[2, 5])?;
        chars.push(CharBits {
            guid,
            guild: guild_guid,
            name_len,
        });
    }
    r.bit()?;
    for mut c in chars {
        r.skip(4)?;
        r.xor_byte_seq(&mut c.guid, &[1])?;
        r.skip(2)?;
        r.xor_byte_seq(&mut c.guild, &[2, 0, 6])?;
        let name = r.string(c.name_len)?;
        r.xor_byte_seq(&mut c.guild, &[3])?;
        r.skip(10)?;
        r.xor_byte_seq(&mut c.guild, &[5])?;
        r.skip(207 + 4)?;
        r.xor_byte_seq(&mut c.guid, &[3, 5])?;
        r.skip(4)?;
        r.xor_byte_seq(&mut c.guild, &[4])?;
        r.skip(4)?;
        let race = r.u8()?;
        r.skip(1)?;
        r.xor_byte_seq(&mut c.guild, &[1])?;
        r.skip(1)?;
        r.xor_byte_seq(&mut c.guid, &[0, 2])?;
        r.skip(3 + 4)?;
        r.xor_byte_seq(&mut c.guid, &[4, 7])?;
        r.skip(12)?;
        r.xor_byte_seq(&mut c.guid, &[6])?;
        r.skip(8)?;
        r.xor_byte_seq(&mut c.guild, &[7])?;
        r.skip(4)?;
        if name.to_lowercase() == wanted_lower {
            return Some(Character {
                guid: u64::from_le_bytes(c.guid),
                name,
                race,
                guild_guid: u64::from_le_bytes(c.guild),
            });
        }
    }
    None
}

fn parse_name(body: &[u8]) -> Option<(u64, String, u8)> {
    let mut r = BitReader::new(body);
    let mut guid = [0u8; 8];
    r.bit_seq(&mut guid, &[3, 6, 7, 2, 5, 4, 0, 1])?;
    r.xor_byte_seq(&mut guid, &[5, 4, 7, 6, 1, 2])?;
    let has_name = !r.bit()?;
    let class = if has_name {
        r.skip(8)?;
        let class = r.u8()?;
        r.skip(3)?;
        class
    } else {
        0xFF
    };
    r.xor_byte_seq(&mut guid, &[0, 3])?;
    let guid_value = u64::from_le_bytes(guid);
    if !has_name {
        error!("RECV SMSG_NAME_QUERY - Name not known for guid {guid_value}");
        return Some((guid_value, "UNKNOWN".to_owned(), class));
    }
    let (mut g2, mut g3) = ([0u8; 8], [0u8; 8]);
    r.reset();
    r.bit_seq(&mut g2, &[2, 7])?;
    r.bit_seq(&mut g3, &[7, 2, 0])?;
    r.bit()?;
    r.bit_seq(&mut g2, &[4])?;
    r.bit_seq(&mut g3, &[5])?;
    r.bit_seq(&mut g2, &[1, 3, 0])?;
    for _ in 0..5 {
        r.bits(7)?;
    }
    r.bit_seq(&mut g3, &[6, 3])?;
    r.bit_seq(&mut g2, &[5])?;
    r.bit_seq(&mut g3, &[1, 4])?;
    let name_len = n(r.bits(6)?)?;
    r.bit_seq(&mut g2, &[6])?;
    r.reset();
    r.xor_byte_seq(&mut g3, &[6, 0])?;
    Some((guid_value, r.string(name_len)?, class))
}

struct WhoBits {
    account: [u8; 8],
    player: [u8; 8],
    guild: [u8; 8],
    guild_len: usize,
    name_len: usize,
}

fn parse_who(body: &[u8]) -> Option<Vec<WhoEntry>> {
    let mut r = BitReader::new(body);
    let count = n(r.bits(6)?)?;
    let mut bits = Vec::with_capacity(count);
    for _ in 0..count {
        let (mut a, mut p, mut g) = ([0u8; 8], [0u8; 8], [0u8; 8]);
        r.bit_seq(&mut a, &[2])?;
        r.bit_seq(&mut p, &[2])?;
        r.bit_seq(&mut a, &[7])?;
        r.bit_seq(&mut g, &[5])?;
        let guild_len = n(r.bits(7)?)?;
        r.bit_seq(&mut a, &[1, 5])?;
        r.bit_seq(&mut g, &[7])?;
        r.bit_seq(&mut p, &[5])?;
        r.bit()?;
        r.bit_seq(&mut g, &[1])?;
        r.bit_seq(&mut p, &[6])?;
        r.bit_seq(&mut g, &[2])?;
        r.bit_seq(&mut p, &[4])?;
        r.bit_seq(&mut g, &[0, 3])?;
        r.bit_seq(&mut a, &[6])?;
        r.bit()?;
        r.bit_seq(&mut p, &[1])?;
        r.bit_seq(&mut g, &[4])?;
        r.bit_seq(&mut a, &[0])?;
        for _ in 0..5 {
            r.bits(7)?;
        }
        r.bit_seq(&mut p, &[3])?;
        r.bit_seq(&mut g, &[6])?;
        r.bit_seq(&mut p, &[0])?;
        r.bit_seq(&mut a, &[4, 3])?;
        r.bit_seq(&mut p, &[7])?;
        let name_len = n(r.bits(6)?)?;
        bits.push(WhoBits {
            account: a,
            player: p,
            guild: g,
            guild_len,
            name_len,
        });
    }
    let mut out = Vec::with_capacity(count);
    for mut b in bits {
        r.xor_byte_seq(&mut b.player, &[1])?;
        r.skip(4)?;
        r.xor_byte_seq(&mut b.player, &[7])?;
        r.skip(4)?;
        r.xor_byte_seq(&mut b.player, &[4])?;
        let name = r.string(b.name_len)?;
        r.xor_byte_seq(&mut b.guild, &[1])?;
        r.xor_byte_seq(&mut b.player, &[0])?;
        r.xor_byte_seq(&mut b.guild, &[2, 0, 4])?;
        r.xor_byte_seq(&mut b.player, &[3])?;
        r.xor_byte_seq(&mut b.guild, &[6])?;
        r.skip(4)?;
        let guild = r.string(b.guild_len)?;
        r.xor_byte_seq(&mut b.guild, &[3])?;
        r.xor_byte_seq(&mut b.account, &[4])?;
        let class = r.u8()?;
        r.xor_byte_seq(&mut b.account, &[7])?;
        r.xor_byte_seq(&mut b.player, &[6, 2])?;
        r.xor_byte_seq(&mut b.account, &[2, 3])?;
        let race = r.u8()?;
        r.xor_byte_seq(&mut b.guild, &[7])?;
        r.xor_byte_seq(&mut b.account, &[1, 5, 6])?;
        r.xor_byte_seq(&mut b.player, &[5])?;
        r.xor_byte_seq(&mut b.account, &[0])?;
        r.skip(1)?;
        r.xor_byte_seq(&mut b.guild, &[5])?;
        let level = r.u8()?;
        let zone = r.u32_le()?;
        out.push(WhoEntry {
            name,
            guild,
            level: u32::from(level),
            class,
            race: u32::from(race),
            zone,
        });
    }
    Some(out)
}

/// Rank ids above 255 do not fit the roster's rank map and are left out.
fn parse_guild_query(body: &[u8]) -> Option<(String, BTreeMap<u8, String>)> {
    let mut r = BitReader::new(body);
    let mut g = [0u8; 8];
    r.bit_seq(&mut g, &[5])?;
    r.bit()?;
    let count = n(r.bits(21)?)?;
    r.bits(4)?;
    let lengths = (0..count)
        .map(|_| r.bits(7).and_then(n))
        .collect::<Option<Vec<_>>>()?;
    r.bits(4)?;
    let name_len = n(r.bits(7)?)?;
    r.bit_seq(&mut g, &[3, 7, 2, 1, 0, 4, 6])?;
    r.skip(8)?;
    r.xor_byte_seq(&mut g, &[2, 7])?;
    r.skip(8)?;
    let mut ranks = BTreeMap::new();
    for len in lengths {
        r.skip(4)?;
        let id = r.u32_le()?;
        let name = r.string(len)?;
        if let Ok(id) = u8::try_from(id) {
            ranks.insert(id, name);
        }
    }
    Some((r.string(name_len)?, ranks))
}

fn parse_chat(body: &[u8], self_guid: u64, wants: &dyn Fn(u8, Option<&str>) -> bool) -> Option<ParsedChat> {
    let mut r = BitReader::new(body);
    let has_sender = !r.bit()?;
    r.bit()?;
    if has_sender {
        r.bits(11)?;
    }
    r.bit()?;
    let has_channel = !r.bit()?;
    r.bit()?;
    r.bit()?;
    let has_tag = !r.bit()?;
    let has_realm = !r.bit()?;
    let mut group = [0u8; 8];
    r.bit_seq(&mut group, &[0, 1, 5, 4, 3, 2, 6, 7])?;
    if has_tag {
        r.bits(9)?;
    }
    r.bit()?;
    let mut receiver = [0u8; 8];
    r.bit_seq(&mut receiver, &[7, 6, 1, 4, 0, 2, 3, 5])?;
    r.bit()?;
    let has_language = !r.bit()?;
    let has_prefix = !r.bit()?;
    let mut sender = [0u8; 8];
    r.bit_seq(&mut sender, &[0, 3, 7, 2, 1, 5, 4, 6])?;
    let has_achievement = !r.bit()?;
    let has_message = !r.bit()?;
    let channel_len = if has_channel { n(r.bits(7)?)? } else { 0 };
    let message_len = if has_message { n(r.bits(12)?)? } else { 0 };
    if message_len == 0 {
        return None;
    }
    let has_receiver = !r.bit()?;
    let prefix_len = if has_prefix { n(r.bits(5)?)? } else { 0 };
    r.bit()?;
    if has_receiver {
        r.bits(11)?;
    }
    r.bit()?;
    let mut guild = [0u8; 8];
    r.bit_seq(&mut guild, &[2, 5, 7, 4, 0, 1, 3, 6])?;
    r.xor_byte_seq(&mut guild, &[4, 5, 7, 3, 2, 6, 0, 1])?;
    let channel = if has_channel {
        Some(r.string(channel_len)?)
    } else {
        None
    };
    r.skip(prefix_len)?;
    r.xor_byte_seq(&mut sender, &[4, 7, 1, 5, 0, 6, 2, 3])?;
    let tp = opcodes::from_wire(Expansion::Mop, r.u8()?)?;
    let sender_guid = u64::from_le_bytes(sender);
    if tp != tp::SYSTEM && sender_guid == self_guid {
        return None;
    }
    let lower = channel.as_ref().map(|c| c.to_lowercase());
    if tp != tp::GUILD_ACHIEVEMENT && !wants(tp, lower.as_deref()) {
        return None;
    }
    let achievement = if has_achievement { Some(r.u32_le()?) } else { None };
    r.xor_byte_seq(&mut group, &[1, 3, 4, 6, 0, 2, 5, 7])?;
    r.xor_byte_seq(&mut receiver, &[4, 7, 1, 5, 0, 6, 2, 3])?;
    let lang = if has_language {
        i32::from(i8::from_le_bytes([r.u8()?]))
    } else {
        0
    };
    if lang == -1 {
        return None;
    }
    if has_realm {
        r.skip(4)?;
    }
    let text = r.string(message_len)?;
    if let Some(id) = achievement {
        return Some(ParsedChat::Achievement {
            guid: sender_guid,
            id,
        });
    }
    Some(ParsedChat::Message(ChatMessage {
        tp,
        lang,
        sender_guid,
        sender: None,
        sender_class: None,
        channel,
        text,
    }))
}

fn parse_motd(body: &[u8]) -> Option<Vec<String>> {
    let mut r = BitReader::new(body);
    let count = n(r.bits(4)?)?;
    let lengths = (0..count)
        .map(|_| r.bits(7).and_then(n))
        .collect::<Option<Vec<_>>>()?;
    lengths.into_iter().map(|len| r.string(len)).collect()
}

struct MemberBits {
    guid: [u8; 8],
    public_len: usize,
    officer_len: usize,
    name_len: usize,
}

fn parse_roster(body: &[u8]) -> Option<Roster> {
    let mut r = BitReader::new(body);
    let count = n(r.bits(17)?)?;
    let motd_len = n(r.bits(10)?)?;
    let mut bits = Vec::with_capacity(count.min(1024));
    for _ in 0..count {
        let mut guid = [0u8; 8];
        let officer_len = n(r.bits(8)?)?;
        r.bit_seq(&mut guid, &[5])?;
        r.bit()?;
        let public_len = n(r.bits(8)?)?;
        r.bit_seq(&mut guid, &[7, 0, 6])?;
        let name_len = n(r.bits(6)?)?;
        r.bit()?;
        r.bit_seq(&mut guid, &[3, 4, 1, 2])?;
        bits.push(MemberBits {
            guid,
            public_len,
            officer_len,
            name_len,
        });
    }
    let info_len = n(r.bits(11)?)?;
    let mut members = BTreeMap::new();
    for mut m in bits {
        let class = r.u8()?;
        r.skip(4)?;
        let name = r.string(m.name_len)?;
        r.xor_byte_seq(&mut m.guid, &[0])?;
        r.skip(24)?;
        let level = r.u8()?;
        let flags = r.u8()?;
        let zone = r.u32_le()?;
        r.skip(4)?;
        r.xor_byte_seq(&mut m.guid, &[3])?;
        r.skip(8)?;
        let officer_note = r.string(m.officer_len)?;
        let last_logoff_days = f32::from_bits(r.u32_le()?);
        r.skip(1 + 4 + 4)?;
        r.xor_byte_seq(&mut m.guid, &[5, 7])?;
        let public_note = r.string(m.public_len)?;
        r.xor_byte_seq(&mut m.guid, &[4])?;
        r.skip(8 + 4)?;
        r.xor_byte_seq(&mut m.guid, &[6, 1, 2])?;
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
    r.skip(4 + 4)?;
    r.skip(info_len)?;
    r.skip(4)?;
    Some((r.string(motd_len)?, members))
}

/// SMSG_GUILD_RANKS_UPDATE as `[changer, target, rank]`, or Scala's error line when a lookup fails.
#[must_use]
pub fn rank_change(
    body: &[u8],
    roster: &GuildSnapshot,
) -> Option<Result<(GuildEventKind, Vec<String>), String>> {
    let mut r = BitReader::new(body);
    let (mut g, mut t) = ([0u8; 8], [0u8; 8]);
    r.bit_seq(&mut t, &[5, 6])?;
    r.bit_seq(&mut g, &[0, 1])?;
    r.bit_seq(&mut t, &[3])?;
    r.bit_seq(&mut g, &[4])?;
    r.bit_seq(&mut t, &[2])?;
    r.bit_seq(&mut g, &[6, 3, 7])?;
    r.bit_seq(&mut t, &[4, 0, 1])?;
    r.bit_seq(&mut g, &[2])?;
    r.bit_seq(&mut t, &[7])?;
    let promoted = r.bit()?;
    r.bit_seq(&mut g, &[5])?;
    r.xor_byte_seq(&mut t, &[2])?;
    r.xor_byte_seq(&mut g, &[1])?;
    r.xor_byte_seq(&mut t, &[6, 1, 5])?;
    r.xor_byte_seq(&mut g, &[0])?;
    let rank = r.u32_le()?;
    r.xor_byte_seq(&mut g, &[3, 7])?;
    r.xor_byte_seq(&mut t, &[7])?;
    r.xor_byte_seq(&mut g, &[2])?;
    r.xor_byte_seq(&mut t, &[3, 4])?;
    r.xor_byte_seq(&mut g, &[6, 5])?;
    r.xor_byte_seq(&mut t, &[0])?;
    r.xor_byte_seq(&mut g, &[4])?;
    let (guid, target) = (u64::from_le_bytes(g), u64::from_le_bytes(t));
    let Some(name) = roster.members.get(&guid) else {
        return Some(Err(format!(
            "GUID {guid} for SMSG_GUILD_RANKS_UPDATE not found in guild roster!"
        )));
    };
    let Some(target_name) = roster.members.get(&target) else {
        return Some(Err(format!(
            "Target GUID {target} for SMSG_GUILD_RANKS_UPDATE not found in guild roster!"
        )));
    };
    let Some(rank_name) = u8::try_from(rank).ok().and_then(|id| roster.ranks.get(&id)) else {
        return Some(Err(format!(
            "Rank ID {rank} for SMSG_GUILD_RANKS_UPDATE not found!"
        )));
    };
    let kind = if promoted {
        GuildEventKind::Promoted
    } else {
        GuildEventKind::Demoted
    };
    Some(Ok((
        kind,
        vec![name.name.clone(), target_name.name.clone(), rank_name.clone()],
    )))
}

fn invite_accept(body: &[u8]) -> Option<(GuildEventKind, Vec<String>)> {
    let mut r = BitReader::new(body);
    let mut g = [0u8; 8];
    r.bit_seq(&mut g, &[6, 1, 3])?;
    let len = n(r.bits(6)?)?;
    r.bit_seq(&mut g, &[7, 4, 2, 5, 0])?;
    r.xor_byte_seq(&mut g, &[2, 4, 1, 6, 5])?;
    r.skip(4)?;
    r.xor_byte_seq(&mut g, &[3, 0])?;
    let name = r.string(len)?;
    r.xor_byte_seq(&mut g, &[7])?;
    Some((GuildEventKind::Joined, vec![name]))
}

fn member_logged(body: &[u8]) -> Option<(GuildEventKind, Vec<String>)> {
    let mut r = BitReader::new(body);
    let mut g = [0u8; 8];
    r.bit_seq(&mut g, &[0, 6])?;
    r.bit()?;
    r.bit_seq(&mut g, &[2, 5, 3])?;
    let len = n(r.bits(6)?)?;
    r.bit_seq(&mut g, &[1, 7, 4])?;
    let online = r.bit()?;
    r.xor_byte_seq(&mut g, &[3, 2, 0])?;
    r.skip(4)?;
    r.xor_byte_seq(&mut g, &[6])?;
    let name = r.string(len)?;
    r.xor_byte_seq(&mut g, &[4, 5, 7, 1])?;
    let kind = if online {
        GuildEventKind::Online
    } else {
        GuildEventKind::Offline
    };
    Some((kind, vec![name]))
}

fn leave(body: &[u8]) -> Option<(GuildEventKind, Vec<String>)> {
    let mut r = BitReader::new(body);
    let mut g = [0u8; 8];
    r.bit_seq(&mut g, &[2])?;
    let len = n(r.bits(6)?)?;
    r.bit_seq(&mut g, &[6, 5])?;
    let was_kicked = r.bit()?;
    let mut kicker = [0u8; 8];
    let mut kicker_len = 0;
    if was_kicked {
        r.bits(2)?;
        kicker_len = n(r.bits(6)?)?;
        r.bit_seq(&mut kicker, &[1, 3, 4, 2, 5, 7, 6, 0])?;
        r.bit()?;
    }
    r.bit_seq(&mut g, &[1, 0, 3, 4, 7])?;
    let kicker_name = if was_kicked {
        r.xor_byte_seq(&mut kicker, &[1, 3, 5, 2, 0, 4, 6, 7])?;
        let k = r.string(kicker_len)?;
        r.skip(4)?;
        k
    } else {
        String::new()
    };
    let name = r.string(len)?;
    r.xor_byte_seq(&mut g, &[1])?;
    r.skip(4)?;
    r.xor_byte_seq(&mut g, &[0, 4, 2, 3, 6, 5, 7])?;
    if was_kicked {
        Some((GuildEventKind::Removed, vec![name, kicker_name]))
    } else {
        Some((GuildEventKind::Left, vec![name]))
    }
}
