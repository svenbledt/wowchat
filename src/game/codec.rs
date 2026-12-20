//! World packet framing (GamePacketDecoder*.scala, GamePacketEncoder.scala).

use bytes::{Buf as _, BufMut as _, Bytes, BytesMut};
use tokio_util::codec::{Decoder, Encoder};

use super::opcodes::{self, Op};
use crate::config::Expansion;
use crate::crypto::header::HeaderCrypt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub id: u16,
    pub body: Bytes,
}

enum Pending {
    None,
    /// A decrypted 4-byte header whose first byte flags a fifth (WotLK large header).
    Large([u8; 4]),
    Body(u16, usize),
}

pub struct GameCodec {
    crypt: Box<dyn HeaderCrypt>,
    large_headers: bool,
    pending: Pending,
    expansion: Expansion,
}

impl GameCodec {
    /// `large_headers`: WotLK and later send a 5-byte header for bodies over 0x7FFF bytes.
    #[must_use]
    pub fn new(crypt: Box<dyn HeaderCrypt>, large_headers: bool) -> Self {
        Self {
            crypt,
            large_headers,
            pending: Pending::None,
            expansion: Expansion::Wotlk,
        }
    }

    /// Which opcode table `(Op, body)` items are sent with; WotLK by default.
    #[must_use]
    pub fn with_expansion(mut self, e: Expansion) -> Self {
        self.expansion = e;
        self
    }

    pub fn init_crypt(&mut self, session_key: &[u8]) {
        self.crypt.init(session_key);
    }

    fn body_len(size: usize) -> Result<usize, std::io::Error> {
        size.checked_sub(2)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "packet size below 2"))
    }
}

impl Decoder for GameCodec {
    type Item = Packet;
    type Error = std::io::Error;

    fn decode(&mut self, buf: &mut BytesMut) -> Result<Option<Packet>, Self::Error> {
        loop {
            match self.pending {
                Pending::None => {
                    if buf.len() < 4 {
                        return Ok(None);
                    }
                    let mut h = [buf[0], buf[1], buf[2], buf[3]];
                    buf.advance(4);
                    if !self.crypt.is_init() {
                        let size = usize::from(u16::from_be_bytes([h[0], h[1]]));
                        self.pending = Pending::Body(u16::from_le_bytes([h[2], h[3]]), Self::body_len(size)?);
                        continue;
                    }
                    self.crypt.decrypt(&mut h);
                    self.pending = if self.large_headers && h[0] & 0x80 != 0 {
                        Pending::Large(h)
                    } else {
                        let size = usize::from(u16::from_be_bytes([h[0], h[1]]));
                        Pending::Body(u16::from_le_bytes([h[2], h[3]]), Self::body_len(size)?)
                    };
                }
                Pending::Large(h) => {
                    let Some(&next) = buf.first() else { return Ok(None) };
                    buf.advance(1);
                    let mut n = [next];
                    self.crypt.decrypt(&mut n);
                    let size =
                        (usize::from(h[0] & 0x7F) << 16) | (usize::from(h[1]) << 8) | usize::from(h[2]);
                    self.pending = Pending::Body(u16::from_le_bytes([h[3], n[0]]), Self::body_len(size)?);
                }
                Pending::Body(id, len) => {
                    if buf.len() < len {
                        buf.reserve(len - buf.len());
                        return Ok(None);
                    }
                    self.pending = Pending::None;
                    return Ok(Some(Packet {
                        id,
                        body: buf.split_to(len).freeze(),
                    }));
                }
            }
        }
    }
}

impl Encoder<Packet> for GameCodec {
    type Error = std::io::Error;

    fn encode(&mut self, p: Packet, out: &mut BytesMut) -> Result<(), Self::Error> {
        let plain = opcodes::id(self.expansion, Op::CmsgAuthChallenge) == Some(p.id);
        let header_len = if plain { 4 } else { 6 };
        let size = u16::try_from(p.body.len() + header_len - 2)
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "packet too large"))?;
        let mut header = [0u8; 6];
        header[..2].copy_from_slice(&size.to_be_bytes());
        header[2..4].copy_from_slice(&p.id.to_le_bytes());
        if !plain {
            self.crypt.encrypt(&mut header);
        }
        out.reserve(header_len + p.body.len());
        out.put_slice(&header[..header_len]);
        out.put_slice(&p.body);
        Ok(())
    }
}

/// An opcode this expansion lacks (e.g. Vanilla keep-alive) is not sent.
impl Encoder<(Op, Bytes)> for GameCodec {
    type Error = std::io::Error;

    fn encode(&mut self, (op, body): (Op, Bytes), out: &mut BytesMut) -> Result<(), Self::Error> {
        match opcodes::id(self.expansion, op) {
            Some(id) => self.encode(Packet { id, body }, out),
            None => Ok(()),
        }
    }
}
