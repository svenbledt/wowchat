//! Cryptography the WoW protocols need, ported byte for byte from the Scala bot.

pub mod header;
pub mod hwid;
pub mod rc4;
pub mod sha1_randx;
pub mod srp;

use sha1::{Digest as _, Sha1};

pub(crate) fn sha1(parts: &[&[u8]]) -> [u8; 20] {
    let mut md = Sha1::new();
    for part in parts {
        md.update(part);
    }
    md.finalize().into()
}
