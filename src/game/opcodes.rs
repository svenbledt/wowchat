//! Opcodes from GamePackets.scala and its per-expansion overrides.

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
