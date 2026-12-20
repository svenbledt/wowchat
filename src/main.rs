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
    let dotenv = match std::fs::read_to_string(".env") {
        Ok(text) => {
            tracing::info!("Loaded .env");
            config::parse_env_file(&text)
        }
        Err(_) => Vec::new(),
    };
    let lookup = |k: &str| {
        std::env::var(k)
            .ok()
            .or_else(|| dotenv.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()))
    };
    let cfg = config::load(file.as_deref(), &lookup).context("configuration")?;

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
