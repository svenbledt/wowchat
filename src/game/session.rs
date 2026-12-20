//! One world server session, from auth challenge to logout (GamePacketHandler*.scala, WotLK).

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use bytes::{BufMut as _, Bytes, BytesMut};
use futures_util::{SinkExt as _, StreamExt as _};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::{MissedTickBehavior, interval_at, timeout};
use tokio_util::codec::Framed;
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};

use super::attestation::{self, Build};
use super::chat::{self, NameQueue, tp};
use super::events::{ChatMessage, GameCommand, GameEvent};
use super::guild::{self, GuildState};
use super::opcodes::wotlk as op;
use super::reader::Reader;
use super::warden::{self, Warden};
use super::{GameCodec, Packet, auth};
use crate::config::{ChatDirection, Config, Expansion, Platform};
use crate::crypto::header::WotlkCrypt;
use crate::crypto::hwid;
use crate::realm::RealmSession;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const READ_IDLE: Duration = Duration::from_secs(60);
const PING_EVERY: Duration = Duration::from_secs(30);
const KEEP_ALIVE_FIRST: Duration = Duration::from_secs(15);
const KEEP_ALIVE_EVERY: Duration = Duration::from_secs(30);
const ROSTER_EVERY: Duration = Duration::from_secs(61);
const NAME_CACHE_MAX: usize = 10_000;
const HOURLY_EVERY: Duration = Duration::from_secs(3600);
/// Timers that only start once in world wait here until then.
const PARKED: Duration = Duration::from_hours(8760);
const AUTH_OK: u8 = 0x0C;
const AUTH_WAIT_QUEUE: u8 = 0x1B;
const AUTH_BANNED: u8 = 0x1C;
const AUTH_SUSPENDED: u8 = 0x20;
const AUTH_VERSION_MISMATCH: u8 = 0x14;

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    /// A retry rarely helps (banned, wrong version, character missing).
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Disconnected(String),
}

impl From<std::io::Error> for SessionError {
    fn from(e: std::io::Error) -> Self {
        Self::Disconnected(format!("game connection failed: {e}"))
    }
}

type Conn = Framed<TcpStream, GameCodec>;

struct Session {
    cfg: Arc<Config>,
    realm: RealmSession,
    events: mpsc::Sender<GameEvent>,
    self_guid: u64,
    lang: i32,
    guild_guid: u32,
    in_world: bool,
    received_char_enum: bool,
    names: HashMap<u64, (String, u8)>,
    guild: GuildState,
    queue: NameQueue,
    warden: Option<Warden>,
    attestation_warned: bool,
    connected_at: Instant,
}

/// Runs until the connection drops, the server refuses us, or `shutdown` asks for a logout.
pub async fn run_session(
    cfg: Arc<Config>,
    realm: RealmSession,
    events: mpsc::Sender<GameEvent>,
    commands: &mut mpsc::Receiver<GameCommand>,
    shutdown: &CancellationToken,
) -> Result<(), SessionError> {
    if cfg.wow.expansion != Expansion::Wotlk {
        return Err(SessionError::Refused(format!(
            "{:?} is not supported yet",
            cfg.wow.expansion
        )));
    }
    let Some(mut conn) = connect(&realm, shutdown).await? else {
        return Ok(());
    };
    info!("Connected! Authenticating...");
    let _ = events
        .send(GameEvent::Connected {
            realm: realm.realm_name.clone(),
        })
        .await;

    let mut s = Session::new(cfg, realm, events);
    let mut t = Timers::new(&s.cfg);
    let idle = tokio::time::sleep(READ_IDLE);
    tokio::pin!(idle);

    loop {
        tokio::select! {
            () = shutdown.cancelled() => return s.logout(&mut conn).await,
            () = &mut idle => {
                return Err(SessionError::Disconnected("Network state for reader marked as idle!".into()));
            }
            frame = conn.next() => {
                idle.as_mut().reset(tokio::time::Instant::now() + READ_IDLE);
                let packet = match frame {
                    None => return Err(SessionError::Disconnected("Disconnected from server!".into())),
                    Some(p) => p?,
                };
                let was_in_world = s.in_world;
                s.handle(&mut conn, packet).await?;
                if s.in_world && !was_in_world {
                    t.enter_world();
                }
            }
            cmd = commands.recv() => match cmd {
                Some(GameCommand::Logout) | None => return s.logout(&mut conn).await,
                Some(cmd) => s.command(&mut conn, cmd).await?,
            },
            _ = t.ping.tick() => {
                let mut b = BytesMut::with_capacity(8);
                b.put_u32_le(t.ping_id);
                b.put_u32_le(90 + rand::random_range(0..50));
                send(&mut conn, op::CMSG_PING, b.freeze()).await?;
                t.ping_id = t.ping_id.wrapping_add(1);
            }
            _ = t.keep_alive.tick() => send(&mut conn, op::CMSG_KEEP_ALIVE, Bytes::new()).await?,
            _ = t.hourly.tick() => s.hourly(&mut conn, t.hourly_message.as_deref()).await?,
            _ = t.roster.tick() => {
                if s.guild.request_roster(Instant::now()) {
                    send(&mut conn, op::CMSG_GUILD_ROSTER, Bytes::new()).await?;
                }
            }
        }
    }
}

/// The session's timers; the in-world ones wait parked until `enter_world`.
struct Timers {
    ping: tokio::time::Interval,
    ping_id: u32,
    keep_alive: tokio::time::Interval,
    roster: tokio::time::Interval,
    hourly: tokio::time::Interval,
    hourly_message: Option<String>,
}

impl Timers {
    fn new(cfg: &Config) -> Self {
        let start = tokio::time::Instant::now();
        let mut t = Self {
            ping: interval_at(start + PING_EVERY, PING_EVERY),
            ping_id: 0,
            keep_alive: interval_at(start + PARKED, KEEP_ALIVE_EVERY),
            roster: interval_at(start + PARKED, ROSTER_EVERY),
            hourly: interval_at(start + PARKED, HOURLY_EVERY),
            hourly_message: cfg
                .guild
                .hourly_announcement
                .as_ref()
                .filter(|h| h.enabled)
                .map(|h| guild::hourly_text(&h.message)),
        };
        for i in [&mut t.ping, &mut t.keep_alive, &mut t.roster, &mut t.hourly] {
            i.set_missed_tick_behavior(MissedTickBehavior::Delay);
        }
        t
    }

    fn enter_world(&mut self) {
        let now = tokio::time::Instant::now();
        self.keep_alive.reset_at(now + KEEP_ALIVE_FIRST);
        self.roster.reset_at(now + ROSTER_EVERY);
        if self.hourly_message.is_some() {
            self.hourly.reset_at(now);
        }
    }
}

/// `None` when shutdown came first.
async fn connect(realm: &RealmSession, shutdown: &CancellationToken) -> Result<Option<Conn>, SessionError> {
    info!(
        "Connecting to game server {} ({}:{})",
        realm.realm_name, realm.host, realm.port
    );
    let connect = timeout(
        CONNECT_TIMEOUT,
        TcpStream::connect((realm.host.as_str(), realm.port)),
    );
    let stream = tokio::select! {
        () = shutdown.cancelled() => return Ok(None),
        r = connect => r,
    }
    .map_err(|_| SessionError::Disconnected("Failed to connect to game server! timed out".into()))??;
    stream.set_nodelay(true)?;
    Ok(Some(Framed::new(
        stream,
        GameCodec::new(Box::new(WotlkCrypt::default()), true),
    )))
}

async fn send(conn: &mut Conn, id: u16, body: Bytes) -> Result<(), SessionError> {
    conn.send(Packet { id, body }).await?;
    Ok(())
}

/// `Races.getLanguage`: Horde races speak Orcish, the rest Common.
fn language(race: u8) -> i32 {
    match race {
        0x02 | 0x05 | 0x06 | 0x08 | 0x0A | 0x09 | 0x1A => 0x01,
        0x18 => 0x2A,
        _ => 0x07,
    }
}

/// Measures the configured client file once, so a bad `WOW_ATTESTATION_BUILD` shows at start
/// and the first server challenge is answered without reading the file. Returns whether it is usable.
#[must_use]
pub fn prepare_attestation(cfg: &Config) -> bool {
    attestation_build(cfg).is_some()
}

fn attestation_build(cfg: &Config) -> Option<&'static Build> {
    static BUILD: OnceLock<Option<Build>> = OnceLock::new();
    BUILD
        .get_or_init(|| {
            attestation::load_configured(cfg.wow.attestation_build.as_deref().map(std::path::Path::new))
        })
        .as_ref()
}

impl Session {
    fn new(cfg: Arc<Config>, realm: RealmSession, events: mpsc::Sender<GameEvent>) -> Self {
        Self {
            cfg,
            realm,
            events,
            self_guid: 0,
            lang: 7,
            guild_guid: 0,
            in_world: false,
            received_char_enum: false,
            names: HashMap::new(),
            guild: GuildState::default(),
            queue: NameQueue::default(),
            warden: None,
            attestation_warned: false,
            connected_at: Instant::now(),
        }
    }

    async fn logout(&self, conn: &mut Conn) -> Result<(), SessionError> {
        send(conn, op::CMSG_LOGOUT_REQUEST, Bytes::new()).await?;
        info!("logged out");
        Ok(())
    }

    async fn command(&mut self, conn: &mut Conn, cmd: GameCommand) -> Result<(), SessionError> {
        match cmd {
            GameCommand::SendChat { tp, text, target } => {
                let body = chat::build_chat(tp, self.lang, &text, target.as_deref());
                send(conn, op::CMSG_MESSAGECHAT, body).await
            }
            GameCommand::Who { name } => send(conn, op::CMSG_WHO, guild::build_who(&name)).await,
            GameCommand::Logout => self.logout(conn).await,
        }
    }

    async fn hourly(&self, conn: &mut Conn, message: Option<&str>) -> Result<(), SessionError> {
        let Some(text) = message.filter(|_| self.in_world && self.guild_guid != 0) else {
            return Ok(());
        };
        send(
            conn,
            op::CMSG_MESSAGECHAT,
            chat::build_chat(tp::GUILD, self.lang, text, None),
        )
        .await?;
        tracing::debug!("Sent hourly announcement: {text}");
        Ok(())
    }

    fn wants(&self, t: u8, channel: Option<&str>) -> bool {
        self.cfg.channels.iter().any(|c| {
            c.direction != ChatDirection::DiscordToWow
                && chat::tp_for(c.wow.tp) == t
                && c.wow.channel.as_ref().map(|n| n.to_lowercase()).as_deref() == channel
        })
    }

    async fn emit(&self, event: GameEvent) {
        let _ = self.events.send(event).await;
    }

    async fn handle(&mut self, conn: &mut Conn, p: Packet) -> Result<(), SessionError> {
        match p.id {
            op::SMSG_AUTH_CHALLENGE => self.auth_challenge(conn, &p.body).await,
            op::SMSG_AUTH_RESPONSE => self.auth_response(conn, &p.body).await,
            op::SMSG_CHAR_ENUM => self.char_enum(conn, &p.body).await,
            op::SMSG_LOGIN_VERIFY_WORLD => self.verify_world(conn).await,
            op::SMSG_MESSAGECHAT | op::SMSG_GM_MESSAGECHAT => self.chat(conn, p.id, &p.body).await,
            op::SMSG_NAME_QUERY => {
                if let Some((guid, name, class)) = chat::parse_name_query_wotlk(&p.body) {
                    for m in self.queue.resolve(guid, &name, class) {
                        self.emit(GameEvent::Chat(m)).await;
                    }
                    if self.names.len() >= NAME_CACHE_MAX {
                        self.names.clear();
                    }
                    self.names.insert(guid, (name, class));
                }
                Ok(())
            }
            op::SMSG_GUILD_QUERY => {
                if let Some((name, ranks)) = guild::parse_guild_query_wotlk(&p.body) {
                    self.guild.on_query(name, ranks);
                }
                Ok(())
            }
            op::SMSG_GUILD_ROSTER => {
                if let Some((motd, members)) = guild::parse_roster_tbc(&p.body) {
                    let snapshot = self.guild.on_roster(motd, members);
                    self.emit(GameEvent::Guild(snapshot)).await;
                }
                Ok(())
            }
            op::SMSG_GUILD_EVENT => self.guild_event(conn, &p.body).await,
            op::SMSG_WHO => {
                if let Some(results) = guild::parse_who_wotlk(&p.body) {
                    self.emit(GameEvent::WhoResult(results)).await;
                }
                Ok(())
            }
            op::SMSG_INVALIDATE_PLAYER => {
                if let Some(guid) = Reader::new(&p.body).u64() {
                    self.names.remove(&guid);
                }
                Ok(())
            }
            op::SMSG_MOTD => {
                if self.cfg.wow.enable_server_motd {
                    let mut r = Reader::new(&p.body);
                    for _ in 0..r.u32().unwrap_or(0) {
                        let Some(text) = r.cstring() else { break };
                        self.emit(GameEvent::Chat(system_message(text))).await;
                    }
                }
                Ok(())
            }
            op::SMSG_SERVER_MESSAGE => {
                if let Some(text) = chat::parse_server_message(&p.body) {
                    self.emit(GameEvent::Chat(system_message(text))).await;
                }
                Ok(())
            }
            op::SMSG_NOTIFICATION => {
                if let Some(text) = Reader::new(&p.body).cstring() {
                    info!("Notification: {text}");
                }
                Ok(())
            }
            op::SMSG_CHANNEL_NOTIFY => {
                channel_notify(&p.body);
                Ok(())
            }
            op::SMSG_TIME_SYNC_REQ => {
                let counter = Reader::new(&p.body).u32().unwrap_or(0);
                let mut b = BytesMut::with_capacity(8);
                b.put_u32_le(counter);
                b.put_u32_le(u32::try_from(self.connected_at.elapsed().as_millis()).unwrap_or(u32::MAX));
                send(conn, op::CMSG_TIME_SYNC_RESP, b.freeze()).await
            }
            op::SMSG_WARDEN_DATA => self.warden(conn, &p.body).await,
            op::SMSG_CLIENT_ATTESTATION if self.cfg.wow.coa => self.attestation(conn, &p.body).await,
            _ => Ok(()),
        }
    }

    async fn auth_challenge(&mut self, conn: &mut Conn, body: &[u8]) -> Result<(), SessionError> {
        let mut r = Reader::new(body);
        r.skip(4);
        let seed = r
            .take(4)
            .ok_or_else(|| SessionError::Disconnected("short auth challenge".into()))?;
        let server_seed = u32::from_be_bytes([seed[0], seed[1], seed[2], seed[3]]);
        let wow = &self.cfg.wow;
        let payload = auth::auth_session_wotlk(
            &wow.account,
            wow.game_build,
            u32::from(self.realm.realm_id),
            server_seed,
            rand::random(),
            &self.realm.session_key,
        );
        conn.codec_mut().init_crypt(&self.realm.session_key);
        send(conn, op::CMSG_AUTH_CHALLENGE, payload).await
    }

    async fn auth_response(&mut self, conn: &mut Conn, body: &[u8]) -> Result<(), SessionError> {
        let mut r = Reader::new(body);
        match r.u8() {
            Some(AUTH_OK) => {
                info!("Successfully logged in!");
                self.request_char_enum(conn).await
            }
            Some(AUTH_WAIT_QUEUE) => {
                if r.remaining() >= 13 {
                    r.skip(10);
                }
                info!("Queue enabled. Position: {}", r.u32().unwrap_or(0));
                Ok(())
            }
            Some(code @ (AUTH_BANNED | AUTH_SUSPENDED | AUTH_VERSION_MISMATCH)) => Err(
                SessionError::Refused(format!("Game server refused the login (code {code:02X})")),
            ),
            code => Err(SessionError::Disconnected(format!(
                "Game server login failed (code {code:02X?})"
            ))),
        }
    }

    async fn request_char_enum(&mut self, conn: &mut Conn) -> Result<(), SessionError> {
        if self.received_char_enum {
            return Ok(());
        }
        send(conn, op::CMSG_CHAR_ENUM, Bytes::new()).await
    }

    async fn char_enum(&mut self, conn: &mut Conn, body: &[u8]) -> Result<(), SessionError> {
        if self.received_char_enum {
            if self.in_world {
                return Ok(());
            }
            info!("Received character enum more than once. Trying to join the world again...");
        }
        self.received_char_enum = true;
        let wanted = self.cfg.wow.character.to_lowercase();
        let Some((guid, name, race, guild_id)) = find_character(body, &wanted) else {
            return Err(SessionError::Refused(format!(
                "Character {} not found!",
                self.cfg.wow.character
            )));
        };
        info!("Logging in with character {name}");
        self.self_guid = guid;
        self.lang = language(race);
        self.guild_guid = guild_id;
        send(
            conn,
            op::CMSG_PLAYER_LOGIN,
            Bytes::copy_from_slice(&guid.to_le_bytes()),
        )
        .await
    }

    async fn verify_world(&mut self, conn: &mut Conn) -> Result<(), SessionError> {
        if self.in_world {
            return Ok(());
        }
        self.in_world = true;
        info!("Successfully joined the world!");
        self.emit(GameEvent::InWorld {
            character: self.cfg.wow.character.clone(),
        })
        .await;
        if self.guild_guid != 0 {
            send(
                conn,
                op::CMSG_GUILD_QUERY,
                Bytes::copy_from_slice(&self.guild_guid.to_le_bytes()),
            )
            .await?;
            self.guild.stamp_request(Instant::now());
            send(conn, op::CMSG_GUILD_ROSTER, Bytes::new()).await?;
        }
        let channels: Vec<(u32, String)> = self
            .cfg
            .channels
            .iter()
            .filter_map(|c| {
                let name = c.wow.channel.clone()?;
                let id = c
                    .wow
                    .id
                    .and_then(|i| u32::try_from(i).ok())
                    .unwrap_or_else(|| chat::channel_id(&name));
                Some((id, name))
            })
            .collect();
        for (id, name) in channels {
            info!("Joining channel {name}");
            let mut b = BytesMut::with_capacity(8 + name.len());
            b.put_u32_le(id);
            b.put_slice(&[0, 1]);
            b.put_slice(name.as_bytes());
            b.put_slice(&[0, 0]);
            send(conn, op::CMSG_JOIN_CHANNEL, b.freeze()).await?;
        }
        Ok(())
    }

    async fn guild_event(&mut self, conn: &mut Conn, body: &[u8]) -> Result<(), SessionError> {
        let Some((kind, strings)) = guild::parse_guild_event(body, false) else {
            return Ok(());
        };
        let cfg = Arc::clone(&self.cfg);
        let outcome = guild::event_outcome(
            kind,
            &strings,
            &cfg.wow.character,
            self.guild.snapshot(),
            cfg.guild.welcome_message.as_ref(),
        );
        if let (Some(name), Some((level, min))) = (strings.first(), outcome.whisper_refused) {
            warn!(
                "Cannot send welcome whisper to {name}: Bot level is {level}, minimum level {min} is required for whispers"
            );
        }
        if outcome.notify {
            self.emit(GameEvent::GuildEvent { kind, strings }).await;
        }
        if let Some((target, text)) = outcome.whisper {
            send(
                conn,
                op::CMSG_MESSAGECHAT,
                chat::build_chat(tp::WHISPER, self.lang, &text, Some(&target)),
            )
            .await?;
            info!("Sent welcome whisper to {target}: {text}");
        }
        if outcome.refresh {
            self.guild.stamp_request(Instant::now());
            send(conn, op::CMSG_GUILD_ROSTER, Bytes::new()).await?;
        }
        Ok(())
    }

    async fn chat(&mut self, conn: &mut Conn, id: u16, body: &[u8]) -> Result<(), SessionError> {
        if let Some((guid, achievement)) = chat::parse_guild_achievement_wotlk(body) {
            let earner = self.guild.snapshot().members.get(&guid).map(|m| m.name.clone());
            if let Some(name) = earner {
                self.emit(GameEvent::Achievement {
                    name,
                    id: achievement,
                })
                .await;
            }
            return Ok(());
        }
        let wants = |t: u8, c: Option<&str>| self.wants(t, c);
        let Some(mut m) = chat::parse_chat_wotlk(id, body, self.self_guid, &wants) else {
            return Ok(());
        };
        if m.sender_guid == 0 {
            self.emit(GameEvent::Chat(m)).await;
        } else if let Some((name, class)) = self.names.get(&m.sender_guid) {
            m.sender = Some(name.clone());
            m.sender_class = Some(*class);
            self.emit(GameEvent::Chat(m)).await;
        } else {
            let guid = m.sender_guid;
            if self.queue.push(m) {
                send(
                    conn,
                    op::CMSG_NAME_QUERY,
                    Bytes::copy_from_slice(&guid.to_le_bytes()),
                )
                .await?;
            }
        }
        Ok(())
    }

    async fn warden(&mut self, conn: &mut Conn, body: &[u8]) -> Result<(), SessionError> {
        if self.cfg.wow.platform == Platform::Windows {
            return Ok(());
        }
        let key = self.realm.session_key;
        let w = self.warden.get_or_insert_with(|| {
            info!("Warden handling initialized!");
            Warden::new(&key)
        });
        let (id, reply) = w.handle(body);
        if let Some(reply) = reply {
            send(conn, op::CMSG_WARDEN_DATA, Bytes::from(reply)).await?;
            if id == warden::SMSG_HASH_REQUEST {
                self.request_char_enum(conn).await?;
            }
        }
        Ok(())
    }

    async fn attestation(&mut self, conn: &mut Conn, challenge: &[u8]) -> Result<(), SessionError> {
        let Some(build) = attestation_build(&self.cfg) else {
            if !self.attestation_warned {
                self.attestation_warned = true;
                warn!(
                    "The server asked for client attestation, but no usable attestation_build is configured (WOW_ATTESTATION_BUILD). The server will disconnect the bot once it enforces the check."
                );
            }
            return Ok(());
        };
        if let Err(reason) = build.check_client() {
            error!("Client attestation not answered: {reason}");
            return Ok(());
        }
        let components = hwid::components(&hwid::configured(&self.cfg.wow));
        let Some(answer) = attestation::respond(build, challenge, &self.realm.session_key, &components)
        else {
            warn!(
                "Ignored a malformed client attestation challenge of {} bytes",
                challenge.len()
            );
            return Ok(());
        };
        send(conn, op::CMSG_CLIENT_ATTESTATION, Bytes::from(answer)).await
    }
}

/// SMSG_CHANNEL_NOTIFY: logs the notices Scala logs (`handle_SMSG_CHANNEL_NOTIFY`).
fn channel_notify(body: &[u8]) {
    let mut r = Reader::new(body);
    let (Some(id), Some(name)) = (r.u8(), r.cstring()) else {
        return;
    };
    match id {
        0x02 => info!("Joined Channel: [{name}]"),
        0x04 => error!("Wrong password for {name}."),
        0x11 => error!("[{name}] You do not have permission to speak."),
        0x13 => error!("[{name}] You are banned from that channel."),
        0x1A => error!("Wrong alliance for {name}."),
        0x1B => error!("Invalid channel name"),
        0x1F => error!(
            "[{name}] The number of messages that can be sent to this channel is limited, please wait to send another message."
        ),
        0x20 => error!("[{name}] You are not in the correct area for this channel."),
        0x21 => error!("[{name}] You must be queued in looking for group before joining this channel."),
        _ => {}
    }
}

fn system_message(text: String) -> ChatMessage {
    ChatMessage {
        tp: tp::SYSTEM,
        lang: 0,
        sender_guid: 0,
        sender: None,
        sender_class: None,
        channel: None,
        text,
    }
}

/// WotLK SMSG_CHAR_ENUM: the guid, name, race and guild of the wanted character.
fn find_character(body: &[u8], wanted_lower: &str) -> Option<(u64, String, u8, u32)> {
    let mut r = Reader::new(body);
    for _ in 0..r.u8()? {
        let guid = r.u64()?;
        let name = r.cstring()?;
        let race = r.u8()?;
        r.skip(8 + 4 + 4 + 12)?;
        let guild_id = r.u32()?;
        if name.to_lowercase() == wanted_lower {
            return Some((guid, name, race, guild_id));
        }
        r.skip(4 + 4 + 1 + 12 + 19 * 9 + 4 * 9)?;
    }
    None
}
