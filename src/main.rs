//! WoWChat: Discord <-> World of Warcraft chat bridge.

use std::path::PathBuf;

use anyhow::Context as _;
use std::sync::Arc;
use tracing_subscriber::EnvFilter;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use wowchat::game::{GameEvent, chat};
use wowchat::{config, game, realm, supervisor};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();
    // twilight's TLS needs one process-wide provider; ring keeps the musl build free of cmake.
    #[expect(
        deprecated,
        reason = "ring lacks post-quantum key exchange; aws-lc needs cmake on musl"
    )]
    let _ = rustls::crypto::ring::default_provider().install_default();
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
        return Ok(());
    }

    if cfg.wow.coa {
        let _ = game::prepare_attestation(&cfg);
    }
    let cfg = Arc::new(cfg);
    let (events_tx, mut events_rx) = mpsc::channel(1024);
    let (_commands_tx, commands_rx) = mpsc::channel(256);
    let shutdown = CancellationToken::new();
    tokio::spawn(stop_on_signal(shutdown.clone()));
    tokio::spawn(async move {
        while let Some(event) = events_rx.recv().await {
            log_event(&event);
        }
    });
    supervisor::supervise(cfg, events_tx, commands_rx, shutdown).await;
    Ok(())
}

fn log_event(event: &GameEvent) {
    match event {
        GameEvent::Connected { realm } => tracing::info!("connected to {realm}"),
        GameEvent::InWorld { character } => tracing::info!("in world as {character}"),
        GameEvent::Disconnected { reason } => tracing::info!("disconnected: {reason}"),
        GameEvent::LoginRefused { reason } => tracing::info!("login refused: {reason}"),
        GameEvent::Chat(m) => tracing::info!(
            "[{}] {}: {}",
            m.channel.as_deref().unwrap_or(chat_name(m.tp)),
            m.sender.as_deref().unwrap_or("-"),
            m.text
        ),
    }
}

fn chat_name(tp: u8) -> &'static str {
    match tp {
        chat::tp::SYSTEM => "system",
        chat::tp::SAY => "say",
        chat::tp::GUILD => "guild",
        chat::tp::OFFICER => "officer",
        chat::tp::YELL => "yell",
        chat::tp::WHISPER => "whisper",
        chat::tp::EMOTE | chat::tp::TEXT_EMOTE => "emote",
        _ => "chat",
    }
}

/// Ctrl-C everywhere, SIGTERM on Unix (what `docker stop` sends).
async fn stop_on_signal(shutdown: CancellationToken) {
    #[cfg(unix)]
    {
        let mut term = match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(s) => s,
            Err(e) => {
                tracing::error!("cannot listen for SIGTERM: {e}");
                let _ = tokio::signal::ctrl_c().await;
                shutdown.cancel();
                return;
            }
        };
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("Shutting down, logging out...");
    shutdown.cancel();
}
