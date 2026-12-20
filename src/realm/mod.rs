//! Realm (logon) server: SRP6 login and realm list, ending in a `RealmSession` for the world server.

mod codec;
pub mod packets;
mod session;

pub use codec::RealmCodec;
pub use packets::logon_challenge;
pub use session::{RealmSession, login};

use packets::AuthResult;

#[derive(Debug, thiserror::Error)]
pub enum RealmError {
    /// The server refused the login in a way a retry rarely fixes.
    #[error("{0}")]
    Refused(AuthResult),
    /// The account or server needs something this bridge cannot do.
    #[error("{0}")]
    Unsupported(String),
    #[error("{0}")]
    Disconnected(String),
    #[error("{0}")]
    RealmNotFound(String),
}

impl From<std::io::Error> for RealmError {
    fn from(e: std::io::Error) -> Self {
        Self::Disconnected(format!("Realm connection failed: {e}"))
    }
}
