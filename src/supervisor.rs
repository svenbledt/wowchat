//! Reconnect loop (WoWChat.scala `gameConnectionController`): realm login, game session, retry.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::{error, info};

use crate::config::Config;
use crate::game::{GameCommand, GameEvent, SessionError, run_session_with};
use crate::health::{HEARTBEAT_PATH, Heartbeat};
use crate::realm::{self, RealmError};

#[derive(Debug, Default)]
pub struct Backoff {
    refusals: u32,
}

impl Backoff {
    #[must_use]
    pub fn on_disconnect(&mut self) -> Duration {
        Duration::from_secs(10)
    }

    /// A refused login retries slowly: staying up spares the Discord token (see WoWChat.scala).
    pub fn on_refused(&mut self) -> Duration {
        self.refusals += 1;
        Duration::from_secs((60u64 << (self.refusals - 1).min(5)).min(1800))
    }

    pub fn on_connected(&mut self) {
        self.refusals = 0;
    }
}

pub async fn supervise(
    cfg: Arc<Config>,
    events: mpsc::Sender<GameEvent>,
    mut commands: mpsc::Receiver<GameCommand>,
    shutdown: CancellationToken,
) {
    let mut backoff = Backoff::default();
    let mut heartbeat = Heartbeat::new(HEARTBEAT_PATH.into());
    while !shutdown.is_cancelled() {
        let delay = match tokio::select! {
            () = shutdown.cancelled() => return,
            r = realm::login(&cfg) => r,
        } {
            Ok(session) => {
                let (inner_tx, mut inner_rx) = mpsc::channel(256);
                let run = run_session_with(
                    cfg.clone(),
                    session,
                    inner_tx,
                    &mut commands,
                    &shutdown,
                    &mut heartbeat,
                );
                tokio::pin!(run);
                let result = loop {
                    tokio::select! {
                        r = &mut run => break r,
                        Some(e) = inner_rx.recv() => {
                            if matches!(e, GameEvent::InWorld { .. }) {
                                backoff.on_connected();
                            }
                            let _ = events.send(e).await;
                        }
                    }
                };
                while let Ok(e) = inner_rx.try_recv() {
                    let _ = events.send(e).await;
                }
                match result {
                    Ok(()) => return,
                    Err(SessionError::Refused(reason)) => refused(&events, &mut backoff, reason).await,
                    Err(SessionError::Disconnected(reason)) => {
                        disconnected(&events, &mut backoff, reason).await
                    }
                }
            }
            Err(e @ (RealmError::Refused(_) | RealmError::Unsupported(_))) => {
                refused(&events, &mut backoff, e.to_string()).await
            }
            Err(e @ (RealmError::Disconnected(_) | RealmError::RealmNotFound(_))) => {
                disconnected(&events, &mut backoff, e.to_string()).await
            }
        };
        tokio::select! {
            () = shutdown.cancelled() => return,
            () = tokio::time::sleep(delay) => {}
        }
    }
}

async fn refused(events: &mpsc::Sender<GameEvent>, backoff: &mut Backoff, reason: String) -> Duration {
    let delay = backoff.on_refused();
    error!(
        "{reason}. The server refused the login for a reason a retry rarely fixes. Trying again in {} seconds...",
        delay.as_secs()
    );
    let _ = events.send(GameEvent::LoginRefused { reason }).await;
    delay
}

async fn disconnected(events: &mpsc::Sender<GameEvent>, backoff: &mut Backoff, reason: String) -> Duration {
    let delay = backoff.on_disconnect();
    info!("{reason} Reconnecting in {} seconds...", delay.as_secs());
    let _ = events.send(GameEvent::Disconnected { reason }).await;
    delay
}
