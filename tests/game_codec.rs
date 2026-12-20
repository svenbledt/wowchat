#![allow(clippy::unwrap_used)]

mod common;

use bytes::{Bytes, BytesMut};
use common::{field, fixture, hex};
use tokio_util::codec::{Decoder as _, Encoder as _};
use wowchat::crypto::header::{BasicCrypt, HeaderCrypt, WotlkCrypt};
use wowchat::game::auth::auth_session_wotlk;
use wowchat::game::opcodes::wotlk::{CMSG_AUTH_CHALLENGE, CMSG_PING};
use wowchat::game::{GameCodec, Packet};

#[test]
fn auth_session_matches_scala() {
    for v in fixture("auth_session").as_array().unwrap() {
        let key: [u8; 40] = field(v, "session_key").try_into().unwrap();
        let body = auth_session_wotlk(
            v["account"].as_str().unwrap().as_bytes(),
            u16::try_from(v["build"].as_u64().unwrap()).unwrap(),
            u32::try_from(v["realm_id"].as_u64().unwrap()).unwrap(),
            u32::try_from(v["server_seed"].as_u64().unwrap()).unwrap(),
            u32::try_from(v["client_seed"].as_u64().unwrap()).unwrap(),
            &key,
        );
        assert_eq!(hex(&body), v["payload"].as_str().unwrap(), "{}", v["account"]);
    }
}

fn server_side(key: &[u8]) -> WotlkCrypt {
    let mut c = WotlkCrypt::default();
    c.init(key);
    c
}

/// What a WotLK server sends: header encrypted with the server-to-client stream.
fn server_frame(server: &mut ServerRc4, id: u16, body: &[u8]) -> Vec<u8> {
    let size = u32::try_from(body.len() + 2).unwrap();
    let id = id.to_le_bytes();
    let mut header = if size > 0x7FFF {
        let s = (size | 0x80_0000).to_be_bytes();
        vec![s[1], s[2], s[3], id[0], id[1]]
    } else {
        let s = u16::try_from(size).unwrap().to_be_bytes();
        vec![s[0], s[1], id[0], id[1]]
    };
    server.0.apply(&mut header);
    [header, body.to_vec()].concat()
}

/// The server's encrypting stream is the client's decrypting one: same seed, same drop.
struct ServerRc4(wowchat::crypto::rc4::Rc4);

fn server_rc4(key: &[u8]) -> ServerRc4 {
    ServerRc4(wowchat::crypto::header::server_stream(key))
}

#[test]
fn decodes_header_split_across_reads() {
    let key = [7u8; 40];
    let mut codec = GameCodec::new(Box::new(server_side(&key)), true);
    let mut server = server_rc4(&key);
    let mut wire = server_frame(&mut server, 0x01EE, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    wire.extend(server_frame(&mut server, 0x0096, &[0xAA]));
    let mut buf = BytesMut::new();
    let mut got = Vec::new();
    for b in wire {
        buf.extend_from_slice(&[b]);
        while let Some(p) = codec.decode(&mut buf).unwrap() {
            got.push(p);
        }
    }
    assert_eq!(
        got,
        vec![
            Packet {
                id: 0x01EE,
                body: Bytes::from_static(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10])
            },
            Packet {
                id: 0x0096,
                body: Bytes::from_static(&[0xAA])
            },
        ]
    );
}

#[test]
fn decodes_large_header() {
    let key = [9u8; 40];
    let mut codec = GameCodec::new(Box::new(server_side(&key)), true);
    let mut server = server_rc4(&key);
    let body = vec![0x5A; 0x9000];
    let mut buf = BytesMut::from(&server_frame(&mut server, 0x03B3, &body)[..]);
    let p = codec.decode(&mut buf).unwrap().unwrap();
    assert_eq!((p.id, p.body.len()), (0x03B3, 0x9000));
    assert!(buf.is_empty());
}

#[test]
fn decodes_plain_header_before_init() {
    let mut codec = GameCodec::new(Box::new(WotlkCrypt::default()), true);
    let mut buf = BytesMut::from(&[0x00, 0x06, 0xEC, 0x01, 1, 2, 3, 4][..]);
    let p = codec.decode(&mut buf).unwrap().unwrap();
    assert_eq!((p.id, &p.body[..]), (0x01EC, &[1, 2, 3, 4][..]));
}

#[test]
fn encodes_auth_challenge_unencrypted() {
    let mut codec = GameCodec::new(Box::new(BasicCrypt::default()), false);
    let mut out = BytesMut::new();
    codec
        .encode(
            Packet {
                id: CMSG_AUTH_CHALLENGE,
                body: Bytes::from_static(&[9, 9, 9]),
            },
            &mut out,
        )
        .unwrap();
    assert_eq!(&out[..], &[0x00, 0x05, 0xED, 0x01, 9, 9, 9]);
}

#[test]
fn encodes_other_packets_with_six_byte_encrypted_header() {
    let key = [3u8; 40];
    let mut crypt = WotlkCrypt::default();
    crypt.init(&key);
    let mut codec = GameCodec::new(Box::new(crypt), true);
    let mut out = BytesMut::new();
    codec
        .encode(
            Packet {
                id: CMSG_PING,
                body: Bytes::from_static(&[1, 2]),
            },
            &mut out,
        )
        .unwrap();
    let mut expected = vec![0x00, 0x06, 0xDC, 0x01, 0, 0];
    let mut reference = WotlkCrypt::default();
    reference.init(&key);
    reference.encrypt(&mut expected);
    expected.extend_from_slice(&[1, 2]);
    assert_eq!(&out[..], &expected[..]);
}
