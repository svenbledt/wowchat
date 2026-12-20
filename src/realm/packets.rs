//! Realm server packet builders and parsers (RealmPacketHandler*.scala on master).

use std::fmt;
use std::sync::LazyLock;

use regex::Regex;

use crate::config::{Expansion, Platform, WowConfig};

use super::RealmError;

pub const CMD_AUTH_LOGON_CHALLENGE: u8 = 0x00;
pub const CMD_AUTH_LOGON_PROOF: u8 = 0x01;
pub const CMD_REALM_LIST: u8 = 0x10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthResult(pub u8);

impl AuthResult {
    pub const SUCCESS: u8 = 0x00;
    pub const BANNED: u8 = 0x03;
    pub const UNKNOWN_ACCOUNT: u8 = 0x04;
    pub const INCORRECT_PASSWORD: u8 = 0x05;
    pub const ALREADY_ONLINE: u8 = 0x06;
    pub const VERSION_INVALID: u8 = 0x09;
    pub const VERSION_UPDATE: u8 = 0x0A;
    pub const SUSPENDED: u8 = 0x0C;
    pub const NO_ACCESS: u8 = 0x0D;
    pub const SUCCESS_SURVEY: u8 = 0x0E;

    #[must_use]
    pub fn is_success(self) -> bool {
        self.0 == Self::SUCCESS || self.0 == Self::SUCCESS_SURVEY
    }
}

impl fmt::Display for AuthResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self.0 {
            Self::SUCCESS | Self::SUCCESS_SURVEY => "Success!",
            Self::BANNED => "Your account has been banned!",
            Self::INCORRECT_PASSWORD => "Incorrect username or password!",
            Self::UNKNOWN_ACCOUNT => {
                "Login failed. Possibly incorrect username or password. Wait a moment and try again!"
            }
            Self::ALREADY_ONLINE => "Your account is already online. Wait a moment and try again!",
            Self::VERSION_INVALID => {
                "Invalid realm version for this server! Is your realm_build in config correct?"
            }
            Self::VERSION_UPDATE => {
                "Old realm version for this server! Is your realm_build in config correct?"
            }
            Self::SUSPENDED => "Your account has been suspended!",
            Self::NO_ACCESS => "Login failed! You do not have access to this server!",
            x => return write!(f, "Failed to login to realm server! Error code: {x:02X}"),
        };
        f.write_str(text)
    }
}

/// `ByteUtils.stringToInt` written little endian: the text reversed, zero-padded to 4 bytes.
fn four_cc(text: &str) -> [u8; 4] {
    let mut out = [0u8; 4];
    for (slot, b) in out.iter_mut().zip(text.bytes().rev()) {
        *slot = b;
    }
    out
}

/// The whole CMD_AUTH_LOGON_CHALLENGE packet, opcode included.
#[must_use]
pub fn logon_challenge(cfg: &WowConfig, trailer: &[u8]) -> Vec<u8> {
    let version: Vec<u8> = cfg.version.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    let size = u16::try_from(30 + cfg.account.len() + trailer.len()).unwrap_or(u16::MAX);
    let mut p = Vec::with_capacity(4 + usize::from(size));
    p.push(CMD_AUTH_LOGON_CHALLENGE);
    p.push(if cfg.expansion == Expansion::Vanilla { 3 } else { 8 });
    p.extend_from_slice(&size.to_le_bytes());
    p.extend_from_slice(&four_cc("WoW"));
    p.extend((0..3).map(|i| version.get(i).copied().unwrap_or(0)));
    p.extend_from_slice(&cfg.realm_build.to_le_bytes());
    p.extend_from_slice(&four_cc("x86"));
    p.extend_from_slice(&four_cc(match cfg.platform {
        Platform::Windows => "Win",
        Platform::Mac => "OSX",
    }));
    p.extend_from_slice(&four_cc(&cfg.locale));
    p.extend_from_slice(&[0, 0, 0, 0, 127, 0, 0, 1]);
    p.push(u8::try_from(cfg.account.len()).unwrap_or(u8::MAX));
    p.extend_from_slice(&cfg.account);
    p.extend_from_slice(trailer);
    p
}

/// What the server's logon challenge gives the client for the SRP6 proof (wire order).
pub struct Challenge {
    pub b: Vec<u8>,
    pub g: Vec<u8>,
    pub n: Vec<u8>,
    pub salt: Vec<u8>,
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], RealmError> {
        let out = self
            .data
            .get(self.at..self.at + n)
            .ok_or_else(|| RealmError::Disconnected("truncated realm packet".to_owned()))?;
        self.at += n;
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, RealmError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, RealmError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn cstring(&mut self) -> Result<String, RealmError> {
        let rest = self.data.get(self.at..).unwrap_or_default();
        let end = rest
            .iter()
            .position(|b| *b == 0)
            .ok_or_else(|| RealmError::Disconnected("truncated realm packet".to_owned()))?;
        self.at += end + 1;
        Ok(String::from_utf8_lossy(&rest[..end]).into_owned())
    }
}

/// Challenge failures: a bad realm version, ban or suspension will not fix itself; anything else may.
pub fn parse_challenge(body: &[u8]) -> Result<Challenge, RealmError> {
    let mut r = Reader::new(body);
    r.u8()?;
    let result = AuthResult(r.u8()?);
    if !result.is_success() {
        return Err(match result.0 {
            AuthResult::VERSION_INVALID
            | AuthResult::VERSION_UPDATE
            | AuthResult::BANNED
            | AuthResult::SUSPENDED => RealmError::Refused(result),
            _ => RealmError::Disconnected(result.to_string()),
        });
    }
    let b = r.take(32)?.to_vec();
    let g_len = usize::from(r.u8()?);
    let g = r.take(g_len)?.to_vec();
    let n_len = usize::from(r.u8()?);
    let n = r.take(n_len)?.to_vec();
    let salt = r.take(32)?.to_vec();
    r.take(16)?;
    let security_flags = r.u8()?;
    if security_flags != 0 {
        return Err(RealmError::Unsupported(format!(
            "Two factor authentication of type {security_flags} is enabled for this account which is not supported. Please disable it or use another account."
        )));
    }
    Ok(Challenge { b, g, n, salt })
}

/// The whole CMD_AUTH_LOGON_PROOF packet: A, M1, CRC hash, 0, security flags (always 0 here).
#[must_use]
pub fn logon_proof(a_pub: &[u8; 32], m1: &[u8; 20], crc_hash: &[u8; 20]) -> Vec<u8> {
    let mut p = Vec::with_capacity(1 + 32 + 20 + 20 + 2);
    p.push(CMD_AUTH_LOGON_PROOF);
    p.extend_from_slice(a_pub);
    p.extend_from_slice(m1);
    p.extend_from_slice(&crate::crypto::sha1(&[a_pub, crc_hash]));
    p.extend_from_slice(&[0, 0]);
    p
}

/// Proof failures: a wrong password (AzerothCore sends UNKNOWN_ACCOUNT for it), ban or suspension
/// will not fix itself; anything else may.
pub fn check_proof(body: &[u8], expected_m2: &[u8; 20]) -> Result<(), RealmError> {
    let mut r = Reader::new(body);
    let result = AuthResult(r.u8()?);
    if !result.is_success() {
        return Err(match result.0 {
            AuthResult::INCORRECT_PASSWORD
            | AuthResult::UNKNOWN_ACCOUNT
            | AuthResult::BANNED
            | AuthResult::SUSPENDED => RealmError::Refused(result),
            _ => RealmError::Disconnected(result.to_string()),
        });
    }
    if r.take(20)? != expected_m2 {
        return Err(RealmError::Disconnected(
            "Logon proof generated by client and server differ. Something is very wrong!".to_owned(),
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealmEntry {
    pub name: String,
    pub address: String,
    pub id: u8,
}

/// Parses as many realms as the body holds; a truncated tail is dropped.
#[must_use]
pub fn parse_realm_list(body: &[u8], expansion: Expansion) -> Vec<RealmEntry> {
    let mut r = Reader::new(body);
    let mut out = Vec::new();
    let _ = (|| -> Result<(), RealmError> {
        r.take(4)?;
        let count = if expansion == Expansion::Vanilla {
            u16::from(r.u8()?)
        } else {
            r.u16()?
        };
        for _ in 0..count {
            r.take(if expansion == Expansion::Vanilla { 4 } else { 2 })?;
            let flags = r.u8()?;
            let mut name = r.cstring()?;
            let address = r.cstring()?;
            r.take(6)?;
            let id = r.u8()?;
            if expansion == Expansion::Vanilla {
                if flags & 0x04 != 0 {
                    name = strip_build_suffix(&name);
                }
            } else if flags & 0x04 != 0 {
                r.take(5)?;
            }
            out.push(RealmEntry { name, address, id });
        }
        Ok(())
    })();
    out
}

/// Vanilla MaNGOS writes " (1,12,1)" into the name when the build flag is set.
fn strip_build_suffix(name: &str) -> String {
    static BUILD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r" \(\d+,\d+,\d+\)").unwrap_or_else(|_| unreachable!("fixed pattern")));
    BUILD.replace_all(name, "").into_owned()
}

pub fn pick_realm<'a>(list: &'a [RealmEntry], name: &str) -> Result<&'a RealmEntry, RealmError> {
    let found: Vec<&RealmEntry> = list
        .iter()
        .filter(|r| r.name.eq_ignore_ascii_case(name))
        .collect();
    match found.as_slice() {
        [one] => Ok(one),
        [] => Err(RealmError::RealmNotFound(format!(
            "Realm {name} not found! {} possible realms: {}",
            list.len(),
            list.iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))),
        _ => Err(RealmError::Disconnected(
            "Too many realms returned with that name".to_owned(),
        )),
    }
}

/// Some servers put white space in the address and "overflow" the port on purpose.
pub fn split_address(address: &str) -> Result<(String, u16), RealmError> {
    let mut parts = address.split(':').map(str::trim);
    let host = parts.next().unwrap_or_default().to_owned();
    let port: u32 = parts
        .next()
        .and_then(|p| p.parse().ok())
        .ok_or_else(|| RealmError::Disconnected(format!("bad realm address `{address}`")))?;
    Ok((host, u16::try_from(port & 0xFFFF).unwrap_or_default()))
}

/// Logon proof CRC hashes per (build, platform); unknown builds send 20 zero bytes.
#[must_use]
pub fn build_crc_hash(build: u16, platform: Platform) -> [u8; 20] {
    let hex = match (build, platform) {
        (4544, Platform::Windows) => "D7AC290CC2E42F9CC83A9023803A43244359F030",
        (4565, Platform::Windows) => "1AC02CE93E7B82D17E8718758D67F59FB0CA4B5D",
        (4620, Platform::Windows) => "3C77ED95D600F9D4270DA1A291C7F645CA4F2AAC",
        (4695, Platform::Windows) => "37C01291271CBB891D8FEEC15B2F147AA3E40C80",
        (4878, Platform::Windows) => "03DFB3C3F72479F9BCC5EDD8DCA1025E8D11AF0F",
        (5086, Platform::Windows) => "C561B52B3BDDDD176A46433C6D067BA745E6B000",
        (5302, Platform::Windows) => "70DD183CE671E79909E02554E94CBE3F2C338C55",
        (5464, Platform::Windows) => "4DF8A505E4FE8D8333508C0E858465E357178683",
        (5875, Platform::Mac) => "8D173CC381961EEBABF336F5E6675B101BB513E5",
        (5875, Platform::Windows) => "95EDB27C7823B363CBDDAB56A392E7CB73FCCA20",
        (6005, Platform::Windows) => "0697323876569641487928FDC7C9E33B4470C880",
        (6141, Platform::Windows) => "2E5236E566AEA9BFFA0CC041679C2DB52E21C9DC",
        (8606, Platform::Mac) => "D8B0ECFE534BC1131E19BAD1D4C0E813EEE4994F",
        (8606, Platform::Windows) => "319AFAA3F2559682F9FF658BE01456255F456FB1",
        (12340, Platform::Mac) => "B706D13FF2F4018839729461E3F8A0E2B5FDC034",
        (12340, Platform::Windows) => "CDCBBD5188315E6B4D19449D492DBCFAF156A347",
        _ => return [0; 20],
    };
    let mut out = [0u8; 20];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap_or(0);
    }
    out
}
