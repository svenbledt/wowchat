//! The hardware ID trailer Conquest of Azeroth logon servers expect after the account name.
//! Layout and derivation: HardwareIdTrailer.scala on master.

use std::fmt::Write as _;

use hmac::{Hmac, KeyInit as _, Mac as _};
use sha2::{Digest as _, Sha256};

use crate::config::WowConfig;

const VERSION: u8 = 1;
const PLATFORM_WINDOWS: u8 = 0;
const KIND_SYSTEM_UUID: u8 = 1;
const HASH_SIZE: usize = 32;
const MAX_COMPONENTS: usize = 8;
const MAGIC: &[u8; 4] = b"CHW1";
const KEY: [u8; 32] = [
    0x27, 0x90, 0x39, 0x05, 0xd8, 0x5a, 0x4d, 0x78, 0xf5, 0x0c, 0x76, 0x13, 0x6f, 0x6f, 0x05, 0x3b, 0x4d,
    0xf0, 0x6f, 0x9a, 0xaf, 0xbf, 0x5f, 0xbc, 0xb1, 0xb5, 0x65, 0x32, 0x16, 0x88, 0xc5, 0xd7,
];

/// Trims white space from the ends, drops every space and '-', upper-cases ASCII letters.
fn normalise(raw: &str) -> String {
    raw.trim_matches([' ', '\t', '\r', '\n', '\u{0b}', '\u{0c}'])
        .chars()
        .filter(|c| *c != ' ' && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn hash(kind: u8, normalised: &str) -> [u8; HASH_SIZE] {
    let mut mac =
        <Hmac<Sha256>>::new_from_slice(&KEY).unwrap_or_else(|_| unreachable!("HMAC takes any key length"));
    mac.update(&[kind]);
    mac.update(normalised.as_bytes());
    mac.finalize().into_bytes().into()
}

fn encode(platform: u8, components: &[(u8, [u8; HASH_SIZE])]) -> Vec<u8> {
    let mut kept: Vec<&(u8, [u8; HASH_SIZE])> = Vec::new();
    for c in components.iter().filter(|c| c.1.iter().any(|b| *b != 0)) {
        if !kept.iter().any(|k| k.0 == c.0) {
            kept.push(c);
        }
    }
    kept.sort_by_key(|c| c.0);
    kept.truncate(MAX_COMPONENTS);
    let mut payload = vec![VERSION, platform, u8::try_from(kept.len()).unwrap_or(0)];
    for (kind, h) in kept {
        payload.push(*kind);
        payload.extend_from_slice(h);
    }
    let len = u16::try_from(payload.len()).unwrap_or(u16::MAX);
    payload.extend_from_slice(&len.to_le_bytes());
    payload.extend_from_slice(MAGIC);
    payload
}

/// The 32 hex digit system UUID this bridge reports for an identity text.
#[must_use]
pub fn uuid_of(identity: &str) -> String {
    let digest = Sha256::digest(format!("wowchat:{identity}").as_bytes());
    digest[..16].iter().fold(String::with_capacity(32), |mut out, b| {
        let _ = write!(out, "{b:02X}");
        out
    })
}

/// The trailer for this bridge: one system UUID component for the given identity.
#[must_use]
pub fn for_identity(identity: &str) -> Vec<u8> {
    let uuid = normalise(&uuid_of(identity));
    encode(
        PLATFORM_WINDOWS,
        &[(KIND_SYSTEM_UUID, hash(KIND_SYSTEM_UUID, &uuid))],
    )
}

/// The trailer sent with this configuration; empty when none is sent.
#[must_use]
pub fn configured(cfg: &WowConfig) -> Vec<u8> {
    if !cfg.coa {
        return Vec::new();
    }
    match cfg.hardware_id.as_deref() {
        Some(id) if id.eq_ignore_ascii_case("off") => Vec::new(),
        Some(id) => for_identity(id),
        None => for_identity(&String::from_utf8_lossy(&cfg.account)),
    }
}

/// The kind and hash of each component of a trailer made by `encode`.
#[must_use]
pub fn components(trailer: &[u8]) -> Vec<(u8, [u8; HASH_SIZE])> {
    if trailer.len() < 9 {
        return Vec::new();
    }
    (0..usize::from(trailer[2]))
        .filter_map(|i| {
            let at = 3 + i * (1 + HASH_SIZE);
            let h: [u8; HASH_SIZE] = trailer.get(at + 1..at + 1 + HASH_SIZE)?.try_into().ok()?;
            Some((trailer[at], h))
        })
        .collect()
}
