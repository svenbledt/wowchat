//! World server: framing, auth session, CoA client attestation.

pub mod attestation;
pub mod auth;
mod codec;
pub mod opcodes;

pub use codec::{GameCodec, Packet};
