//! Gateway messages → what the bridge relays (Discord.scala `onMessageReceived`).

use std::collections::HashSet;
use std::hash::BuildHasher;
use std::sync::LazyLock;

use regex::Regex;
use twilight_model::channel::Message;
use twilight_model::channel::message::MessageType;

use super::Directory;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomingMessage {
    pub channel_id: u64,
    pub channel_name: String,
    pub author_name: String,
    pub text: String,
    pub attachments: Vec<String>,
    /// The character a reply answers, when the replied-to message came from one of our webhooks.
    pub reply_to: Option<String>,
}

#[must_use]
pub fn to_incoming<S: BuildHasher>(
    msg: &Message,
    self_id: u64,
    own_webhooks: &HashSet<u64, S>,
    dir: &dyn Directory,
) -> Option<IncomingMessage> {
    if msg.author.id.get() == self_id || msg.webhook_id.is_some() || msg.guild_id.is_none() {
        return None;
    }
    if !matches!(msg.kind, MessageType::Regular | MessageType::Reply) {
        return None;
    }
    let member = msg.member.as_ref()?;
    let channel_id = msg.channel_id.get();
    let (_, channel_name) = dir
        .text_channels()
        .into_iter()
        .find(|(id, _)| *id == channel_id)?;
    let author_name = member
        .nick
        .clone()
        .or_else(|| msg.author.global_name.clone())
        .unwrap_or_else(|| msg.author.name.clone());
    let mentioned = |id: u64| {
        msg.mentions.iter().find(|m| m.id.get() == id).map(|m| {
            m.member
                .as_ref()
                .and_then(|p| p.nick.clone())
                .unwrap_or_else(|| m.name.clone())
        })
    };
    let reply_to = msg
        .referenced_message
        .as_ref()
        .filter(|r| r.webhook_id.is_some_and(|w| own_webhooks.contains(&w.get())))
        .map(|r| r.author.name.clone());
    Some(IncomingMessage {
        channel_id,
        channel_name,
        author_name,
        text: content_display(&msg.content, dir, mentioned),
        attachments: msg.attachments.iter().map(|a| a.url.clone()).collect(),
        reply_to,
    })
}

static MENTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"<(@!?|@&|#)(\d+)>|<a?:(\w+):\d+>").unwrap_or_else(|_| unreachable!("fixed pattern"))
});

/// JDA `getContentDisplay`: mentions and custom emoji as plain text; unknown ids stay raw.
#[must_use]
pub fn content_display(
    raw: &str,
    dir: &dyn Directory,
    guild_members: impl Fn(u64) -> Option<String>,
) -> String {
    MENTION
        .replace_all(raw, |c: &regex::Captures<'_>| {
            if let Some(emoji) = c.get(3) {
                return format!(":{}:", emoji.as_str());
            }
            let id: u64 = c[2].parse().unwrap_or(0);
            let name = match &c[1] {
                "#" => dir
                    .text_channels()
                    .into_iter()
                    .find(|(i, _)| *i == id)
                    .map(|(_, n)| format!("#{n}")),
                "@&" => dir
                    .roles()
                    .into_iter()
                    .find(|(_, i)| *i == id)
                    .map(|(n, _)| format!("@{n}")),
                _ => guild_members(id).map(|n| format!("@{n}")),
            };
            name.unwrap_or_else(|| c[0].to_owned())
        })
        .into_owned()
}
