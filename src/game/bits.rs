//! MSB-first bit packing of the Cataclysm and MoP packets (GamePacketHandlerCataclysm15595.scala
//! `writeBits`…`flushBits`, common/Packet.scala `readBit`…`readXorByteSeq`).
//!
//! As in Scala, plain bytes go straight to the buffer while bits wait for their byte to fill.

use bytes::{BufMut as _, Bytes, BytesMut};

#[derive(Debug)]
pub struct BitWriter {
    buf: BytesMut,
    /// Bits still free in `acc`, 8 when it is empty.
    free: u8,
    acc: u8,
}

impl Default for BitWriter {
    fn default() -> Self {
        Self {
            buf: BytesMut::new(),
            free: 8,
            acc: 0,
        }
    }
}

impl BitWriter {
    pub fn bit(&mut self, set: bool) {
        self.free -= 1;
        if set {
            self.acc |= 1 << self.free;
        }
        if self.free == 0 {
            self.flush();
        }
    }

    pub fn bits(&mut self, value: u32, count: u8) {
        for i in (0..count).rev() {
            self.bit((value >> i) & 1 != 0);
        }
    }

    pub fn flush(&mut self) {
        if self.free == 8 {
            return;
        }
        self.buf.put_u8(self.acc);
        self.free = 8;
        self.acc = 0;
    }

    /// One bit per listed guid byte: set when that byte is not zero.
    pub fn bit_seq(&mut self, guid: &[u8; 8], order: &[usize]) {
        for &i in order {
            self.bit(guid[i] != 0);
        }
    }

    /// The listed guid bytes that are not zero, each xor 1.
    pub fn xor_byte_seq(&mut self, guid: &[u8; 8], order: &[usize]) {
        for &i in order {
            if guid[i] != 0 {
                self.buf.put_u8(guid[i] ^ 1);
            }
        }
    }

    pub fn u8(&mut self, v: u8) {
        self.buf.put_u8(v);
    }

    pub fn u16_le(&mut self, v: u16) {
        self.buf.put_u16_le(v);
    }

    pub fn u32_le(&mut self, v: u32) {
        self.buf.put_u32_le(v);
    }

    pub fn u32_be(&mut self, v: u32) {
        self.buf.put_u32(v);
    }

    pub fn bytes(&mut self, v: &[u8]) {
        self.buf.put_slice(v);
    }

    /// Flushes a partial bit byte first; Scala callers always flush before sending.
    #[must_use]
    pub fn finish(mut self) -> Bytes {
        self.flush();
        self.buf.freeze()
    }
}

#[derive(Debug)]
pub struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    /// Bits of `acc` already read, 8 when the next bit needs a new byte.
    used: u8,
    acc: u8,
}

impl<'a> BitReader<'a> {
    #[must_use]
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            used: 8,
            acc: 0,
        }
    }

    pub fn bit(&mut self) -> Option<bool> {
        if self.used >= 8 {
            self.acc = self.u8()?;
            self.used = 0;
        }
        let bit = (self.acc >> (7 - self.used)) & 1 != 0;
        self.used += 1;
        Some(bit)
    }

    pub fn bits(&mut self, count: u8) -> Option<u32> {
        let mut v = 0;
        for _ in 0..count {
            v = (v << 1) | u32::from(self.bit()?);
        }
        Some(v)
    }

    /// The next bit starts a new byte.
    pub fn reset(&mut self) {
        self.used = 8;
        self.acc = 0;
    }

    pub fn bit_seq(&mut self, mask: &mut [u8; 8], order: &[usize]) -> Option<()> {
        for &i in order {
            mask[i] = u8::from(self.bit()?);
        }
        Some(())
    }

    /// Each listed mask byte that is set becomes `mask ^ next byte`.
    pub fn xor_byte_seq(&mut self, mask: &mut [u8; 8], order: &[usize]) -> Option<()> {
        for &i in order {
            if mask[i] != 0 {
                mask[i] ^= self.u8()?;
            }
        }
        Some(())
    }

    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let out = self.data.get(self.pos..self.pos.checked_add(n)?)?;
        self.pos += n;
        Some(out)
    }

    pub fn skip(&mut self, n: usize) -> Option<()> {
        self.take(n).map(|_| ())
    }

    pub fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    pub fn u16_le(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn u32_le(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn u32_be(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn u64_le(&mut self) -> Option<u64> {
        let b = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Some(u64::from_le_bytes(a))
    }

    /// `len` bytes as UTF-8, invalid sequences replaced (Scala `Source.fromBytes`).
    pub fn string(&mut self, len: usize) -> Option<String> {
        self.take(len).map(|b| String::from_utf8_lossy(b).into_owned())
    }

    /// Up to the NUL, or to the end when there is none (Packet.scala `readString`).
    pub fn cstring(&mut self) -> String {
        let rest = &self.data[self.pos.min(self.data.len())..];
        let end = rest.iter().position(|&b| b == 0);
        let text = String::from_utf8_lossy(&rest[..end.unwrap_or(rest.len())]).into_owned();
        self.pos += end.map_or(rest.len(), |e| e + 1);
        text
    }

    #[must_use]
    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }
}
