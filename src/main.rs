//! WoWChat: Discord <-> World of Warcraft chat bridge.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter;
use wowchat::bridge::{Action, Bridge};
use wowchat::discord::{DiscordCommand, DiscordEvent};
use wowchat::game::{GameCommand, GameEvent};
use wowchat::{config, discord, game, health, realm, supervisor};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--healthcheck") {
        let fresh = health::is_fresh(
            health::HEARTBEAT_PATH.as_ref(),
            health::MAX_AGE,
            std::time::SystemTime::now(),
        );
        std::process::exit(i32::from(!fresh));
    }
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
    let mut env_file = PathBuf::from(".env");
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--realm-only" => realm_only = true,
            "--env-file" => {
                env_file = args
                    .next()
                    .map(PathBuf::from)
                    .context("--env-file needs a path")?;
            }
            path => file = Some(PathBuf::from(path)),
        }
    }
    let dotenv = match std::fs::read_to_string(&env_file) {
        Ok(text) => {
            tracing::info!("Loaded {}", env_file.display());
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
    let shutdown = CancellationToken::new();
    tokio::spawn(stop_on_signal(shutdown.clone()));
    run(Arc::new(cfg), shutdown).await
}

/// Discord first, then the game once Discord is ready, then the bridge until shutdown.
async fn run(cfg: Arc<config::Config>, shutdown: CancellationToken) -> anyhow::Result<()> {
    let (discord_tx, mut discord_rx) = mpsc::channel(1024);
    let (to_discord, discord_commands) = mpsc::channel(1024);
    let (dir_tx, dir_rx) = watch::channel(None);
    let mut discord = tokio::spawn(discord::run_discord(
        cfg.discord.token.clone(),
        discord_tx,
        discord_commands,
        dir_tx,
        shutdown.clone(),
    ));
    let mut bridge = Bridge::new(Arc::clone(&cfg));

    // Scala logs into WoW only once Discord is up, so nothing from the game is dropped.
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return finish(discord).await,
            event = discord_rx.recv() => match event {
                Some(DiscordEvent::Ready) => {
                    on_ready(&mut bridge, &dir_rx);
                    break;
                }
                Some(_) => {}
                None => return finish(discord).await,
            },
        }
    }

    let (game_tx, mut game_rx) = mpsc::channel(1024);
    let (to_game, game_commands) = mpsc::channel(256);
    let mut game_task = tokio::spawn(supervisor::supervise(
        cfg,
        game_tx,
        game_commands,
        shutdown.clone(),
    ));
    let out = Outboxes {
        discord: to_discord,
        game: to_game,
    };
    let mut discord_result = None;
    let channels = Inboxes {
        game: &mut game_rx,
        discord: &mut discord_rx,
        dir: &dir_rx,
    };
    if channels.relay(&mut bridge, &out, &shutdown).await {
        discord_result = Some((&mut discord).await);
    }
    shutdown.cancel();
    let wait = async {
        let _ = (&mut game_task).await;
        match discord_result {
            Some(r) => r,
            None => (&mut discord).await,
        }
    };
    match tokio::time::timeout(Duration::from_secs(5), wait).await {
        Ok(Ok(result)) => result,
        Ok(Err(e)) => Err(e.into()),
        Err(_) => {
            tracing::warn!("Shutdown took longer than 5 s; exiting anyway");
            Ok(())
        }
    }
}

struct Inboxes<'a> {
    game: &'a mut mpsc::Receiver<GameEvent>,
    discord: &'a mut mpsc::Receiver<DiscordEvent>,
    dir: &'a watch::Receiver<Option<Arc<dyn discord::Directory>>>,
}

impl Inboxes<'_> {
    /// Returns true when the Discord task ended on its own.
    async fn relay(self, bridge: &mut Bridge, out: &Outboxes, shutdown: &CancellationToken) -> bool {
        let (game_rx, discord_rx, dir_rx) = (self.game, self.discord, self.dir);
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                () = shutdown.cancelled() => return false,
                _ = tick.tick() => out.dispatch(bridge.on_tick(std::time::Instant::now())).await,
                event = game_rx.recv() => match event {
                    Some(event) => {
                        log_event(&event);
                        out.dispatch(bridge.on_game(&event)).await;
                    }
                    None => return false,
                },
                event = discord_rx.recv() => match event {
                    Some(DiscordEvent::Ready) => on_ready(bridge, dir_rx),
                    Some(DiscordEvent::Message(m)) => out.dispatch(bridge.on_discord(&m)).await,
                    Some(DiscordEvent::Command(c)) => out.dispatch(bridge.on_command(&c, std::time::Instant::now())).await,
                    Some(DiscordEvent::Disconnected) => tracing::warn!("Disconnected from Discord, reconnecting..."),
                    None => return true,
                },
            }
        }
    }
}

async fn finish(discord: tokio::task::JoinHandle<anyhow::Result<()>>) -> anyhow::Result<()> {
    match tokio::time::timeout(Duration::from_secs(5), discord).await {
        Ok(Ok(result)) => result,
        Ok(Err(e)) => Err(e.into()),
        Err(_) => Ok(()),
    }
}

fn on_ready(bridge: &mut Bridge, dir: &watch::Receiver<Option<Arc<dyn discord::Directory>>>) {
    let Some(dir) = dir.borrow().clone() else { return };
    for value in bridge.on_ready(dir) {
        tracing::warn!("Configured channel {value} matches no Discord text channel");
    }
}

struct Outboxes {
    discord: mpsc::Sender<DiscordCommand>,
    game: mpsc::Sender<GameCommand>,
}

impl Outboxes {
    async fn dispatch(&self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Discord(c) => {
                    let _ = self.discord.send(c).await;
                }
                Action::Game(c) => {
                    let _ = self.game.send(c).await;
                }
            }
        }
    }
}

fn log_event(event: &GameEvent) {
    match event {
        GameEvent::Connected { realm } => tracing::info!("connected to {realm}"),
        GameEvent::InWorld { character } => tracing::info!("in world as {character}"),
        GameEvent::Disconnected { reason } => tracing::info!("disconnected: {reason}"),
        GameEvent::LoginRefused { reason } => tracing::info!("login refused: {reason}"),
        GameEvent::Chat(m) => {
            tracing::debug!("[{}] {}: {}", m.tp, m.sender.as_deref().unwrap_or("-"), m.text);
        }
        GameEvent::Guild(g) => tracing::debug!("guild roster: {} members", g.members.len()),
        GameEvent::GuildEvent { kind, strings } => tracing::debug!("guild event {kind:?}: {strings:?}"),
        GameEvent::Achievement { name, id } => tracing::debug!("achievement {id} by {name}"),
        GameEvent::WhoResult(r) => tracing::debug!("who: {} results", r.len()),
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
