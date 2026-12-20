//! WoWChat: Discord <-> World of Warcraft chat bridge.

use tracing_subscriber::EnvFilter;

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();
    tracing::info!("Running WoWChat {}", env!("CARGO_PKG_VERSION"));
    Ok(())
}
