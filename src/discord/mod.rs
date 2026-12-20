//! Discord gateway and REST: one shard, a small cache, commands executed one at a time.

pub mod cards;
pub mod commands;
pub mod directory;
pub mod gate;
pub mod incoming;
pub mod send;
pub mod webhooks;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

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
use twilight_model::gateway::payload::outgoing::{RequestGuildMembers, UpdatePresence};
use twilight_model::gateway::presence::{Activity, ActivityType, Status};

pub use self::incoming::IncomingMessage;
use self::webhooks::{RelayOutcome, WebhookPool};

/// Discord.scala `onShutdown`, word for word.
const INTENTS_MESSAGE: &str = "Per new Discord rules, you must check the PRESENCE INTENT, SERVER MEMBERS INTENT, and MESSAGE CONTENT INTENT boxes under \"Privileged Gateway Intents\" for this bot in the developer portal. You can find more info at https://discord.com/developers/docs/topics/gateway#privileged-intents";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscordEvent {
    Ready,
    Message(IncomingMessage),
    Command(commands::SlashCommand),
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
    Respond {
        id: u64,
        app_id: u64,
        token: String,
        reply: commands::CommandReply,
    },
    AddRole {
        guild_id: u64,
        user_id: u64,
        role_id: u64,
        role_name: String,
        user_name: String,
        character: String,
    },
    RemoveRole {
        guild_id: u64,
        user_id: u64,
        role_id: u64,
        role_name: String,
        user_name: String,
    },
    /// One message per card.
    Cards {
        channel_id: u64,
        cards: Vec<cards::Card>,
    },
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
    /// (id, name) of every Discord server the bot is in.
    fn guilds(&self) -> Vec<(u64, String)> {
        Vec::new()
    }
    /// `None` when the server has no role with that id.
    fn role_members(&self, _guild: u64, _role: u64) -> Option<RoleMembers> {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleMembers {
    pub role_name: String,
    /// (user id, username, has the role)
    pub members: Vec<(u64, String, bool)>,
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
    let (self_id_tx, self_id_rx) = watch::channel(0);
    let (hooks_tx, hooks_rx) = watch::channel(HashSet::new());
    let (presence_tx, presence_rx) = watch::channel(None);
    let worker = tokio::spawn(run_commands(
        Arc::clone(&http),
        shard.sender(),
        commands,
        self_id_rx,
        hooks_tx,
        presence_tx,
    ));
    let links = Links {
        http: &http,
        cache: &cache,
        events: &events,
        directory: &directory,
        self_id: &self_id_tx,
        own_webhooks: &hooks_rx,
        presence: &presence_rx,
    };
    let result = run_shard(&mut shard, &links, &shutdown).await;
    worker.abort();
    result
}

/// What the gateway loop shares with the bridge and the command task.
struct Links<'a> {
    http: &'a Arc<Client>,
    cache: &'a Arc<InMemoryCache>,
    events: &'a mpsc::Sender<DiscordEvent>,
    directory: &'a watch::Sender<Option<Arc<dyn Directory>>>,
    self_id: &'a watch::Sender<u64>,
    own_webhooks: &'a watch::Receiver<HashSet<u64>>,
    presence: &'a watch::Receiver<Option<String>>,
}

async fn run_shard(shard: &mut Shard, links: &Links<'_>, shutdown: &CancellationToken) -> anyhow::Result<()> {
    let mut self_id = 0;
    let mut app_id = 0;
    let mut gate = gate::ReadyGate::default();
    loop {
        let wait = gate.deadline();
        let item = tokio::select! {
            () = shutdown.cancelled() => {
                close(shard).await;
                return Ok(());
            }
            () = sleep_until(wait) => {
                open_gate(&mut gate, links, self_id).await;
                continue;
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
        links.cache.update(&event);
        match event {
            Event::Ready(r) => {
                info!("Connected to Discord as {}", r.user.name);
                self_id = r.user.id.get();
                app_id = r.application.id.get();
                links.self_id.send_replace(self_id);
                gate.on_ready(r.guilds.iter().map(|g| g.id.get()), Instant::now());
                // A fresh session starts without the status set before it.
                let last = links.presence.borrow().clone();
                if let Some(text) = last {
                    set_presence(&shard.sender(), text);
                }
            }
            Event::Resumed => info!("Reconnected to Discord"),
            Event::GuildCreate(g) => {
                gate.on_guild(g.id().get());
                // Without the presence intent Discord sends members only on request.
                let request = RequestGuildMembers::builder(g.id()).query("", None);
                shard.command(&request);
                let name = links
                    .cache
                    .guild(g.id())
                    .map(|g| g.name().to_owned())
                    .unwrap_or_default();
                let (http, guild) = (Arc::clone(links.http), g.id().get());
                tokio::spawn(async move { commands::register(&http, app_id, guild, &name).await });
            }
            Event::InteractionCreate(i) => {
                if let Some(c) = commands::to_slash(&i) {
                    let _ = links.events.send(DiscordEvent::Command(c)).await;
                }
            }
            Event::MessageCreate(m) if gate.is_open() => {
                let dir = links.directory.borrow().clone();
                let hooks = links.own_webhooks.borrow().clone();
                if let Some(dir) = dir
                    && let Some(msg) = incoming::to_incoming(&m, self_id, &hooks, dir.as_ref())
                {
                    let _ = links.events.send(DiscordEvent::Message(msg)).await;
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
                let _ = links.events.send(DiscordEvent::Disconnected).await;
            }
            _ => {}
        }
        open_gate(&mut gate, links, self_id).await;
    }
}

async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(at) => tokio::time::sleep_until(at.into()).await,
        None => std::future::pending().await,
    }
}

async fn open_gate(gate: &mut gate::ReadyGate, links: &Links<'_>, self_id: u64) {
    let Some(opened) = gate.poll(Instant::now()) else {
        return;
    };
    if let gate::Opened::TimedOut { missing } = opened {
        warn!("{missing} Discord server(s) sent no data in time; relaying without them");
    }
    let dir: Arc<dyn Directory> = Arc::new(directory::CacheDirectory::new(Arc::clone(links.cache), self_id));
    links.directory.send_replace(Some(dir));
    let _ = links.events.send(DiscordEvent::Ready).await;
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

/// Which worker runs a command: interaction replies must land within 3 s, and role changes
/// may sit out a rate limit without holding up the relay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    Main,
    Interaction,
    Roles,
}

#[must_use]
pub fn lane(c: &DiscordCommand) -> Lane {
    match c {
        DiscordCommand::Respond { .. } => Lane::Interaction,
        DiscordCommand::AddRole { .. } | DiscordCommand::RemoveRole { .. } => Lane::Roles,
        _ => Lane::Main,
    }
}

/// A worker that runs its commands one by one, so replies to one interaction stay in order.
fn spawn_lane(http: &Arc<Client>) -> mpsc::UnboundedSender<DiscordCommand> {
    let (tx, mut rx) = mpsc::unbounded_channel::<DiscordCommand>();
    let http = Arc::clone(http);
    tokio::spawn(async move {
        while let Some(command) = rx.recv().await {
            match command {
                DiscordCommand::Respond {
                    id,
                    app_id,
                    token,
                    reply,
                } => commands::reply(&http, app_id, id, &token, reply).await,
                other => change_role(&http, other).await,
            }
        }
    });
    tx
}

async fn run_commands(
    http: Arc<Client>,
    sender: MessageSender,
    mut commands: mpsc::Receiver<DiscordCommand>,
    mut self_id: watch::Receiver<u64>,
    own_webhooks: watch::Sender<HashSet<u64>>,
    presence: watch::Sender<Option<String>>,
) {
    let mut pool = WebhookPool::new(*self_id.borrow_and_update());
    let interactions = spawn_lane(&http);
    let roles = spawn_lane(&http);
    while let Some(command) = commands.recv().await {
        let command = match lane(&command) {
            Lane::Interaction => {
                let _ = interactions.send(command);
                continue;
            }
            Lane::Roles => {
                let _ = roles.send(command);
                continue;
            }
            Lane::Main => command,
        };
        if self_id.has_changed().unwrap_or(false) {
            pool = WebhookPool::new(*self_id.borrow_and_update());
        }
        match command {
            DiscordCommand::Post { channel_id, text } => send::post(&http, channel_id, &text).await,
            DiscordCommand::Cards { channel_id, cards } => send::cards(&http, channel_id, &cards).await,
            DiscordCommand::Respond { .. }
            | DiscordCommand::AddRole { .. }
            | DiscordCommand::RemoveRole { .. } => {}
            DiscordCommand::Relay {
                channel_id,
                username,
                avatar_url,
                text,
                fallback_text,
            } => {
                let outcome = pool
                    .relay(http.as_ref(), channel_id, &username, avatar_url.as_deref(), &text)
                    .await;
                own_webhooks.send_if_modified(|ids| {
                    let changed = ids != pool.own_ids();
                    if changed {
                        ids.clone_from(pool.own_ids());
                    }
                    changed
                });
                if outcome == RelayOutcome::Fallback {
                    send::post(&http, channel_id, &fallback_text).await;
                }
            }
            DiscordCommand::Presence(text) => {
                presence.send_replace(Some(text.clone()));
                set_presence(&sender, text);
            }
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

async fn change_role(http: &Client, command: DiscordCommand) {
    use twilight_model::id::Id;
    let ids = |g: u64, u: u64, r: u64| Some((Id::new_checked(g)?, Id::new_checked(u)?, Id::new_checked(r)?));
    match command {
        DiscordCommand::AddRole {
            guild_id,
            user_id,
            role_id,
            role_name,
            user_name,
            character,
        } => {
            let Some((guild, user, role)) = ids(guild_id, user_id, role_id) else {
                return;
            };
            match http.add_guild_member_role(guild, user, role).await {
                Ok(_) => info!(
                    "Assigned role {role_name} to Discord user {user_name} (matched with WoW character {character})"
                ),
                Err(e) => error!("Failed to assign role to {user_name}: {e}"),
            }
        }
        DiscordCommand::RemoveRole {
            guild_id,
            user_id,
            role_id,
            role_name,
            user_name,
        } => {
            let Some((guild, user, role)) = ids(guild_id, user_id, role_id) else {
                return;
            };
            match http.remove_guild_member_role(guild, user, role).await {
                Ok(_) => info!(
                    "Removed role {role_name} from Discord user {user_name} (not found in officer notes)"
                ),
                Err(e) => error!("Failed to remove role from {user_name}: {e}"),
            }
        }
        _ => {}
    }
}
