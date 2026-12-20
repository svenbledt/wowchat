//! WoWChat: Discord <-> World of Warcraft chat bridge.

use std::path::PathBuf;

use anyhow::Context as _;
use tracing_subscriber::EnvFilter;
use wowchat::{config, realm};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();
    tracing::info!("Running WoWChat {}", env!("CARGO_PKG_VERSION"));

    let mut realm_only = false;
    let mut file = None;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--realm-only" => realm_only = true,
            path => file = Some(PathBuf::from(path)),
        }
    }
    if dotenvy::dotenv().is_ok() {
        tracing::info!("Loaded .env");
    }
    let cfg = config::load(file.as_deref(), &|k| std::env::var(k).ok()).context("configuration")?;

    if realm_only {
        let session = realm::login(&cfg).await?;
        tracing::info!(
            "realm ok: {} {}:{}",
            session.realm_name,
            session.host,
            session.port
        );
    }
    Ok(())
}
