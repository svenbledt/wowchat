//! Chat packets (GamePacketHandler*.scala `parseChatMessage`, `buildChatMessage`, name queries).

use std::collections::HashMap;

use bytes::{BufMut as _, Bytes, BytesMut};

use super::events::ChatMessage;
use super::opcodes::from_wire;
use super::opcodes::wotlk::SMSG_GM_MESSAGECHAT;
use super::reader::Reader;
use crate::config::{ChatType, Expansion};

/// Chat types for TBC and later (GamePackets.ChatEvents).
pub mod tp {
    pub const SYSTEM: u8 = 0x00;
    pub const SAY: u8 = 0x01;
    pub const GUILD: u8 = 0x04;
    pub const OFFICER: u8 = 0x05;
    pub const YELL: u8 = 0x06;
    pub const WHISPER: u8 = 0x07;
    pub const EMOTE: u8 = 0x0A;
    pub const TEXT_EMOTE: u8 = 0x0B;
    pub const CHANNEL: u8 = 0x11;
    pub const ACHIEVEMENT: u8 = 0x30;
    pub const GUILD_ACHIEVEMENT: u8 = 0x31;
}

/// The chat type byte a configured channel type stands for.
#[must_use]
pub fn tp_for(t: ChatType) -> u8 {
    match t {
        ChatType::System => tp::SYSTEM,
        ChatType::Say => tp::SAY,
        ChatType::Guild => tp::GUILD,
        ChatType::Officer => tp::OFFICER,
        ChatType::Yell => tp::YELL,
        ChatType::Emote => tp::EMOTE,
        ChatType::Whisper => tp::WHISPER,
        ChatType::Channel => tp::CHANNEL,
    }
}

/// SMSG_SERVER_MESSAGE as the text Scala relays (`handle_SMSG_SERVER_MESSAGE`).
#[must_use]
pub fn parse_server_message(body: &[u8]) -> Option<String> {
    let mut r = Reader::new(body);
    let kind = r.u32()?;
    let text = r.cstring()?;
    Some(match kind {
        1 => format!("Shutdown in {text}"),
        2 => format!("Restart in {text}"),
        4 => "Shutdown cancelled.".to_owned(),
        5 => "Restart cancelled.".to_owned(),
        _ => text,
    })
}

/// `wants(tp, lower-cased channel)`: whether any configured channel relays this to Discord.
#[must_use]
pub fn parse_chat_wotlk(
    id: u16,
    body: &[u8],
    self_guid: u64,
    wants: &dyn Fn(u8, Option<&str>) -> bool,
) -> Option<ChatMessage> {
    parse_chat_tbc(body, id == SMSG_GM_MESSAGECHAT, self_guid, wants)
}

/// TBC and WotLK layout; `gm_header`: WotLK's GM chat carries the GM's name first.
#[must_use]
pub fn parse_chat_tbc(
    body: &[u8],
    gm_header: bool,
    self_guid: u64,
    wants: &dyn Fn(u8, Option<&str>) -> bool,
) -> Option<ChatMessage> {
    let mut r = Reader::new(body);
    let tp = r.u8()?;
    let lang = r.i32()?;
    if lang == -1 {
        return None;
    }
    let guid = r.u64()?;
    if tp != tp::SYSTEM && guid == self_guid {
        return None;
    }
    r.skip(4)?;
    if gm_header {
        r.skip(4)?;
        r.cstring()?;
    }
    let channel = if tp == tp::CHANNEL {
        Some(r.cstring()?)
    } else {
        None
    };
    let lower = channel.as_ref().map(|c| c.to_lowercase());
    if tp != tp::GUILD_ACHIEVEMENT && !wants(tp, lower.as_deref()) {
        return None;
    }
    r.skip(8)?;
    let len = usize::try_from(r.i32()?).ok()?;
    let text = String::from_utf8_lossy(r.take(len.checked_sub(1)?)?).into_owned();
    if tp == tp::GUILD_ACHIEVEMENT {
        return None;
    }
    Some(ChatMessage {
        tp,
        lang,
        sender_guid: guid,
        sender: None,
        sender_class: None,
        channel,
        text,
    })
}

/// CMSG_MESSAGECHAT body: type, language, optional target (whisper/channel name), text.
#[must_use]
pub fn build_chat(tp: u8, lang: i32, text: &str, target: Option<&str>) -> Bytes {
    let mut out = BytesMut::with_capacity(10 + text.len() + target.map_or(0, str::len));
    out.put_u32_le(u32::from(tp));
    out.put_i32_le(lang);
    if let Some(t) = target {
        out.put_slice(t.as_bytes());
        out.put_u8(0);
    }
    out.put_slice(text.as_bytes());
    out.put_u8(0);
    out.freeze()
}

/// Vanilla SMSG_MESSAGECHAT (GamePacketHandler.scala `parseChatMessage`); types are renumbered.
#[must_use]
pub fn parse_chat_vanilla(
    body: &[u8],
    self_guid: u64,
    wants: &dyn Fn(u8, Option<&str>) -> bool,
) -> Option<ChatMessage> {
    let mut r = Reader::new(body);
    let wire = r.u8()?;
    let lang = r.i32()?;
    if lang == -1 {
        return None;
    }
    let tp = from_wire(Expansion::Vanilla, wire)?;
    let channel = if tp == tp::CHANNEL {
        let name = r.cstring()?;
        r.skip(4)?;
        Some(name)
    } else {
        None
    };
    let lower = channel.as_ref().map(|c| c.to_lowercase());
    if !wants(tp, lower.as_deref()) {
        return None;
    }
    let guid = r.u64()?;
    if tp != tp::SYSTEM && guid == self_guid {
        return None;
    }
    if tp == tp::SAY || tp == tp::YELL {
        r.skip(8)?;
    }
    let len = usize::try_from(r.i32()?).ok()?;
    let text = String::from_utf8_lossy(r.take(len.checked_sub(1)?)?).into_owned();
    Some(ChatMessage {
        tp,
        lang,
        sender_guid: guid,
        sender: None,
        sender_class: None,
        channel,
        text,
    })
}

/// SMSG_NAME_QUERY (Vanilla and TBC): guid, name, realm, race, gender, class as u32 each.
#[must_use]
pub fn parse_name_query_base(body: &[u8]) -> Option<(u64, String, u8)> {
    let mut r = Reader::new(body);
    let guid = r.u64()?;
    let name = r.cstring()?;
    r.cstring()?;
    r.skip(8)?;
    Some((guid, name, r.u32()?.to_le_bytes()[0]))
}

/// SMSG_NAME_QUERY (WotLK): packed guid, known flag, name, realm, race, gender, class.
#[must_use]
pub fn parse_name_query_wotlk(body: &[u8]) -> Option<(u64, String, u8)> {
    let mut r = Reader::new(body);
    let guid = r.packed_guid()?;
    if r.u8()? != 0 {
        return Some((guid, "UNKNOWN".to_owned(), 0xFF));
    }
    let name = r.cstring()?;
    r.cstring()?;
    r.skip(2)?;
    Some((guid, name, r.u8()?))
}

/// Messages from players whose name is not known yet, in arrival order per player.
#[derive(Default)]
pub struct NameQueue {
    waiting: HashMap<u64, Vec<ChatMessage>>,
}

impl NameQueue {
    /// Queues the message; true when this guid needs a name query (first message waiting).
    pub fn push(&mut self, message: ChatMessage) -> bool {
        let list = self.waiting.entry(message.sender_guid).or_default();
        list.push(message);
        list.len() == 1
    }

    pub fn resolve(&mut self, guid: u64, name: &str, class: u8) -> Vec<ChatMessage> {
        let mut out = self.waiting.remove(&guid).unwrap_or_default();
        for m in &mut out {
            m.sender = Some(name.to_owned());
            m.sender_class = Some(class);
        }
        out
    }

    pub fn clear(&mut self) {
        self.waiting.clear();
    }
}

/// `ChatChannelIds.getId` for TBC/WotLK: well-known channels join by id (by their first word),
/// custom ones by name.
#[must_use]
pub fn channel_id(name: &str) -> u32 {
    let first = name.split(' ').next().unwrap_or("").to_lowercase();
    match first.as_str() {
        "general" => 0x01,
        "trade" => 0x02,
        "localdefense" => 0x16,
        "worlddefense" => 0x17,
        "guildrecruitment" => 0x19,
        "lookingforgroup" => 0x1A,
        _ => 0x00,
    }
}

/// A guild achievement line (`CHAT_MSG_GUILD_ACHIEVEMENT`): the earner's guid and the achievement id
/// that follows the text.
#[must_use]
pub fn parse_guild_achievement_wotlk(body: &[u8]) -> Option<(u64, u32)> {
    let mut r = Reader::new(body);
    if r.u8()? != tp::GUILD_ACHIEVEMENT {
        return None;
    }
    r.skip(4)?;
    let guid = r.u64()?;
    r.skip(4 + 8)?;
    let len = usize::try_from(r.i32()?).ok()?;
    r.skip(len)?;
    r.skip(1)?;
    let id = r.u32()?;
    Some((guid, id))
}
