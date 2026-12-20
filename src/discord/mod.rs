//! Discord gateway and REST: one shard, a small cache, commands executed one at a time.

pub mod directory;
pub mod incoming;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use anyhow::bail;
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};
use twilight_cache_inmemory::{InMemoryCache, ResourceType};
use twilight_gateway::{
    CloseFrame, Event, EventTypeFlags, Intents, MessageSender, Shard, ShardId, StreamExt as _,
};
use twilight_http::Client;
use twilight_model::gateway::CloseCode;
use twilight_model::gateway::payload::outgoing::UpdatePresence;
use twilight_model::gateway::presence::{Activity, ActivityType, Status};
use twilight_model::id::Id;

pub use self::incoming::IncomingMessage;

/// Discord.scala `onShutdown`, word for word.
const INTENTS_MESSAGE: &str = "Per new Discord rules, you must check the PRESENCE INTENT, SERVER MEMBERS INTENT, and MESSAGE CONTENT INTENT boxes under \"Privileged Gateway Intents\" for this bot in the developer portal. You can find more info at https://discord.com/developers/docs/topics/gateway#privileged-intents";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscordEvent {
    Ready,
    Message(IncomingMessage),
    Disconnected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscordCommand {
    Post {
        channel_id: u64,
        text: String,
    },
    Relay {
        channel_id: u64,
        username: String,
        avatar_url: Option<String>,
        text: String,
        fallback_text: String,
    },
    Presence(String),
}

/// (name, id) pairs.
pub type Names = Vec<(String, u64)>;

pub trait Directory: Send + Sync {
    fn text_channels(&self) -> Vec<(u64, String)>;
    /// Display names and usernames of the members who can view the channel, without the bot.
    fn channel_members(&self, channel_id: u64) -> (Names, Names);
    /// Without `@everyone`.
    fn roles(&self) -> Names;
    fn emoji(&self, lower_name: &str) -> Option<(u64, bool)>;
    fn bot_avatar_url(&self) -> Option<String>;
}

/// Runs until shutdown; returns `Err` when Discord refuses the token or the intents.
pub async fn run_discord(
    token: String,
    events: mpsc::Sender<DiscordEvent>,
    commands: mpsc::Receiver<DiscordCommand>,
    directory: watch::Sender<Option<Arc<dyn Directory>>>,
    shutdown: CancellationToken,
) -> anyhow::Result<()> {
    let intents = Intents::GUILDS
        | Intents::GUILD_MEMBERS
        | Intents::GUILD_MESSAGES
        | Intents::MESSAGE_CONTENT
        | Intents::GUILD_EMOJIS_AND_STICKERS;
    let mut shard = Shard::new(ShardId::ONE, token.clone(), intents);
    let http = Arc::new(Client::new(token));
    let cache = Arc::new(
        InMemoryCache::builder()
            .resource_types(
                ResourceType::GUILD
                    | ResourceType::CHANNEL
                    | ResourceType::MEMBER
                    | ResourceType::ROLE
                    | ResourceType::EMOJI
                    | ResourceType::USER
                    | ResourceType::USER_CURRENT,
            )
            .build(),
    );
    let worker = tokio::spawn(run_commands(Arc::clone(&http), shard.sender(), commands));
    let result = run_shard(&mut shard, &cache, &events, &directory, &shutdown).await;
    worker.abort();
    result
}

async fn run_shard(
    shard: &mut Shard,
    cache: &Arc<InMemoryCache>,
    events: &mpsc::Sender<DiscordEvent>,
    directory: &watch::Sender<Option<Arc<dyn Directory>>>,
    shutdown: &CancellationToken,
) -> anyhow::Result<()> {
    let own_webhooks = HashSet::new();
    let mut self_id = 0;
    let mut pending = HashSet::new();
    let mut ready = false;
    loop {
        let item = tokio::select! {
            () = shutdown.cancelled() => {
                close(shard).await;
                return Ok(());
            }
            item = shard.next_event(EventTypeFlags::all()) => item,
        };
        let event = match item {
            None => bail!("Discord connection closed for good"),
            Some(Err(e)) => {
                warn!("Discord gateway error: {e}");
                continue;
            }
            Some(Ok(event)) => event,
        };
        cache.update(&event);
        match event {
            Event::Ready(r) => {
                info!("Connected to Discord as {}", r.user.name);
                self_id = r.user.id.get();
                pending = r.guilds.iter().map(|g| g.id).collect();
                ready = false;
            }
            Event::GuildCreate(g) => {
                pending.remove(&g.id());
            }
            Event::MessageCreate(m) if ready => {
                let dir = directory.borrow().clone();
                if let Some(dir) = dir
                    && let Some(msg) = incoming::to_incoming(&m, self_id, &own_webhooks, dir.as_ref())
                {
                    let _ = events.send(DiscordEvent::Message(msg)).await;
                }
            }
            Event::GatewayClose(frame) => {
                match frame.map(|f| CloseCode::try_from(f.code)) {
                    Some(Ok(CloseCode::AuthenticationFailed)) => {
                        error!("Discord token is invalid");
                        bail!("Discord token is invalid");
                    }
                    Some(Ok(CloseCode::DisallowedIntents)) => {
                        error!("{INTENTS_MESSAGE}");
                        bail!("Discord refused the privileged intents");
                    }
                    _ => {}
                }
                ready = false;
                let _ = events.send(DiscordEvent::Disconnected).await;
            }
            _ => {}
        }
        if !ready && self_id != 0 && pending.is_empty() {
            ready = true;
            let dir: Arc<dyn Directory> =
                Arc::new(directory::CacheDirectory::new(Arc::clone(cache), self_id));
            directory.send_replace(Some(dir));
            let _ = events.send(DiscordEvent::Ready).await;
        }
    }
}

/// Sends a normal close frame so the bot shows offline at once, then waits briefly for the echo.
async fn close(shard: &mut Shard) {
    shard.close(CloseFrame::NORMAL);
    let drain = async {
        while let Some(item) = shard.next_event(EventTypeFlags::all()).await {
            if matches!(item, Ok(Event::GatewayClose(_))) {
                break;
            }
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(3), drain).await;
}

async fn run_commands(
    http: Arc<Client>,
    sender: MessageSender,
    mut commands: mpsc::Receiver<DiscordCommand>,
) {
    while let Some(command) = commands.recv().await {
        match command {
            DiscordCommand::Post { channel_id, text }
            | DiscordCommand::Relay {
                channel_id,
                fallback_text: text,
                ..
            } => post(&http, channel_id, &text).await,
            DiscordCommand::Presence(text) => set_presence(&sender, text),
        }
    }
}

async fn post(http: &Client, channel_id: u64, text: &str) {
    let Some(channel) = Id::new_checked(channel_id) else {
        return;
    };
    for part in crate::bridge::text::split_for_discord(text) {
        if let Err(e) = http.create_message(channel).content(&part).await {
            error!("Discord post to {channel_id} failed: {e}: {part}");
        }
    }
}

fn set_presence(sender: &MessageSender, text: String) {
    let activity = Activity {
        application_id: None,
        assets: None,
        buttons: Vec::new(),
        created_at: None,
        details: None,
        details_url: None,
        emoji: None,
        flags: None,
        id: None,
        instance: None,
        kind: ActivityType::Custom,
        name: "Custom Status".to_owned(),
        party: None,
        secrets: None,
        state: Some(text),
        state_url: None,
        timestamps: None,
        url: None,
        status_display_type: None,
    };
    match UpdatePresence::new(vec![activity], false, None, Status::Online) {
        Ok(presence) => {
            if let Err(e) = sender.command(&presence) {
                warn!("Discord presence update failed: {e}");
            }
        }
        Err(e) => warn!("Discord presence is invalid: {e}"),
    }
}
