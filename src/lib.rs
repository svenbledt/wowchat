//! Library crate behind the `wowchat` binary, so integration tests can reach every module.

pub mod bridge;
pub mod config;
pub mod crypto;
pub mod discord;
pub mod game;
pub mod health;
pub mod realm;
pub mod supervisor;
