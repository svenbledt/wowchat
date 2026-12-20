//! Warden answers (warden/WardenHandler.scala): the module is acknowledged, never run.

use md5::{Digest as _, Md5};
use sha2::Sha256;

use super::reader::Reader;
use crate::crypto::{rc4::Rc4, sha1, sha1_randx::Sha1Randx};

pub const SMSG_MODULE_USE: u8 = 0x00;
pub const SMSG_MODULE_CACHE: u8 = 0x01;
pub const SMSG_CHEAT_CHECKS_REQUEST: u8 = 0x02;
pub const SMSG_HASH_REQUEST: u8 = 0x05;
const CMSG_MODULE_OK: u8 = 0x01;
const CMSG_CHEAT_CHECKS_RESULT: u8 = 0x02;
const CMSG_HASH_RESULT: u8 = 0x04;

/// One Warden variant per expansion family.
pub trait WardenHandler: Send + Sync {
    /// The decrypted message id and the encrypted reply, if one is due.
    fn handle(&mut self, encrypted: &[u8]) -> (u8, Option<Vec<u8>>);
}

pub struct Warden {
    client: Rc4,
    server: Rc4,
    module_length: usize,
    module_received: usize,
    mop: bool,
}

impl Warden {
    #[must_use]
    pub fn new(session_key: &[u8]) -> Self {
        let mut randx = Sha1Randx::new(session_key);
        let client = Rc4::new(&randx.generate(16));
        let server = Rc4::new(&randx.generate(16));
        Self {
            client,
            server,
            module_length: 0,
            module_received: 0,
            mop: false,
        }
    }

    /// The decrypted message id and the encrypted reply, if one is due.
    pub fn handle(&mut self, encrypted: &[u8]) -> (u8, Option<Vec<u8>>) {
        let encrypted = if self.mop {
            let Some((len, rest)) = encrypted.split_first_chunk::<4>() else {
                return (0xFF, None);
            };
            let len = usize::try_from(u32::from_le_bytes(*len)).unwrap_or(usize::MAX);
            &rest[..len.min(rest.len())]
        } else {
            encrypted
        };
        let mut data = encrypted.to_vec();
        self.server.apply(&mut data);
        let Some((&id, rest)) = data.split_first() else {
            return (0xFF, None);
        };
        let reply = match id {
            SMSG_MODULE_USE => self.module_use(rest),
            SMSG_MODULE_CACHE => self.module_cache(rest),
            SMSG_CHEAT_CHECKS_REQUEST => self.cheat_checks(rest),
            SMSG_HASH_REQUEST => self.hash_request(rest),
            _ => None,
        };
        (id, reply)
    }

    /// MoP prefixes every reply with its length (WardenHandlerMoP18414 `formResponse`).
    fn encrypt(&mut self, mut out: Vec<u8>) -> Vec<u8> {
        self.client.apply(&mut out);
        if !self.mop {
            return out;
        }
        let mut framed = u32::try_from(out.len())
            .unwrap_or(u32::MAX)
            .to_le_bytes()
            .to_vec();
        framed.extend_from_slice(&out);
        framed
    }

    fn module_use(&mut self, rest: &[u8]) -> Option<Vec<u8>> {
        let mut r = Reader::new(rest);
        r.skip(if self.mop { 32 } else { 16 } + 16)?;
        self.module_length = usize::try_from(r.u32()?).ok()?;
        self.module_received = 0;
        Some(self.encrypt(vec![CMSG_MODULE_OK]))
    }

    fn module_cache(&mut self, rest: &[u8]) -> Option<Vec<u8>> {
        let mut r = Reader::new(rest);
        let b = r.take(2)?;
        let len = usize::from(u16::from_le_bytes([b[0], b[1]]));
        r.skip(len)?;
        self.module_received += len;
        (self.module_received >= self.module_length).then(|| self.encrypt(vec![CMSG_MODULE_OK]))
    }

    fn cheat_checks(&mut self, rest: &[u8]) -> Option<Vec<u8>> {
        let mut r = Reader::new(rest);
        let len = usize::from(r.u8()?);
        let raw = r.take(len)?;
        let key = &raw[..raw.iter().position(|b| *b == 0).unwrap_or(raw.len())];
        let mut out = vec![CMSG_CHEAT_CHECKS_RESULT];
        if self.mop {
            out.extend_from_slice(&sha1(&[key]));
            out.extend_from_slice(&Sha256::digest(key));
        } else {
            out.extend_from_slice(&sha1(&[key, &0xFEED_FACEu32.to_le_bytes()]));
            out.extend_from_slice(&Md5::digest(key));
        }
        Some(self.encrypt(out))
    }

    fn hash_request(&mut self, rest: &[u8]) -> Option<Vec<u8>> {
        let mut r = Reader::new(rest);
        let mut c = [r.u32()?, r.u32()?, r.u32()?, r.u32()?];
        let mut s = [c[0], 0, 0, 0];
        c[0] ^= 0xDEAD_BEEF;
        let (s1, s2) = (c[1], c[2]);
        c[1] = c[1].wrapping_sub(0x3501_4542);
        c[2] = c[2].wrapping_add(0x0531_3F22);
        c[3] = c[3].wrapping_mul(0x1337_F00D);
        s[1] = s1.wrapping_sub(0x6A02_8A84);
        s[2] = s2.wrapping_add(0x0A62_7E44);
        s[3] = 0x1337_F00Du32.wrapping_mul(c[3]);
        let le = |k: [u32; 4]| k.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        let (client_key, server_key) = (le(c), le(s));
        let mut out = vec![CMSG_HASH_RESULT];
        out.extend_from_slice(&sha1(&[&client_key]));
        let reply = self.encrypt(out);
        self.client = Rc4::new(&client_key);
        self.server = Rc4::new(&server_key);
        Some(reply)
    }
}

impl WardenHandler for Warden {
    fn handle(&mut self, encrypted: &[u8]) -> (u8, Option<Vec<u8>>) {
        Warden::handle(self, encrypted)
    }
}

/// MoP (WardenHandlerMoP18414.scala): 32-byte module names, length-prefixed packets, SHA-256 digest.
pub struct MopWarden(Warden);

impl MopWarden {
    #[must_use]
    pub fn new(session_key: &[u8]) -> Self {
        let mut w = Warden::new(session_key);
        w.mop = true;
        Self(w)
    }
}

impl WardenHandler for MopWarden {
    fn handle(&mut self, encrypted: &[u8]) -> (u8, Option<Vec<u8>>) {
        self.0.handle(encrypted)
    }
}
