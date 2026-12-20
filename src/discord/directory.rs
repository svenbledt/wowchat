//! The bridge's view of the Discord server, read from the gateway cache.

use std::sync::Arc;

use twilight_cache_inmemory::InMemoryCache;
use twilight_model::channel::ChannelType;
use twilight_model::guild::Permissions;
use twilight_model::id::Id;

use super::{Directory, Names};

pub struct CacheDirectory {
    cache: Arc<InMemoryCache>,
    self_id: u64,
}

impl CacheDirectory {
    #[must_use]
    pub fn new(cache: Arc<InMemoryCache>, self_id: u64) -> Self {
        Self { cache, self_id }
    }
}

impl Directory for CacheDirectory {
    fn text_channels(&self) -> Vec<(u64, String)> {
        self.cache
            .iter()
            .channels()
            .filter(|c| matches!(c.kind, ChannelType::GuildText | ChannelType::GuildAnnouncement))
            .filter_map(|c| Some((c.id.get(), c.name.clone()?)))
            .collect()
    }

    fn channel_members(&self, channel_id: u64) -> (Names, Names) {
        let (mut names, mut usernames) = (Vec::new(), Vec::new());
        let Some(channel_id) = Id::new_checked(channel_id) else {
            return (names, usernames);
        };
        let Some(guild_id) = self.cache.channel(channel_id).and_then(|c| c.guild_id) else {
            return (names, usernames);
        };
        let Some(ids) = self.cache.guild_members(guild_id).map(|m| m.clone()) else {
            return (names, usernames);
        };
        let permissions = self.cache.permissions();
        for user_id in ids {
            if user_id.get() == self.self_id
                || !permissions
                    .in_channel(user_id, channel_id)
                    .is_ok_and(|p| p.contains(Permissions::VIEW_CHANNEL))
            {
                continue;
            }
            let Some(user) = self.cache.user(user_id) else {
                continue;
            };
            let nick = self
                .cache
                .member(guild_id, user_id)
                .and_then(|m| m.nick().map(str::to_owned));
            let display = nick
                .or_else(|| user.global_name.clone())
                .unwrap_or_else(|| user.name.clone());
            names.push((display, user_id.get()));
            usernames.push((user.name.clone(), user_id.get()));
        }
        (names, usernames)
    }

    fn roles(&self) -> Names {
        self.cache
            .iter()
            .roles()
            .filter(|r| r.id.cast() != r.guild_id())
            .map(|r| (r.name.clone(), r.id.get()))
            .collect()
    }

    fn emoji(&self, lower_name: &str) -> Option<(u64, bool)> {
        self.cache
            .iter()
            .emojis()
            .find(|e| e.name().eq_ignore_ascii_case(lower_name))
            .map(|e| (e.id().get(), e.animated()))
    }

    fn bot_avatar_url(&self) -> Option<String> {
        let user = self.cache.current_user()?;
        let hash = user.avatar?;
        Some(format!(
            "https://cdn.discordapp.com/avatars/{}/{hash}.png",
            user.id
        ))
    }
}
