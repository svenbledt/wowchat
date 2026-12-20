//! Routing and formatting between WoW chat and Discord (Discord.scala, MessageResolver.scala).

pub mod details;
pub mod emoji;
pub mod filters;
pub mod links;
pub mod role_sync;
pub mod tags;
pub mod text;
pub mod who;

use std::collections::HashMap;
use std::sync::Arc;

use tracing::{error, info};

use self::filters::Filters;
use self::links::LinkResolver;
use crate::config::{ChatDirection, Config, DiscordChannelConfig, WowChannelConfig};
use crate::discord::commands::{CommandReply, Kind, REFRESH_ONLINE, SlashCommand};
use crate::discord::{Directory, DiscordCommand, IncomingMessage, cards};
use crate::game::chat::{tp, tp_for};
use crate::game::classes::icon_slug;
use crate::game::data;
use crate::game::guild::{GuildEventKind, GuildSnapshot};
use crate::game::{ChatMessage, GameCommand, GameEvent};

/// A change Discord never confirmed is tried again after this long.
const ROLE_RESEND_AFTER: std::time::Duration = std::time::Duration::from_secs(600);
const DEFAULT_ICON_BASE: &str =
    "https://raw.githubusercontent.com/svenbledt/wowchat/master/assets/class-icons/";
/// Discord.scala `onMessageReceived`, word for word.
const EMPTY_CONTENT: &str = "the content was empty. You likely forgot to enable MESSAGE CONTENT INTENT for your bot in the Discord Developers portal.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Discord(DiscordCommand),
    Game(GameCommand),
}

struct DiscordRoute {
    channel_id: u64,
    channel_name: String,
    config: DiscordChannelConfig,
}

/// Which Discord channels each WoW chat goes to, and back (Discord.scala `onStatusChange`).
#[derive(Default)]
pub struct Routes {
    to_discord: HashMap<(u8, Option<String>), Vec<DiscordRoute>>,
    to_wow: HashMap<u64, Vec<WowChannelConfig>>,
}

impl Routes {
    /// Matches each configured channel by name (any case) or id; returns the values that matched
    /// no text channel.
    #[must_use]
    pub fn build(cfg: &Config, channels: &[(u64, String)]) -> (Self, Vec<String>) {
        let mut routes = Self::default();
        let mut unmatched: Vec<String> = Vec::new();
        for c in &cfg.channels {
            let wanted = c.discord.channel.trim();
            if wanted.is_empty() {
                continue;
            }
            let mut found = false;
            for (id, name) in channels {
                if !name.eq_ignore_ascii_case(wanted) && id.to_string() != wanted {
                    continue;
                }
                found = true;
                if matches!(c.direction, ChatDirection::Both | ChatDirection::DiscordToWow) {
                    routes.to_wow.entry(*id).or_default().push(c.wow.clone());
                }
                if matches!(c.direction, ChatDirection::Both | ChatDirection::WowToDiscord) {
                    let key = (tp_for(c.wow.tp), c.wow.channel.as_ref().map(|s| s.to_lowercase()));
                    routes.to_discord.entry(key).or_default().push(DiscordRoute {
                        channel_id: *id,
                        channel_name: name.clone(),
                        config: c.discord.clone(),
                    });
                }
            }
            if !found && !unmatched.iter().any(|u| u == wanted) {
                unmatched.push(wanted.to_owned());
            }
        }
        (routes, unmatched)
    }
}

pub struct Bridge {
    cfg: Arc<Config>,
    routes: Routes,
    dir: Option<Arc<dyn Directory>>,
    links: LinkResolver,
    filters: Filters,
    realm: String,
    in_world: bool,
    guild: Option<Arc<GuildSnapshot>>,
    /// Notification key → the channels its `channel` setting names.
    event_channels: HashMap<String, Vec<u64>>,
    who: who::Pending,
    details: details::Collector,
    /// Role id and officer-note pattern, when role sync is on.
    role_sync: Option<(u64, fancy_regex::Regex)>,
    /// Role changes sent lately: the cache shows them only once Discord confirms.
    roles_sent: HashMap<(u64, u64), (bool, std::time::Instant)>,
}

impl Bridge {
    #[must_use]
    pub fn new(cfg: Arc<Config>) -> Self {
        let role_sync = role_sync_setup(&cfg);
        let links = LinkResolver::new(
            cfg.wow.expansion,
            cfg.discord.item_database.as_deref(),
            &cfg.discord.link_urls,
        );
        let locals = cfg
            .channels
            .iter()
            .flat_map(|c| [c.wow.filters.as_ref(), c.discord.filters.as_ref()])
            .flatten();
        let filters = Filters::new(cfg.filters.as_ref(), locals);
        Self {
            cfg,
            routes: Routes::default(),
            dir: None,
            guild: None,
            event_channels: HashMap::new(),
            who: who::Pending::default(),
            details: details::Collector::default(),
            role_sync,
            roles_sent: HashMap::new(),
            links,
            filters,
            realm: String::new(),
            in_world: false,
        }
    }

    pub fn on_ready(&mut self, dir: Arc<dyn Directory>) -> Vec<String> {
        let channels = dir.text_channels();
        let (routes, unmatched) = Routes::build(&self.cfg, &channels);
        self.routes = routes;
        self.event_channels = event_channels(&self.cfg, &channels);
        self.dir = Some(dir);
        unmatched
    }

    pub fn on_game(&mut self, e: &GameEvent) -> Vec<Action> {
        let presence = |s: &str| Action::Discord(DiscordCommand::Presence(s.to_owned()));
        match e {
            GameEvent::Guild(snapshot) => {
                self.guild = Some(Arc::clone(snapshot));
                let mut actions = vec![presence(&self.online_count(snapshot))];
                actions.extend(self.sync_roles(snapshot));
                actions
            }
            GameEvent::GuildEvent { kind, strings } => self.guild_event(*kind, strings),
            GameEvent::Achievement { name, id } => self.achievement(name, *id),
            GameEvent::WhoResult(results) => self.who_result(results),
            GameEvent::Connected { realm } => {
                self.realm.clone_from(realm);
                Vec::new()
            }
            GameEvent::InWorld { .. } => {
                self.in_world = true;
                vec![presence(&self.realm)]
            }
            GameEvent::Chat(m) => self.wow_to_discord(m),
            GameEvent::Disconnected { .. } => {
                let mut actions = vec![presence("Connecting...")];
                if std::mem::replace(&mut self.in_world, false) {
                    actions.extend(self.wow_to_discord(&ChatMessage {
                        tp: tp::SYSTEM,
                        lang: 0,
                        sender_guid: 0,
                        sender: None,
                        sender_class: None,
                        channel: None,
                        text: "Disconnected from server!".to_owned(),
                    }));
                }
                actions
            }
            GameEvent::LoginRefused { .. } => {
                self.in_world = false;
                vec![presence("Login refused")]
            }
        }
    }

    /// A slash command, autocomplete request or refresh click.
    pub fn on_command(&mut self, c: &SlashCommand, now: std::time::Instant) -> Vec<Action> {
        let respond = |reply: CommandReply| respond(c, reply);
        if c.kind == Kind::Autocomplete {
            return vec![respond(CommandReply::Choices(
                self.name_choices(c.option.as_deref().unwrap_or("")),
            ))];
        }
        let commands_channels = &self.cfg.discord.enable_commands_channels;
        let refusal = if c.guild.is_none() {
            Some("Commands only work in a server.")
        } else if !commands_channels.is_empty()
            && !c
                .channel_name
                .as_ref()
                .is_some_and(|n| commands_channels.contains(n))
        {
            Some("Commands are not enabled in this channel.")
        } else if !self.in_world {
            Some("Bot is not online.")
        } else {
            None
        };
        if let Some(text) = refusal {
            return vec![respond(CommandReply::Ephemeral(text.to_owned()))];
        }
        match (c.name.as_str(), c.option.as_deref()) {
            ("who", Some(name)) => {
                let mut actions = vec![respond(CommandReply::Defer)];
                let reply = who::Reply {
                    app_id: c.app_id,
                    token: c.token.clone(),
                };
                let push = self.who.push(reply, name.to_owned(), now);
                if push.send {
                    actions.push(Action::Game(GameCommand::Who {
                        name: name.to_owned(),
                    }));
                }
                if let Some((evicted, name)) = push.evicted {
                    actions.push(followup(&evicted, vec![cards::not_found(&name)]));
                }
                actions
            }
            ("who" | "online", _) => {
                let mut list = self.online_cards();
                cards::add_button(&mut list, "Refresh", REFRESH_ONLINE);
                if c.kind == Kind::Refresh {
                    vec![respond(CommandReply::UpdateCards(list))]
                } else {
                    vec![
                        respond(CommandReply::Defer),
                        respond(CommandReply::Followup(list)),
                    ]
                }
            }
            ("gmotd", _) => {
                let motd = self
                    .guild
                    .as_ref()
                    .and_then(|g| g.motd.clone())
                    .filter(|m| !m.is_empty());
                let text = match (motd, self.cfg.guild.notifications.get("motd")) {
                    (Some(motd), Some(n)) => n
                        .format
                        .replace("%time", &text::now_hms())
                        .replace("%user", "")
                        .replace("%message", &motd),
                    _ => "No guild message of the day is set.".to_owned(),
                };
                vec![
                    respond(CommandReply::Defer),
                    respond(CommandReply::FollowupText(text)),
                ]
            }
            (other, _) => vec![respond(CommandReply::Ephemeral(format!(
                "Unknown command /{other}"
            )))],
        }
    }

    /// Timers: who requests the server never answered.
    pub fn on_tick(&mut self, now: std::time::Instant) -> Vec<Action> {
        let mut actions = Vec::new();
        if let Some(((reply, name), next)) = self.who.expired(now) {
            actions.push(followup(&reply, vec![cards::not_found(&name)]));
            actions.extend(next.map(|name| Action::Game(GameCommand::Who { name })));
        }
        for report in self.details.due(now) {
            actions.extend(self.post_report(&report));
        }
        actions
    }

    fn post_report(&self, report: &details::Report) -> Vec<Action> {
        let Some(routes) = self.routes.to_discord.get(&report.key) else {
            return Vec::new();
        };
        let plain = details::plain_text(report);
        let mut actions = Vec::new();
        for route in routes {
            let filtered = self.filters.matches(route.config.filters.as_ref(), &plain);
            info!(
                "{}WoW->Discord({}) Details! report by {}:\n{plain}",
                if filtered { "FILTERED " } else { "" },
                route.channel_name,
                report.sender
            );
            if !filtered {
                actions.push(Action::Discord(DiscordCommand::Cards {
                    channel_id: route.channel_id,
                    cards: details::render(report),
                }));
            }
        }
        actions
    }

    fn who_result(&mut self, results: &[crate::game::guild::WhoEntry]) -> Vec<Action> {
        let answer = self.who.answer(results, std::time::Instant::now());
        let mut actions = Vec::new();
        if let Some((reply, name)) = answer.answered {
            let roster = self.guild.as_deref().cloned().unwrap_or_default();
            actions.push(followup(
                &reply,
                who::answer(&name, results, &roster, &self.lookup()),
            ));
        }
        actions.extend(
            answer
                .send_next
                .map(|name| Action::Game(GameCommand::Who { name })),
        );
        actions
    }

    fn lookup(&self) -> who::Lookup {
        who::Lookup {
            expansion: self.cfg.wow.expansion,
            coa: self.cfg.wow.coa,
            icon_base: Some(icon_base(&self.cfg)),
        }
    }

    fn online_cards(&self) -> Vec<cards::Card> {
        let Some(g) = self.guild.as_deref() else {
            return cards::guild_online(None, &[]);
        };
        let mut online: Vec<&crate::game::guild::GuildMember> = g
            .members
            .values()
            .filter(|m| m.online && !m.name.eq_ignore_ascii_case(&self.cfg.wow.character))
            .collect();
        online.sort_by(|a, b| a.name.cmp(&b.name));
        let (exp, coa) = (self.cfg.wow.expansion, self.cfg.wow.coa);
        let lines: Vec<String> = online
            .iter()
            .map(|m| {
                cards::online_line(
                    &m.name,
                    m.level,
                    crate::game::classes::class_name(m.class, exp, coa),
                    data::area_name(coa, exp, m.zone),
                )
            })
            .collect();
        cards::guild_online(
            Some(&g.name).filter(|n| !n.is_empty()).map(String::as_str),
            &lines,
        )
    }

    /// Roster names starting with `typed`, online first, then by name.
    fn name_choices(&self, typed: &str) -> Vec<String> {
        let Some(g) = self.guild.as_deref() else {
            return Vec::new();
        };
        let typed = typed.to_lowercase();
        let mut hits: Vec<(bool, &str)> = g
            .members
            .values()
            .filter(|m| m.name.to_lowercase().starts_with(&typed))
            .map(|m| (!m.online, m.name.as_str()))
            .collect();
        hits.sort_unstable();
        hits.into_iter().take(25).map(|(_, n)| n.to_owned()).collect()
    }

    fn online_count(&self, g: &GuildSnapshot) -> String {
        let n = g
            .members
            .values()
            .filter(|m| m.online && !m.name.eq_ignore_ascii_case(&self.cfg.wow.character))
            .count();
        format!("{n} guildie{} online", if n == 1 { "" } else { "s" })
    }

    fn sync_roles(&mut self, roster: &GuildSnapshot) -> Vec<Action> {
        let (Some(dir), Some((role_id, pattern))) = (&self.dir, &self.role_sync) else {
            return Vec::new();
        };
        let mut actions = Vec::new();
        for (guild_id, guild_name) in dir.guilds() {
            let Some(found) = dir.role_members(guild_id, *role_id) else {
                tracing::warn!("{}", role_sync::missing_role_warning(*role_id, &guild_name));
                continue;
            };
            let mut plan = role_sync::plan(roster, &found.members, pattern);
            let now = std::time::Instant::now();
            self.roles_sent
                .retain(|_, (_, at)| now.duration_since(*at) < ROLE_RESEND_AFTER);
            let mut fresh = |user: u64, add: bool| {
                let key = (guild_id, user);
                if self.roles_sent.get(&key).is_some_and(|(sent, _)| *sent == add) {
                    return false;
                }
                self.roles_sent.insert(key, (add, now));
                true
            };
            plan.add.retain(|(user, _, _)| fresh(*user, true));
            plan.remove.retain(|(user, _)| fresh(*user, false));
            let role_name = &found.role_name;
            actions.extend(plan.add.into_iter().map(|(user_id, user_name, character)| {
                Action::Discord(DiscordCommand::AddRole {
                    guild_id,
                    user_id,
                    role_id: *role_id,
                    role_name: role_name.clone(),
                    user_name,
                    character,
                })
            }));
            actions.extend(plan.remove.into_iter().map(|(user_id, user_name)| {
                Action::Discord(DiscordCommand::RemoveRole {
                    guild_id,
                    user_id,
                    role_id: *role_id,
                    role_name: role_name.clone(),
                    user_name,
                })
            }));
        }
        actions
    }

    fn guild_channels(&self) -> Vec<u64> {
        self.routes
            .to_discord
            .get(&(tp::GUILD, None))
            .map(|routes| routes.iter().map(|r| r.channel_id).collect())
            .unwrap_or_default()
    }

    fn guild_event(&self, kind: GuildEventKind, strings: &[String]) -> Vec<Action> {
        let key = kind.config_key();
        let Some(n) = self.cfg.guild.notifications.get(key).filter(|n| n.enabled) else {
            return Vec::new();
        };
        let message = guild_text(kind, strings, &n.format, &text::now_hms());
        let channels = self
            .event_channels
            .get(key)
            .filter(|c| !c.is_empty())
            .cloned()
            .unwrap_or_else(|| self.guild_channels());
        for channel in &channels {
            info!("WoW->Discord({channel}) {message}");
        }
        let card = cards::event(event_color(kind), &message);
        channels
            .into_iter()
            .map(|channel_id| {
                Action::Discord(DiscordCommand::Cards {
                    channel_id,
                    cards: vec![card.clone()],
                })
            })
            .collect()
    }

    fn achievement(&self, name: &str, id: u32) -> Vec<Action> {
        let Some(n) = self
            .cfg
            .guild
            .notifications
            .get("achievement")
            .filter(|n| n.enabled)
        else {
            return Vec::new();
        };
        let id_text = id.to_string();
        let url = self.links.url("achievement", &id_text);
        let title = data::achievement_name(id).unwrap_or(&id_text);
        let message = n
            .format
            .replace("%time", &text::now_hms())
            .replace("%user", name)
            .replace("%achievement", &format!("[[{title}]]({url})"));
        let card = cards::achievement(&message, Some(&url));
        self.guild_channels()
            .into_iter()
            .map(|channel_id| {
                Action::Discord(DiscordCommand::Cards {
                    channel_id,
                    cards: vec![card.clone()],
                })
            })
            .collect()
    }

    fn wow_to_discord(&mut self, m: &ChatMessage) -> Vec<Action> {
        let Some(dir) = self.dir.clone() else {
            error!("Discord not connected, dropped: {}", m.text);
            return Vec::new();
        };
        let key = (m.tp, m.channel.as_ref().map(|s| s.to_lowercase()));
        if !self.routes.to_discord.contains_key(&key) {
            return Vec::new();
        }
        let resolved = emoji::resolve_custom(&text::strip_color_coding(&self.links.resolve(&m.text)), |n| {
            dir.emoji(n)
        });
        let mut actions = Vec::new();
        if let Some(sender) = m
            .sender
            .as_deref()
            .filter(|_| self.cfg.discord.enable_details_reports)
        {
            let offer = self
                .details
                .offer(&key, sender, &resolved, std::time::Instant::now());
            if let Some(report) = offer.flushed {
                actions.extend(self.post_report(&report));
            }
            if offer.swallow {
                return actions;
            }
        }
        let Some(routes) = self.routes.to_discord.get(&key) else {
            return actions;
        };
        for route in routes {
            let (tagged, errors) = if m.sender.is_some() {
                let (members, usernames) = dir.channel_members(route.channel_id);
                tags::resolve(&resolved, &members, &usernames, &dir.roles())
            } else {
                (resolved.clone(), Vec::new())
            };
            let message = text::escape_markdown(&tagged);
            let time = text::now_hms();
            let user = m.sender.as_deref().unwrap_or("");
            let target = m.channel.as_deref().unwrap_or("");
            let formatted = text::apply_format(&route.config.format, &time, user, &message, target);
            let filtered = self.filters.matches(route.config.filters.as_ref(), &formatted);
            info!(
                "{}WoW->Discord({}) {formatted}",
                if filtered { "FILTERED " } else { "" },
                route.channel_name
            );
            if !filtered {
                let command = match &m.sender {
                    Some(sender) if self.cfg.discord.webhook_relay => DiscordCommand::Relay {
                        channel_id: route.channel_id,
                        username: sender.clone(),
                        avatar_url: self.avatar(m.sender_class).or_else(|| dir.bot_avatar_url()),
                        text: text::apply_format(
                            &text::webhook_format(&route.config.format),
                            &time,
                            user,
                            &message,
                            target,
                        ),
                        fallback_text: formatted,
                    },
                    _ => DiscordCommand::Post {
                        channel_id: route.channel_id,
                        text: formatted,
                    },
                };
                actions.push(Action::Discord(command));
            }
            if self.cfg.discord.enable_tag_failed_notifications {
                for e in errors {
                    actions.push(Action::Game(GameCommand::SendChat {
                        tp: tp::WHISPER,
                        text: e.clone(),
                        target: m.sender.clone(),
                    }));
                    actions.push(Action::Discord(DiscordCommand::Post {
                        channel_id: route.channel_id,
                        text: e,
                    }));
                }
            }
        }
        actions
    }

    fn avatar(&self, class: Option<u8>) -> Option<String> {
        let slug = icon_slug(class?, self.cfg.wow.expansion, self.cfg.wow.coa)?;
        Some(format!("{}{slug}.png", icon_base(&self.cfg)))
    }

    pub fn on_discord(&mut self, m: &IncomingMessage) -> Vec<Action> {
        let Some(targets) = self.routes.to_wow.get(&m.channel_id) else {
            return Vec::new();
        };
        let name = m.author_name.replace('|', "||");
        let mut content = emoji::to_wow(&m.text);
        if let Some(to) = &m.reply_to {
            content = if content.is_empty() {
                format!("@{to}")
            } else {
                format!("@{to} {content}")
            };
        }
        let message = std::iter::once(content.as_str())
            .chain(m.attachments.iter().map(String::as_str))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if message.is_empty() {
            error!(
                "Received a message in channel {} but {EMPTY_CONTENT}",
                m.channel_name
            );
            return Vec::new();
        }
        let discord = &self.cfg.discord;
        let mut actions = Vec::new();
        for wow in targets {
            let pieces = if text::should_send_directly(
                &message,
                discord.enable_dot_commands,
                &discord.dot_commands_whitelist,
            ) {
                vec![message.clone()]
            } else {
                text::split_for_wow(&wow.format, &text::now_hms(), &name, &message)
            };
            for piece in pieces {
                let filtered = self.filters.matches(wow.filters.as_ref(), &piece);
                let target = wow.channel.clone().unwrap_or_else(|| format!("{:?}", wow.tp));
                info!(
                    "{}Discord->WoW({target}) {piece}",
                    if filtered { "FILTERED " } else { "" }
                );
                if filtered {
                    continue;
                }
                if !self.in_world {
                    error!("Cannot send message! Not connected to WoW! {piece}");
                    continue;
                }
                actions.push(Action::Game(GameCommand::SendChat {
                    tp: tp_for(wow.tp),
                    text: piece,
                    target: wow.channel.clone(),
                }));
            }
        }
        actions
    }
}

/// A guild event's text from its format (`handleGuildEvent`); missing strings read as empty.
#[must_use]
pub fn guild_text(kind: GuildEventKind, strings: &[String], format: &str, time: &str) -> String {
    let s = |i: usize| strings.get(i).map_or("", String::as_str);
    let out = format.replace("%time", time);
    match kind {
        GuildEventKind::Promoted | GuildEventKind::Demoted => out
            .replace("%user", s(0))
            .replace("%message", s(0))
            .replace("%target", s(1))
            .replace("%rank", s(2)),
        GuildEventKind::Removed => out
            .replace("%user", s(1))
            .replace("%message", s(1))
            .replace("%target", s(0)),
        _ => out.replace("%user", s(0)).replace("%message", s(0)),
    }
}

fn event_color(kind: GuildEventKind) -> u32 {
    match kind {
        GuildEventKind::Joined | GuildEventKind::Online => cards::ONLINE,
        GuildEventKind::Left | GuildEventKind::Removed | GuildEventKind::Offline => cards::OFFLINE,
        GuildEventKind::Promoted => cards::GUILD,
        GuildEventKind::Demoted => 0xE6_7E22,
        GuildEventKind::Motd => 0xF1_C40F,
    }
}

/// Enabled notifications with a `channel` setting → the text channels it names (by name or id).
fn event_channels(cfg: &Config, channels: &[(u64, String)]) -> HashMap<String, Vec<u64>> {
    cfg.guild
        .notifications
        .iter()
        .filter(|(_, n)| n.enabled)
        .filter_map(|(key, n)| {
            let wanted = n.channel.as_deref()?.trim();
            let ids = channels
                .iter()
                .filter(|(id, name)| name.eq_ignore_ascii_case(wanted) || id.to_string() == wanted)
                .map(|(id, _)| *id)
                .collect();
            Some((key.clone(), ids))
        })
        .collect()
}

/// Where the class icons live, ending in `/`.
#[must_use]
pub fn icon_base(cfg: &Config) -> String {
    let base = cfg.discord.class_icon_base_url.trim();
    if base.is_empty() {
        DEFAULT_ICON_BASE.to_owned()
    } else {
        format!("{}/", base.trim_end_matches('/'))
    }
}

fn respond(c: &SlashCommand, reply: CommandReply) -> Action {
    Action::Discord(DiscordCommand::Respond {
        id: c.id,
        app_id: c.app_id,
        token: c.token.clone(),
        reply,
    })
}

fn followup(to: &who::Reply, cards: Vec<cards::Card>) -> Action {
    Action::Discord(DiscordCommand::Respond {
        id: 0,
        app_id: to.app_id,
        token: to.token.clone(),
        reply: CommandReply::Followup(cards),
    })
}

fn role_sync_setup(cfg: &Config) -> Option<(u64, fancy_regex::Regex)> {
    let rs = cfg.guild.role_sync.as_ref().filter(|r| r.enabled)?;
    let Ok(role_id) = rs.role_id.as_deref()?.trim().parse::<u64>() else {
        error!("GUILD_ROLE_ID is not a role id; role sync is off");
        return None;
    };
    match fancy_regex::Regex::new(&rs.pattern) {
        Ok(pattern) => Some((role_id, pattern)),
        Err(e) => {
            error!("Role sync pattern is invalid ({e}); role sync is off");
            None
        }
    }
}
