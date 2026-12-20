use wowchat::config::Expansion::{self, Cataclysm, Mop, Tbc, Vanilla, Wotlk};
use wowchat::game::chat::tp;
use wowchat::game::opcodes::{Op, chat_opcode, from_wire, id, to_wire};

const ALL: [Expansion; 5] = [Vanilla, Tbc, Wotlk, Cataclysm, Mop];

#[test]
fn shared_opcodes_until_wotlk() {
    for e in [Vanilla, Tbc, Wotlk] {
        assert_eq!(id(e, Op::CmsgCharEnum), Some(0x37));
        assert_eq!(id(e, Op::SmsgMessagechat), Some(0x96));
        assert_eq!(id(e, Op::SmsgAuthChallenge), Some(0x01EC));
        assert_eq!(id(e, Op::SmsgTimeSyncReq), Some(0x0390));
    }
    assert_eq!(id(Vanilla, Op::SmsgMotd), None);
    assert_eq!(id(Vanilla, Op::CmsgKeepAlive), None);
    assert_eq!(id(Vanilla, Op::SmsgGmMessagechat), None);
    assert_eq!(id(Tbc, Op::SmsgGmMessagechat), Some(0x03B2));
    assert_eq!(id(Tbc, Op::SmsgMotd), Some(0x033D));
    assert_eq!(id(Tbc, Op::CmsgKeepAlive), Some(0x0406));
    assert_eq!(id(Tbc, Op::SmsgClientAttestation), None);
    assert_eq!(id(Wotlk, Op::SmsgGmMessagechat), Some(0x03B3));
    assert_eq!(id(Wotlk, Op::CmsgKeepAlive), Some(0x0407));
    assert_eq!(id(Wotlk, Op::SmsgClientAttestation), Some(0x06E6));
    assert_eq!(id(Wotlk, Op::WowConnection), None);
}

#[test]
fn cataclysm_opcodes() {
    let want = [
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
        (Op::SmsgClientAttestation, 0x06E6),
    ];
    for (op, v) in want {
        assert_eq!(id(Cataclysm, op), Some(v), "{op:?}");
    }
    assert_eq!(id(Cataclysm, Op::SmsgCompressedData), None);
}

#[test]
fn mop_opcodes() {
    let want = [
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
        (Op::SmsgGuildEvent, 0x0705),
        (Op::SmsgGmMessagechat, 0x6434),
        (Op::WowConnection, 0x4F57),
    ];
    for (op, v) in want {
        assert_eq!(id(Mop, op), Some(v), "{op:?}");
    }
}

#[test]
fn from_id_reverses_id() {
    for e in ALL {
        for op in Op::ALL {
            if let Some(v) = id(e, *op) {
                assert_eq!(from_id(e, v), Some(*op), "{e:?} {op:?} 0x{v:04X}");
            }
        }
    }
}

#[test]
fn from_id_unknown_is_none() {
    for e in ALL {
        assert_eq!(from_id(e, 0xFFFF), None);
    }
    assert_eq!(from_id(Wotlk, 0x4F57), None);
}

use wowchat::game::opcodes::from_id;

#[test]
fn chat_send_opcodes() {
    for e in [Vanilla, Tbc, Wotlk] {
        assert_eq!(chat_opcode(e, tp::GUILD), Some(0x95));
        assert_eq!(chat_opcode(e, tp::SYSTEM), Some(0x95));
    }
    let cata = [
        (tp::CHANNEL, 0x1D44),
        (tp::EMOTE, 0x1156),
        (tp::GUILD, 0x3956),
        (tp::OFFICER, 0x1946),
        (tp::SAY, 0x1154),
        (tp::WHISPER, 0x0D56),
        (tp::YELL, 0x3544),
    ];
    for (t, v) in cata {
        assert_eq!(chat_opcode(Cataclysm, t), Some(v));
    }
    let mop = [
        (tp::CHANNEL, 0x00BB),
        (tp::EMOTE, 0x103E),
        (tp::GUILD, 0x0CAE),
        (tp::OFFICER, 0x0ABF),
        (tp::SAY, 0x0A9A),
        (tp::WHISPER, 0x123E),
        (tp::YELL, 0x04AA),
    ];
    for (t, v) in mop {
        assert_eq!(chat_opcode(Mop, t), Some(v));
    }
    assert_eq!(chat_opcode(Cataclysm, tp::SYSTEM), None);
    assert_eq!(chat_opcode(Mop, tp::TEXT_EMOTE), None);
}

#[test]
fn chat_types_on_the_wire() {
    let vanilla = [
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
    for (canonical, wire) in vanilla {
        assert_eq!(to_wire(Vanilla, canonical), wire);
        assert_eq!(from_wire(Vanilla, wire), Some(canonical));
    }
    for e in [Tbc, Wotlk, Cataclysm, Mop] {
        for t in [tp::SAY, tp::GUILD, tp::CHANNEL, tp::SYSTEM, tp::TEXT_EMOTE] {
            assert_eq!(to_wire(e, t), t);
            assert_eq!(from_wire(e, t), Some(t));
        }
    }
    assert_eq!(to_wire(Mop, tp::ACHIEVEMENT), 0x2E);
    assert_eq!(to_wire(Mop, tp::GUILD_ACHIEVEMENT), 0x2F);
    assert_eq!(from_wire(Mop, 0x2F), Some(tp::GUILD_ACHIEVEMENT));
    assert_eq!(to_wire(Vanilla, tp::GUILD_ACHIEVEMENT), 0x31);
    assert_eq!(
        from_wire(Vanilla, 0x01),
        None,
        "0x01 is no Vanilla chat type the bot knows"
    );
}
