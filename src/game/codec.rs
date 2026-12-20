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
    /// Cataclysm deflates packets with one zlib stream for the whole connection.
    inflater: Option<flate2::Decompress>,
}

const COMPRESSED: u16 = 0x8000;
/// A packet that claims to inflate past this is refused instead of allocated.
const MAX_INFLATED: usize = 16 << 20;

impl GameCodec {
    /// `large_headers`: WotLK and later send a 5-byte header for bodies over 0x7FFF bytes.
    #[must_use]
    pub fn new(crypt: Box<dyn HeaderCrypt>, large_headers: bool) -> Self {
        Self {
            crypt,
            large_headers,
            pending: Pending::None,
            expansion: Expansion::Wotlk,
            inflater: None,
        }
    }

    /// Which opcode table `(Op, body)` items are sent with; WotLK by default.
    #[must_use]
    pub fn with_expansion(mut self, e: Expansion) -> Self {
        self.expansion = e;
        if e == Expansion::Cataclysm && self.inflater.is_none() {
            self.inflater = Some(flate2::Decompress::new(true));
        }
        self
    }

    /// GamePacketDecoderCataclysm `decompress`: `id & 0x8000`, then `u32 LE` size and zlib data.
    fn inflate(&mut self, id: u16, body: Bytes) -> Result<Packet, std::io::Error> {
        let Some(z) = self.inflater.as_mut().filter(|_| id & COMPRESSED != 0) else {
            return Ok(Packet { id, body });
        };
        let bad = |what: &str| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("compressed packet: {what}"),
            )
        };
        let (size, data) = body.split_first_chunk::<4>().ok_or_else(|| bad("no size"))?;
        let size = usize::try_from(u32::from_le_bytes(*size)).map_err(|_| bad("size"))?;
        if size > MAX_INFLATED {
            return Err(bad("too large"));
        }
        let mut out = vec![0; size];
        let before = z.total_out();
        z.decompress(data, &mut out, flate2::FlushDecompress::Sync)
            .map_err(|e| bad(&e.to_string()))?;
        if z.total_out() - before != u64::try_from(size).map_err(|_| bad("size"))? {
            return Err(bad("short"));
        }
        Ok(Packet {
            id: id ^ COMPRESSED,
            body: Bytes::from(out),
        })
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
                    let body = buf.split_to(len).freeze();
                    return self.inflate(id, body).map(Some);
                }
            }
        }
    }
}

impl Encoder<Packet> for GameCodec {
    type Error = std::io::Error;

    fn encode(&mut self, p: Packet, out: &mut BytesMut) -> Result<(), Self::Error> {
        let plain = [Op::CmsgAuthChallenge, Op::WowConnection]
            .iter()
            .any(|op| opcodes::id(self.expansion, *op) == Some(p.id));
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
