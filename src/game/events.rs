//! What the game session reports to the rest of the bridge, and what it accepts from it.

use std::sync::Arc;

use super::guild::{GuildEventKind, GuildSnapshot, WhoEntry};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub tp: u8,
    pub lang: i32,
    pub sender_guid: u64,
    /// Filled once the name is known; messages wait in the name queue until then.
    pub sender: Option<String>,
    pub sender_class: Option<u8>,
    pub channel: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum GameEvent {
    Connected {
        realm: String,
    },
    InWorld {
        character: String,
    },
    Chat(ChatMessage),
    /// After every roster answer.
    Guild(Arc<GuildSnapshot>),
    /// Already checked: not blank and not the bot's own.
    GuildEvent {
        kind: GuildEventKind,
        strings: Vec<String>,
    },
    Achievement {
        name: String,
        id: u32,
    },
    WhoResult(Vec<WhoEntry>),
    Disconnected {
        reason: String,
    },
    /// The realm or world server refused the login for a reason a quick retry rarely fixes.
    LoginRefused {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameCommand {
    SendChat {
        tp: u8,
        text: String,
        target: Option<String>,
    },
    /// Look a player up; answered by `GameEvent::WhoResult`.
    Who {
        name: String,
    },
    Logout,
}
