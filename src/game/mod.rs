//! World server: framing, auth session, character login, chat, Warden, CoA attestation.

pub mod attestation;
pub mod auth;
pub mod bits;
pub mod chat;
pub mod classes;
mod codec;
pub mod data;
mod events;
pub mod guild;
pub mod opcodes;
pub mod proto;
mod reader;
mod session;
pub mod warden;

pub use codec::{GameCodec, Packet};
pub use events::{ChatMessage, GameCommand, GameEvent};
pub use session::{SessionError, prepare_attestation, run_session, run_session_with};
