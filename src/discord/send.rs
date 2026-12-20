//! Bot messages and the mention rules every relayed message uses.

use tracing::error;
use twilight_http::Client;
use twilight_model::channel::message::{AllowedMentions, MentionType, MessageFlags};
use twilight_model::id::Id;

use super::cards::Card;

/// Tags resolved from WoW may ping users; roles, `@everyone` and `@here` never ping.
#[must_use]
pub fn relay_mentions() -> AllowedMentions {
    AllowedMentions {
        parse: vec![MentionType::Users],
        ..AllowedMentions::default()
    }
}

pub async fn post(http: &Client, channel_id: u64, text: &str) {
    let Some(channel) = Id::new_checked(channel_id) else {
        return;
    };
    let mentions = relay_mentions();
    for part in crate::bridge::text::split_for_discord(text) {
        let request = http
            .create_message(channel)
            .content(&part)
            .allowed_mentions(Some(&mentions));
        if let Err(e) = request.await {
            error!("Discord post to {channel_id} failed: {e}: {part}");
        }
    }
}

pub async fn cards(http: &Client, channel_id: u64, cards: &[Card]) {
    let Some(channel) = Id::new_checked(channel_id) else {
        return;
    };
    let mentions = relay_mentions();
    for card in cards {
        let request = http
            .create_message(channel)
            .flags(MessageFlags::IS_COMPONENTS_V2)
            .components(std::slice::from_ref(card))
            .allowed_mentions(Some(&mentions));
        if let Err(e) = request.await {
            error!("Discord card post to {channel_id} failed: {e}");
        }
    }
}
