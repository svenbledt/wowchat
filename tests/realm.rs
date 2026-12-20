use bytes::BytesMut;
use tokio_util::codec::Decoder as _;
use wowchat::config::{Config, Expansion, load};
use wowchat::crypto::hwid;
use wowchat::realm::packets::{self, AuthResult, RealmEntry};
use wowchat::realm::{RealmCodec, RealmError, logon_challenge};

fn config(version: &str, account: &str) -> Config {
    let vars = [
        ("DISCORD_TOKEN", "t"),
        ("WOW_ACCOUNT", account),
        ("WOW_PASSWORD", "p"),
        ("WOW_CHARACTER", "c"),
        ("WOW_REALMLIST", "h"),
        ("WOW_REALM", "Frostmourne"),
        ("WOW_VERSION", version),
    ];
    match load(None, &|k| {
        vars.iter().find(|(n, _)| *n == k).map(|(_, v)| (*v).to_owned())
    }) {
        Ok(c) => c,
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn logon_challenge_layout() {
    let p = logon_challenge(&config("3.3.5", "bot").wow, &[]);
    let mut expected = vec![0x00, 0x08, 33, 0x00];
    expected.extend_from_slice(b"WoW\0");
    expected.extend_from_slice(&[3, 3, 5]);
    expected.extend_from_slice(&12340u16.to_le_bytes());
    expected.extend_from_slice(b"68x\0");
    expected.extend_from_slice(b"XSO\0");
    expected.extend_from_slice(b"SUne");
    expected.extend_from_slice(&[0, 0, 0, 0, 127, 0, 0, 1, 3]);
    expected.extend_from_slice(b"BOT");
    assert_eq!(p, expected);
}

#[test]
fn vanilla_challenge_uses_protocol_3() {
    let p = logon_challenge(&config("1.12.1", "bot").wow, &[]);
    assert_eq!(&p[..2], &[0x00, 0x03]);
    assert_eq!(&p[8..13], &[1, 12, 1, 0xF3, 0x16]);
}

#[test]
fn coa_challenge_appends_trailer() {
    let cfg = config("coa", "bot");
    let trailer = hwid::configured(&cfg.wow);
    assert_eq!(trailer, hwid::for_identity("BOT"));
    let p = logon_challenge(&cfg.wow, &trailer);
    assert!(p.ends_with(&trailer));
    assert_eq!(
        u16::from_le_bytes([p[2], p[3]]),
        u16::try_from(30 + 3 + trailer.len()).unwrap()
    );
}

#[test]
fn version_invalid_is_refused() {
    match packets::parse_challenge(&[0x00, 0x09]) {
        Err(RealmError::Refused(r)) => assert_eq!(r, AuthResult(0x09)),
        _ => panic!("expected Refused"),
    }
}

#[test]
fn two_factor_accounts_are_unsupported() {
    let mut body = vec![0x00, 0x00];
    body.extend_from_slice(&[0; 32]);
    body.extend_from_slice(&[1, 7, 32]);
    body.extend_from_slice(&[0; 32 + 32 + 16]);
    body.push(0x04);
    assert!(matches!(
        packets::parse_challenge(&body),
        Err(RealmError::Unsupported(_))
    ));
    *body.last_mut().unwrap() = 0;
    assert!(packets::parse_challenge(&body).is_ok());
}

#[test]
fn unknown_account_on_challenge_retries_soon() {
    assert!(matches!(
        packets::parse_challenge(&[0x00, 0x04]),
        Err(RealmError::Disconnected(_))
    ));
}

#[test]
fn wrong_password_on_proof_is_refused() {
    assert!(matches!(
        packets::check_proof(&[0x05, 0, 0], &[0; 20]),
        Err(RealmError::Refused(AuthResult(0x05)))
    ));
}

#[test]
fn proof_mismatch_retries_soon() {
    let mut body = vec![0x00];
    body.extend_from_slice(&[1; 20]);
    body.extend_from_slice(&[0; 10]);
    assert!(matches!(
        packets::check_proof(&body, &[2; 20]),
        Err(RealmError::Disconnected(_))
    ));
    assert!(packets::check_proof(&body, &[1; 20]).is_ok());
}

fn tbc_realm(name: &str, address: &str, id: u8, flags: u8) -> Vec<u8> {
    let mut r = vec![0x00, 0x00, flags];
    r.extend_from_slice(name.as_bytes());
    r.push(0);
    r.extend_from_slice(address.as_bytes());
    r.push(0);
    r.extend_from_slice(&[0, 0, 0, 0, 1, 1, id]);
    if flags & 0x04 != 0 {
        r.extend_from_slice(&[3, 3, 5, 0x34, 0x30]);
    }
    r
}

#[test]
fn realm_list_picks_configured_name_case_insensitive() {
    let mut body = vec![0, 0, 0, 0, 2, 0];
    body.extend(tbc_realm("Icecrown", "1.2.3.4:8085", 1, 0x04));
    body.extend(tbc_realm("Frostmourne", " 5.6.7.8 : 8086 ", 7, 0x00));
    let list = packets::parse_realm_list(&body, Expansion::Wotlk);
    assert_eq!(list.len(), 2);
    let picked = packets::pick_realm(&list, "frostmourne").unwrap();
    assert_eq!(
        *picked,
        RealmEntry {
            name: "Frostmourne".into(),
            address: " 5.6.7.8 : 8086 ".into(),
            id: 7
        }
    );
    assert_eq!(
        packets::split_address(&picked.address).unwrap(),
        ("5.6.7.8".to_owned(), 8086)
    );
}

#[test]
fn realm_port_overflow_wraps_like_scala() {
    assert_eq!(packets::split_address("1.2.3.4:73621").unwrap().1, 8085);
}

#[test]
fn missing_realm_is_reported() {
    let body = [0, 0, 0, 0, 0, 0];
    let list = packets::parse_realm_list(&body, Expansion::Wotlk);
    assert!(matches!(
        packets::pick_realm(&list, "x"),
        Err(RealmError::RealmNotFound(_))
    ));
}

#[test]
fn vanilla_realm_list_strips_build_suffix() {
    let mut body = vec![0, 0, 0, 0, 1];
    body.extend_from_slice(&[1, 0, 0, 0, 0x04]);
    body.extend_from_slice(b"Nost (1,12,1)\x00127.0.0.1:8085\x00");
    body.extend_from_slice(&[0, 0, 0, 0, 1, 1, 9]);
    let list = packets::parse_realm_list(&body, Expansion::Vanilla);
    assert_eq!(list[0].name, "Nost");
    assert_eq!(list[0].id, 9);
}

#[test]
fn codec_waits_for_a_full_challenge() {
    let mut codec = RealmCodec::new(Expansion::Wotlk);
    let mut body = vec![0x00, 0x00];
    body.extend_from_slice(&[0; 115]);
    body.push(0x00);
    let mut buf = BytesMut::new();
    buf.extend_from_slice(&[0x00]);
    assert!(codec.decode(&mut buf).unwrap().is_none());
    buf.extend_from_slice(&body[..60]);
    assert!(codec.decode(&mut buf).unwrap().is_none());
    buf.extend_from_slice(&body[60..]);
    let (id, packet) = codec.decode(&mut buf).unwrap().unwrap();
    assert_eq!((id, packet.len()), (0x00, 118));
    assert!(buf.is_empty());
}

#[test]
fn codec_frames_realm_list_by_length() {
    let mut codec = RealmCodec::new(Expansion::Wotlk);
    let mut buf = BytesMut::from(&[0x10, 0x03, 0x00, 0xAA, 0xBB, 0xCC, 0x01][..]);
    let (id, packet) = codec.decode(&mut buf).unwrap().unwrap();
    assert_eq!((id, &packet[..]), (0x10, &[0xAA, 0xBB, 0xCC][..]));
    assert_eq!(&buf[..], &[0x01]);
}

#[test]
fn codec_short_failed_proof() {
    let mut codec = RealmCodec::new(Expansion::Wotlk);
    let mut buf = BytesMut::from(&[0x01, 0x05][..]);
    let (id, packet) = codec.decode(&mut buf).unwrap().unwrap();
    assert_eq!((id, &packet[..]), (0x01, &[0x05][..]));
}

#[test]
fn ban_or_suspension_on_challenge_is_refused() {
    for code in [0x03, 0x0C] {
        assert!(matches!(
            packets::parse_challenge(&[0x00, code]),
            Err(RealmError::Refused(AuthResult(c))) if c == code
        ));
    }
}

#[test]
fn azerothcore_wrong_password_on_proof_is_refused() {
    assert!(matches!(
        packets::check_proof(&[0x04, 0, 0], &[0; 20]),
        Err(RealmError::Refused(AuthResult(0x04)))
    ));
}
