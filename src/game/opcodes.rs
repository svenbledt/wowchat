//! Opcodes from GamePackets.scala and its per-expansion overrides.

use crate::config::Expansion;

use super::chat::tp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Op {
    CmsgCharEnum,
    SmsgCharEnum,
    CmsgPlayerLogin,
    CmsgLogoutRequest,
    CmsgNameQuery,
    SmsgNameQuery,
    CmsgGuildQuery,
    SmsgGuildQuery,
    CmsgWho,
    SmsgWho,
    CmsgGuildRoster,
    SmsgGuildRoster,
    SmsgGuildEvent,
    CmsgMessagechat,
    SmsgMessagechat,
    CmsgJoinChannel,
    SmsgChannelNotify,
    SmsgNotification,
    CmsgPing,
    SmsgAuthChallenge,
    CmsgAuthChallenge,
    SmsgAuthResponse,
    SmsgLoginVerifyWorld,
    SmsgServerMessage,
    SmsgWardenData,
    CmsgWardenData,
    SmsgInvalidatePlayer,
    SmsgTimeSyncReq,
    CmsgTimeSyncResp,
    SmsgGmMessagechat,
    SmsgMotd,
    CmsgKeepAlive,
    SmsgClientAttestation,
    CmsgClientAttestation,
    WowConnection,
    SmsgGuildMotd,
    SmsgGuildRanksUpdate,
    SmsgGuildInviteAccept,
    SmsgGuildMemberLogged,
    SmsgGuildLeave,
    SmsgCompressedData,
}

impl Op {
    pub const ALL: &'static [Op] = &[
        Op::CmsgCharEnum,
        Op::SmsgCharEnum,
        Op::CmsgPlayerLogin,
        Op::CmsgLogoutRequest,
        Op::CmsgNameQuery,
        Op::SmsgNameQuery,
        Op::CmsgGuildQuery,
        Op::SmsgGuildQuery,
        Op::CmsgWho,
        Op::SmsgWho,
        Op::CmsgGuildRoster,
        Op::SmsgGuildRoster,
        Op::SmsgGuildEvent,
        Op::CmsgMessagechat,
        Op::SmsgMessagechat,
        Op::CmsgJoinChannel,
        Op::SmsgChannelNotify,
        Op::SmsgNotification,
        Op::CmsgPing,
        Op::SmsgAuthChallenge,
        Op::CmsgAuthChallenge,
        Op::SmsgAuthResponse,
        Op::SmsgLoginVerifyWorld,
        Op::SmsgServerMessage,
        Op::SmsgWardenData,
        Op::CmsgWardenData,
        Op::SmsgInvalidatePlayer,
        Op::SmsgTimeSyncReq,
        Op::CmsgTimeSyncResp,
        Op::SmsgGmMessagechat,
        Op::SmsgMotd,
        Op::CmsgKeepAlive,
        Op::SmsgClientAttestation,
        Op::CmsgClientAttestation,
        Op::WowConnection,
        Op::SmsgGuildMotd,
        Op::SmsgGuildRanksUpdate,
        Op::SmsgGuildInviteAccept,
        Op::SmsgGuildMemberLogged,
        Op::SmsgGuildLeave,
        Op::SmsgCompressedData,
    ];
}

type Table = &'static [(Op, u16)];

/// GamePackets.scala: Vanilla, and everything later expansions do not override.
const BASE: Table = &[
    (Op::CmsgCharEnum, 0x37),
    (Op::SmsgCharEnum, 0x3B),
    (Op::CmsgPlayerLogin, 0x3D),
    (Op::CmsgLogoutRequest, 0x4B),
    (Op::CmsgNameQuery, 0x50),
    (Op::SmsgNameQuery, 0x51),
    (Op::CmsgGuildQuery, 0x54),
    (Op::SmsgGuildQuery, 0x55),
    (Op::CmsgWho, 0x62),
    (Op::SmsgWho, 0x63),
    (Op::CmsgGuildRoster, 0x89),
    (Op::SmsgGuildRoster, 0x8A),
    (Op::SmsgGuildEvent, 0x92),
    (Op::CmsgMessagechat, 0x95),
    (Op::SmsgMessagechat, 0x96),
    (Op::CmsgJoinChannel, 0x97),
    (Op::SmsgChannelNotify, 0x99),
    (Op::SmsgNotification, 0x01CB),
    (Op::CmsgPing, 0x01DC),
    (Op::SmsgAuthChallenge, 0x01EC),
    (Op::CmsgAuthChallenge, 0x01ED),
    (Op::SmsgAuthResponse, 0x01EE),
    (Op::SmsgLoginVerifyWorld, 0x0236),
    (Op::SmsgServerMessage, 0x0291),
    (Op::SmsgWardenData, 0x02E6),
    (Op::CmsgWardenData, 0x02E7),
    (Op::SmsgInvalidatePlayer, 0x031C),
    (Op::SmsgTimeSyncReq, 0x0390),
    (Op::CmsgTimeSyncResp, 0x0391),
];

/// GamePacketsTBC.scala
const TBC: Table = &[
    (Op::SmsgGmMessagechat, 0x03B2),
    (Op::SmsgMotd, 0x033D),
    (Op::CmsgKeepAlive, 0x0406),
];

/// GamePacketsWotLK.scala
const WOTLK: Table = &[
    (Op::SmsgGmMessagechat, 0x03B3),
    (Op::CmsgKeepAlive, 0x0407),
    (Op::SmsgClientAttestation, 0x06E6),
    (Op::CmsgClientAttestation, 0x06E7),
];

/// GamePacketsCataclysm15595.scala
const CATA: Table = &[
    (Op::CmsgCharEnum, 0x0502),
    (Op::SmsgCharEnum, 0x10B0),
    (Op::CmsgPlayerLogin, 0x05B1),
    (Op::CmsgLogoutRequest, 0x0A25),
    (Op::CmsgNameQuery, 0x2224),
    (Op::SmsgNameQuery, 0x6E04),
    (Op::CmsgWho, 0x6C15),
    (Op::SmsgWho, 0x6907),
    (Op::CmsgGuildQuery, 0x4426),
    (Op::SmsgGuildQuery, 0x0E06),
    (Op::CmsgGuildRoster, 0x1226),
    (Op::SmsgGuildRoster, 0x3DA3),
    (Op::SmsgGuildEvent, 0x0705),
    (Op::SmsgMessagechat, 0x2026),
    (Op::SmsgGmMessagechat, 0x6434),
    (Op::CmsgJoinChannel, 0x0156),
    (Op::SmsgChannelNotify, 0x0825),
    (Op::SmsgNotification, 0x14A0),
    (Op::CmsgPing, 0x444D),
    (Op::SmsgAuthChallenge, 0x4542),
    (Op::CmsgAuthChallenge, 0x0449),
    (Op::SmsgAuthResponse, 0x5DB6),
    (Op::SmsgLoginVerifyWorld, 0x2005),
    (Op::SmsgServerMessage, 0x6C04),
    (Op::SmsgWardenData, 0x12E7),
    (Op::CmsgWardenData, 0x12E8),
    (Op::SmsgInvalidatePlayer, 0x6325),
    (Op::CmsgKeepAlive, 0x0015),
    (Op::SmsgTimeSyncReq, 0x3CA4),
    (Op::CmsgTimeSyncResp, 0x3B0C),
    (Op::WowConnection, 0x4F57),
    (Op::SmsgMotd, 0x0A35),
];

/// GamePacketsMoP18414.scala
const MOP: Table = &[
    (Op::CmsgCharEnum, 0x00E0),
    (Op::SmsgCharEnum, 0x11C3),
    (Op::CmsgPlayerLogin, 0x158F),
    (Op::CmsgLogoutRequest, 0x1349),
    (Op::CmsgNameQuery, 0x0328),
    (Op::SmsgNameQuery, 0x169B),
    (Op::CmsgGuildQuery, 0x1AB6),
    (Op::SmsgGuildQuery, 0x1B79),
    (Op::CmsgWho, 0x18A3),
    (Op::SmsgWho, 0x161B),
    (Op::CmsgGuildRoster, 0x1459),
    (Op::SmsgGuildRoster, 0x0BE0),
    (Op::SmsgMessagechat, 0x1A9A),
    (Op::CmsgJoinChannel, 0x148E),
    (Op::SmsgChannelNotify, 0x0F06),
    (Op::SmsgNotification, 0x0C2A),
    (Op::CmsgPing, 0x0012),
    (Op::SmsgAuthChallenge, 0x0949),
    (Op::CmsgAuthChallenge, 0x00B2),
    (Op::SmsgAuthResponse, 0x0ABA),
    (Op::SmsgLoginVerifyWorld, 0x1C0F),
    (Op::SmsgServerMessage, 0x0302),
    (Op::SmsgWardenData, 0x0C0A),
    (Op::CmsgWardenData, 0x1816),
    (Op::SmsgInvalidatePlayer, 0x102E),
    (Op::CmsgKeepAlive, 0x1A87),
    (Op::SmsgTimeSyncReq, 0x1A8F),
    (Op::CmsgTimeSyncResp, 0x01DB),
    (Op::SmsgGuildMotd, 0x0B68),
    (Op::SmsgGuildRanksUpdate, 0x0A60),
    (Op::SmsgGuildInviteAccept, 0x0B69),
    (Op::SmsgGuildMemberLogged, 0x0B70),
    (Op::SmsgGuildLeave, 0x0BF8),
    (Op::SmsgMotd, 0x183B),
    (Op::SmsgCompressedData, 0x1568),
];

/// The Scala trait chain, most derived first.
fn chain(e: Expansion) -> &'static [Table] {
    match e {
        Expansion::Vanilla => &[BASE],
        Expansion::Tbc => &[TBC, BASE],
        Expansion::Wotlk => &[WOTLK, TBC, BASE],
        Expansion::Cataclysm => &[CATA, WOTLK, TBC, BASE],
        Expansion::Mop => &[MOP, CATA, WOTLK, TBC, BASE],
    }
}

#[must_use]
pub fn id(e: Expansion, op: Op) -> Option<u16> {
    chain(e)
        .iter()
        .find_map(|t| t.iter().find(|(o, _)| *o == op).map(|(_, v)| *v))
}

/// The opcode an id stands for on that expansion; `None` for ids the bot does not handle.
#[must_use]
pub fn from_id(e: Expansion, value: u16) -> Option<Op> {
    Op::ALL.iter().copied().find(|op| id(e, *op) == Some(value))
}

/// Cataclysm and MoP have one send opcode per chat type and none for the others.
#[must_use]
pub fn chat_opcode(e: Expansion, chat_type: u8) -> Option<u16> {
    let per_type: &[(u8, u16)] = match e {
        Expansion::Cataclysm => &[
            (tp::CHANNEL, 0x1D44),
            (tp::EMOTE, 0x1156),
            (tp::GUILD, 0x3956),
            (tp::OFFICER, 0x1946),
            (tp::SAY, 0x1154),
            (tp::WHISPER, 0x0D56),
            (tp::YELL, 0x3544),
        ],
        Expansion::Mop => &[
            (tp::CHANNEL, 0x00BB),
            (tp::EMOTE, 0x103E),
            (tp::GUILD, 0x0CAE),
            (tp::OFFICER, 0x0ABF),
            (tp::SAY, 0x0A9A),
            (tp::WHISPER, 0x123E),
            (tp::YELL, 0x04AA),
        ],
        _ => return id(e, Op::CmsgMessagechat),
    };
    per_type.iter().find(|(t, _)| *t == chat_type).map(|(_, v)| *v)
}

/// GamePackets.ChatEvents where it is not the TBC numbering the bridge uses.
const VANILLA_TYPES: &[(u8, u8)] = &[
    (tp::SAY, 0x00),
    (tp::GUILD, 0x03),
    (tp::OFFICER, 0x04),
    (tp::YELL, 0x05),
    (tp::WHISPER, 0x06),
    (tp::EMOTE, 0x08),
    (tp::TEXT_EMOTE, 0x09),
    (tp::CHANNEL, 0x0E),
    (tp::SYSTEM, 0x0A),
];
const MOP_TYPES: &[(u8, u8)] = &[(tp::ACHIEVEMENT, 0x2E), (tp::GUILD_ACHIEVEMENT, 0x2F)];

fn renumbered(e: Expansion) -> &'static [(u8, u8)] {
    match e {
        Expansion::Vanilla => VANILLA_TYPES,
        Expansion::Mop => MOP_TYPES,
        _ => &[],
    }
}

/// The chat type byte to send for a bridge (TBC-numbered) chat type.
#[must_use]
pub fn to_wire(e: Expansion, chat_type: u8) -> u8 {
    renumbered(e)
        .iter()
        .find(|(c, _)| *c == chat_type)
        .map_or(chat_type, |(_, w)| *w)
}

/// The bridge chat type of a received byte; `None` for a renumbered expansion's unknown bytes.
#[must_use]
pub fn from_wire(e: Expansion, wire: u8) -> Option<u8> {
    let table = renumbered(e);
    if let Some((c, _)) = table.iter().find(|(_, w)| *w == wire) {
        return Some(*c);
    }
    match e {
        Expansion::Vanilla => None,
        _ if table.iter().any(|(c, _)| *c == wire) => None,
        _ => Some(wire),
    }
}

pub mod wotlk {
    pub const CMSG_CHAR_ENUM: u16 = 0x37;
    pub const SMSG_CHAR_ENUM: u16 = 0x3B;
    pub const CMSG_PLAYER_LOGIN: u16 = 0x3D;
    pub const CMSG_LOGOUT_REQUEST: u16 = 0x4B;
    pub const CMSG_NAME_QUERY: u16 = 0x50;
    pub const SMSG_NAME_QUERY: u16 = 0x51;
    pub const CMSG_GUILD_QUERY: u16 = 0x54;
    pub const SMSG_GUILD_QUERY: u16 = 0x55;
    pub const CMSG_WHO: u16 = 0x62;
    pub const SMSG_WHO: u16 = 0x63;
    pub const CMSG_GUILD_ROSTER: u16 = 0x89;
    pub const SMSG_GUILD_ROSTER: u16 = 0x8A;
    pub const SMSG_GUILD_EVENT: u16 = 0x92;
    pub const CMSG_MESSAGECHAT: u16 = 0x95;
    pub const SMSG_MESSAGECHAT: u16 = 0x96;
    pub const CMSG_JOIN_CHANNEL: u16 = 0x97;
    pub const SMSG_CHANNEL_NOTIFY: u16 = 0x99;
    pub const SMSG_NOTIFICATION: u16 = 0x01CB;
    pub const CMSG_PING: u16 = 0x01DC;
    pub const SMSG_AUTH_CHALLENGE: u16 = 0x01EC;
    pub const CMSG_AUTH_CHALLENGE: u16 = 0x01ED;
    pub const SMSG_AUTH_RESPONSE: u16 = 0x01EE;
    pub const SMSG_LOGIN_VERIFY_WORLD: u16 = 0x0236;
    pub const SMSG_SERVER_MESSAGE: u16 = 0x0291;
    pub const SMSG_WARDEN_DATA: u16 = 0x02E6;
    pub const CMSG_WARDEN_DATA: u16 = 0x02E7;
    pub const SMSG_INVALIDATE_PLAYER: u16 = 0x031C;
    pub const SMSG_MOTD: u16 = 0x033D;
    pub const SMSG_TIME_SYNC_REQ: u16 = 0x0390;
    pub const CMSG_TIME_SYNC_RESP: u16 = 0x0391;
    pub const SMSG_GM_MESSAGECHAT: u16 = 0x03B3;
    pub const CMSG_KEEP_ALIVE: u16 = 0x0407;
    pub const SMSG_CLIENT_ATTESTATION: u16 = 0x06E6;
    pub const CMSG_CLIENT_ATTESTATION: u16 = 0x06E7;
}
