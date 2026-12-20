//! World server packet header encryption, one implementation per protocol generation.

use hmac::{Hmac, KeyInit as _, Mac as _};
use sha1::Sha1;

use super::rc4::Rc4;

pub trait HeaderCrypt: Send {
    fn init(&mut self, session_key: &[u8]);
    fn encrypt(&mut self, data: &mut [u8]);
    fn decrypt(&mut self, data: &mut [u8]);
    fn is_init(&self) -> bool;
}

fn hmac_sha1(seed: &[u8], data: &[u8]) -> [u8; 20] {
    let mut mac =
        <Hmac<Sha1>>::new_from_slice(seed).unwrap_or_else(|_| unreachable!("HMAC takes any key length"));
    mac.update(data);
    mac.finalize().into_bytes().into()
}

/// Vanilla: a rolling XOR with the session key.
#[derive(Default)]
pub struct BasicCrypt {
    key: Vec<u8>,
    send_i: usize,
    send_j: u8,
    recv_i: usize,
    recv_j: u8,
}

impl HeaderCrypt for BasicCrypt {
    fn init(&mut self, session_key: &[u8]) {
        *self = Self {
            key: session_key.to_vec(),
            ..Self::default()
        };
    }

    fn encrypt(&mut self, data: &mut [u8]) {
        if self.key.is_empty() {
            return;
        }
        for byte in data {
            self.send_i %= self.key.len();
            let x = (*byte ^ self.key[self.send_i]).wrapping_add(self.send_j);
            self.send_i += 1;
            *byte = x;
            self.send_j = x;
        }
    }

    fn decrypt(&mut self, data: &mut [u8]) {
        if self.key.is_empty() {
            return;
        }
        for byte in data {
            self.recv_i %= self.key.len();
            let x = byte.wrapping_sub(self.recv_j) ^ self.key[self.recv_i];
            self.recv_i += 1;
            self.recv_j = *byte;
            *byte = x;
        }
    }

    fn is_init(&self) -> bool {
        !self.key.is_empty()
    }
}

/// TBC: the Vanilla scheme keyed with HMAC-SHA1 of the session key.
#[derive(Default)]
pub struct TbcCrypt(BasicCrypt);

const TBC_SEED: [u8; 16] = [
    0x38, 0xA7, 0x83, 0x15, 0xF8, 0x92, 0x25, 0x30, 0x71, 0x98, 0x67, 0xB1, 0x8C, 0x04, 0xE2, 0xAA,
];

impl HeaderCrypt for TbcCrypt {
    fn init(&mut self, session_key: &[u8]) {
        self.0.init(&hmac_sha1(&TBC_SEED, session_key));
    }

    fn encrypt(&mut self, data: &mut [u8]) {
        self.0.encrypt(data);
    }

    fn decrypt(&mut self, data: &mut [u8]) {
        self.0.decrypt(data);
    }

    fn is_init(&self) -> bool {
        self.0.is_init()
    }
}

const WOTLK_SERVER_SEED: [u8; 16] = [
    0xCC, 0x98, 0xAE, 0x04, 0xE8, 0x97, 0xEA, 0xCA, 0x12, 0xDD, 0xC0, 0x93, 0x42, 0x91, 0x53, 0x57,
];
const WOTLK_CLIENT_SEED: [u8; 16] = [
    0xC2, 0xB3, 0x72, 0x3C, 0xC6, 0xAE, 0xD9, 0xB5, 0x34, 0x3C, 0x53, 0xEE, 0x2F, 0x43, 0x67, 0xCE,
];

/// WotLK: RC4 per direction, keyed with HMAC-SHA1 of the session key, first 1024 bytes dropped.
#[derive(Default)]
pub struct WotlkCrypt {
    server: Option<Rc4>,
    client: Option<Rc4>,
}

fn dropped_rc4(seed: &[u8], session_key: &[u8]) -> Rc4 {
    let mut rc4 = Rc4::new(&hmac_sha1(seed, session_key));
    rc4.apply(&mut [0u8; 1024]);
    rc4
}

impl WotlkCrypt {
    fn init_with(&mut self, server_seed: &[u8], client_seed: &[u8], session_key: &[u8]) {
        self.server = Some(dropped_rc4(server_seed, session_key));
        self.client = Some(dropped_rc4(client_seed, session_key));
    }
}

impl HeaderCrypt for WotlkCrypt {
    fn init(&mut self, session_key: &[u8]) {
        self.init_with(&WOTLK_SERVER_SEED, &WOTLK_CLIENT_SEED, session_key);
    }

    fn encrypt(&mut self, data: &mut [u8]) {
        if let Some(rc4) = &mut self.client {
            rc4.apply(data);
        }
    }

    fn decrypt(&mut self, data: &mut [u8]) {
        if let Some(rc4) = &mut self.server {
            rc4.apply(data);
        }
    }

    fn is_init(&self) -> bool {
        self.server.is_some()
    }
}

const MOP_SERVER_SEED: [u8; 16] = [
    0x08, 0xF1, 0x95, 0x9F, 0x47, 0xE5, 0xD2, 0xDB, 0xA1, 0x3D, 0x77, 0x8F, 0x3F, 0x3E, 0xE7, 0x00,
];
const MOP_CLIENT_SEED: [u8; 16] = [
    0x40, 0xAA, 0xD3, 0x92, 0x26, 0x71, 0x43, 0x47, 0x3A, 0x31, 0x08, 0xA6, 0xE7, 0xDC, 0x98, 0x2A,
];

/// MoP (GameHeaderCryptMoP.scala): the WotLK scheme with its own HMAC seeds.
#[derive(Default)]
pub struct MopCrypt(WotlkCrypt);

impl HeaderCrypt for MopCrypt {
    fn init(&mut self, session_key: &[u8]) {
        self.0.init_with(&MOP_SERVER_SEED, &MOP_CLIENT_SEED, session_key);
    }

    fn encrypt(&mut self, data: &mut [u8]) {
        self.0.encrypt(data);
    }

    fn decrypt(&mut self, data: &mut [u8]) {
        self.0.decrypt(data);
    }

    fn is_init(&self) -> bool {
        self.0.is_init()
    }
}

/// The server-to-client RC4 stream as the server sets it up; tests use it to play the server.
#[must_use]
pub fn server_stream(session_key: &[u8]) -> Rc4 {
    dropped_rc4(&WOTLK_SERVER_SEED, session_key)
}
