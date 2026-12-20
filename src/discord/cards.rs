//! Components V2 cards the bot posts itself (WhoMessages.scala, guild events, achievements).

use twilight_model::channel::message::Component;
use twilight_model::channel::message::component::{
    ActionRow, Button, ButtonStyle, Container, Section, Separator, SeparatorSpacingSize, TextDisplay,
    Thumbnail, UnfurledMediaItem,
};

pub type Card = Component;

pub const ONLINE: u32 = 0x2E_CC71;
pub const OFFLINE: u32 = 0x95_A5A6;
pub const NOT_FOUND: u32 = 0xE7_4C3C;
pub const GUILD: u32 = 0x34_98DB;
/// A message holds 4000 characters of text in all; this leaves room for the header and footer.
const MAX_TEXT: usize = 3500;

/// A player as a card shows them; `race` is unknown for guild members taken from the roster.
#[derive(Debug, Clone)]
pub struct Player<'a> {
    pub name: &'a str,
    pub guild: &'a str,
    pub level: u32,
    pub class: &'a str,
    pub race: Option<&'a str>,
    pub zone: &'a str,
}

/// Escapes Discord markdown in player and guild names.
#[must_use]
pub fn esc(text: &str) -> String {
    text.replace('*', "\\*")
        .replace('_', "\\_")
        .replace('~', "\\~")
        .replace('`', "\\`")
}

#[must_use]
pub fn text(content: impl Into<String>) -> Component {
    Component::TextDisplay(TextDisplay {
        content: content.into(),
        id: None,
    })
}

#[must_use]
pub fn divider() -> Component {
    Component::Separator(Separator {
        divider: Some(true),
        id: None,
        spacing: Some(SeparatorSpacingSize::Small),
    })
}

#[must_use]
pub fn container(color: u32, components: Vec<Component>) -> Card {
    Component::Container(Container {
        accent_color: Some(Some(color)),
        components,
        id: None,
        spoiler: None,
    })
}

fn header(p: &Player<'_>, icon: Option<&str>) -> Component {
    let mut h = format!("## {}", esc(p.name));
    if !p.guild.is_empty() {
        h.push_str("\n<");
        h.push_str(&esc(p.guild));
        h.push('>');
    }
    match icon {
        None => text(h),
        Some(url) => Component::Section(Section {
            accessory: Box::new(Component::Thumbnail(Thumbnail {
                description: None,
                id: None,
                media: UnfurledMediaItem {
                    content_type: None,
                    height: None,
                    proxy_url: None,
                    url: url.to_owned(),
                    width: None,
                },
                spoiler: None,
            })),
            components: vec![text(h)],
            id: None,
        }),
    }
}

fn card(color: u32, head: Component, body: String, footer: &str) -> Card {
    container(
        color,
        vec![head, divider(), text(body), text(format!("-# {footer}"))],
    )
}

/// An online player; without a race (a roster entry) the body leaves it out.
#[must_use]
pub fn online_player(p: &Player<'_>, icon: Option<&str>) -> Card {
    let body = match p.race {
        Some(race) => format!(
            "**Level** {}  ·  **Class** {}  ·  **Race** {race}\n**Zone** {}",
            p.level, p.class, p.zone
        ),
        None => format!(
            "**Level** {}  ·  **Class** {}\n**Zone** {}",
            p.level, p.class, p.zone
        ),
    };
    card(ONLINE, header(p, icon), body, "🟢 Online")
}

#[must_use]
pub fn offline_member(p: &Player<'_>, last_logoff_days: f32, icon: Option<&str>) -> Card {
    let body = format!(
        "**Level** {}  ·  **Class** {}\n**Last seen** {} ago in {}",
        p.level,
        p.class,
        last_seen(last_logoff_days),
        p.zone
    );
    card(OFFLINE, header(p, icon), body, "⚫ Offline")
}

#[must_use]
pub fn not_found(name: &str) -> Card {
    container(
        NOT_FOUND,
        vec![text(format!(
            "No player named **{}** is currently playing.",
            esc(name)
        ))],
    )
}

/// `days` as the roster reports it (fractional days), e.g. `1 day, 12 hours, 0 minutes`.
#[must_use]
#[expect(clippy::cast_possible_truncation, reason = "Scala truncates with toInt")]
pub fn last_seen(days: f32) -> String {
    let unit = |n: i32, name: &str| format!("{n} {name}{}", if n == 1 { "" } else { "s" });
    let d = days as i32;
    let h = ((days * 24.0) % 24.0) as i32;
    let m = ((days * 24.0 * 60.0) % 60.0) as i32;
    let mut parts = Vec::new();
    if d > 0 {
        parts.push(unit(d, "day"));
    }
    if h > 0 {
        parts.push(unit(h, "hour"));
    }
    parts.push(unit(m, "minute"));
    parts.join(", ")
}

#[must_use]
pub fn online_line(name: &str, level: u8, class: &str, zone: &str) -> String {
    format!("**{}**  ·  {level} {class}  ·  {zone}", esc(name))
}

/// The guild's online members, split over several cards when the list is long.
#[must_use]
pub fn guild_online(guild: Option<&str>, lines: &[String]) -> Vec<Card> {
    let title = guild.map_or_else(
        || "Guild members online".to_owned(),
        |g| format!("<{}> online", esc(g)),
    );
    let n = lines.len();
    let footer = format!("{n} guildie{} online", if n == 1 { "" } else { "s" });
    if lines.is_empty() {
        return vec![card(
            GUILD,
            text(format!("## {title}")),
            "Currently no guildies online.".into(),
            &footer,
        )];
    }
    let mut chunks = vec![String::new()];
    for line in lines {
        let last = chunks.last().map_or(0, |c| c.chars().count());
        if last > 0 && last + line.chars().count() + 1 > MAX_TEXT {
            chunks.push(String::new());
        }
        if let Some(c) = chunks.last_mut() {
            if !c.is_empty() {
                c.push('\n');
            }
            c.push_str(line);
        }
    }
    let count = chunks.len();
    chunks
        .into_iter()
        .enumerate()
        .map(|(i, chunk)| {
            let mut parts = Vec::new();
            if i == 0 {
                parts.extend([text(format!("## {title}")), divider()]);
            }
            parts.push(text(chunk));
            if i + 1 == count {
                parts.extend([divider(), text(format!("-# {footer}"))]);
            }
            container(GUILD, parts)
        })
        .collect()
}

/// One guild event: the configured format's text, in the event's colour.
#[must_use]
pub fn event(color: u32, message: &str) -> Card {
    container(color, vec![text(message)])
}

/// An achievement, with a button to its page when it has one.
#[must_use]
pub fn achievement(message: &str, url: Option<&str>) -> Card {
    let mut parts = vec![text(message)];
    if let Some(url) = url {
        parts.push(Component::ActionRow(ActionRow {
            components: vec![link_button("View achievement", url)],
            id: None,
        }));
    }
    container(0xF1_C40F, parts)
}

fn link_button(label: &str, url: &str) -> Component {
    Component::Button(Button {
        custom_id: None,
        disabled: false,
        emoji: None,
        id: None,
        label: Some(label.to_owned()),
        sku_id: None,
        style: ButtonStyle::Link,
        url: Some(url.to_owned()),
    })
}

/// Puts a button with `custom_id` at the bottom of the last card.
pub fn add_button(cards: &mut [Card], label: &str, custom_id: &str) {
    if let Some(Component::Container(c)) = cards.last_mut() {
        c.components.push(Component::ActionRow(ActionRow {
            components: vec![Component::Button(Button {
                custom_id: Some(custom_id.to_owned()),
                disabled: false,
                emoji: None,
                id: None,
                label: Some(label.to_owned()),
                sku_id: None,
                style: ButtonStyle::Secondary,
                url: None,
            })],
            id: None,
        }));
    }
}
