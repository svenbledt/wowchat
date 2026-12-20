//! Realm packet framing (RealmPacketDecoder.scala): the length depends on the opcode and result.

use bytes::{Buf as _, BytesMut};
use tokio_util::codec::Decoder;

use super::RealmError;
use super::packets::{AuthResult, CMD_AUTH_LOGON_CHALLENGE, CMD_AUTH_LOGON_PROOF, CMD_REALM_LIST};
use crate::config::Expansion;

pub struct RealmCodec {
    expansion: Expansion,
}

impl RealmCodec {
    #[must_use]
    pub fn new(expansion: Expansion) -> Self {
        Self { expansion }
    }

    /// Opcode byte plus body length, once enough of the packet is buffered to know it.
    fn frame_len(&self, buf: &[u8]) -> Result<Option<(usize, usize)>, RealmError> {
        let Some(&id) = buf.first() else { return Ok(None) };
        match id {
            CMD_AUTH_LOGON_CHALLENGE => {
                let Some(&result) = buf.get(2) else {
                    return Ok(None);
                };
                if !AuthResult(result).is_success() {
                    return Ok(Some((1, 2)));
                }
                let Some(&flags) = buf.get(1 + 117) else {
                    return Ok(None);
                };
                let extra = [(0x01, 20), (0x02, 12), (0x04, 1)]
                    .iter()
                    .filter(|(bit, _)| flags & bit != 0)
                    .map(|(_, n)| n)
                    .sum::<usize>();
                Ok(Some((1, 118 + extra)))
            }
            CMD_AUTH_LOGON_PROOF => {
                let Some(&result) = buf.get(1) else {
                    return Ok(None);
                };
                let len = if AuthResult(result).is_success() {
                    if self.expansion == Expansion::Vanilla {
                        25
                    } else {
                        31
                    }
                } else if buf.len() == 2 {
                    1
                } else {
                    3
                };
                Ok(Some((1, len)))
            }
            CMD_REALM_LIST => {
                let Some(len) = buf.get(1..3) else { return Ok(None) };
                Ok(Some((3, usize::from(u16::from_le_bytes([len[0], len[1]])))))
            }
            other => Err(RealmError::Disconnected(format!(
                "unknown realm packet {other:02X}"
            ))),
        }
    }
}

impl Decoder for RealmCodec {
    type Item = (u8, BytesMut);
    type Error = RealmError;

    fn decode(&mut self, buf: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        let Some((header, len)) = self.frame_len(buf)? else {
            return Ok(None);
        };
        if buf.len() < header + len {
            buf.reserve(header + len - buf.len());
            return Ok(None);
        }
        let id = buf[0];
        buf.advance(header);
        Ok(Some((id, buf.split_to(len))))
    }
}
