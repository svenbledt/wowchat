//! One `WoWChat` webhook per channel, so each character posts under its own name and icon.

use std::collections::{HashMap, HashSet};
use std::future::Future;

use thiserror::Error;
use tracing::{error, info, warn};
use twilight_http::Client;
use twilight_model::id::Id;

use super::send::relay_mentions;

const HOOK_NAME: &str = "WoWChat";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hook {
    pub id: u64,
    pub token: String,
    pub name: String,
    pub owner_id: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ApiError {
    #[error("missing permission")]
    Forbidden,
    #[error("missing access")]
    NoAccess,
    #[error("not found")]
    NotFound,
    #[error("{0}")]
    Other(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayOutcome {
    Sent,
    Fallback,
}

pub trait WebhookApi {
    fn list(&self, channel: u64) -> impl Future<Output = Result<Vec<Hook>, ApiError>> + Send;
    fn create(&self, channel: u64, name: &str) -> impl Future<Output = Result<Hook, ApiError>> + Send;
    fn execute(
        &self,
        hook: &Hook,
        username: &str,
        avatar_url: Option<&str>,
        text: &str,
    ) -> impl Future<Output = Result<(), ApiError>> + Send;
}

pub struct WebhookPool {
    self_id: u64,
    hooks: HashMap<u64, Hook>,
    fallback: HashSet<u64>,
    own: HashSet<u64>,
}

impl WebhookPool {
    #[must_use]
    pub fn new(self_id: u64) -> Self {
        Self {
            self_id,
            hooks: HashMap::new(),
            fallback: HashSet::new(),
            own: HashSet::new(),
        }
    }

    #[must_use]
    pub const fn own_ids(&self) -> &HashSet<u64> {
        &self.own
    }

    pub async fn relay(
        &mut self,
        api: &impl WebhookApi,
        channel: u64,
        username: &str,
        avatar_url: Option<&str>,
        text: &str,
    ) -> RelayOutcome {
        if self.fallback.contains(&channel) {
            return RelayOutcome::Fallback;
        }
        let hook = match self.hooks.get(&channel) {
            Some(h) => h.clone(),
            None => match self.find_or_create(api, channel).await {
                Some(h) => h,
                None => return RelayOutcome::Fallback,
            },
        };
        match api.execute(&hook, username, avatar_url, text).await {
            Ok(()) => return RelayOutcome::Sent,
            Err(ApiError::NotFound) => {
                warn!("The webhook in channel {channel} was deleted; creating a new one");
                self.forget(channel, hook.id);
            }
            Err(e) => {
                error!("Webhook post to {channel} failed: {e}: {text}");
                return RelayOutcome::Fallback;
            }
        }
        let Some(hook) = self.create(api, channel).await else {
            return RelayOutcome::Fallback;
        };
        info!("Created a new webhook in channel {channel}");
        match api.execute(&hook, username, avatar_url, text).await {
            Ok(()) => RelayOutcome::Sent,
            Err(e) => {
                error!("Webhook post to {channel} failed: {e}: {text}");
                RelayOutcome::Fallback
            }
        }
    }

    async fn find_or_create(&mut self, api: &impl WebhookApi, channel: u64) -> Option<Hook> {
        match api.list(channel).await {
            Ok(hooks) => {
                let own = hooks
                    .into_iter()
                    .find(|h| h.name == HOOK_NAME && h.owner_id == Some(self.self_id));
                match own {
                    Some(hook) => Some(self.remember(channel, hook)),
                    None => self.create(api, channel).await,
                }
            }
            Err(e) => {
                self.failed(channel, &e);
                None
            }
        }
    }

    async fn create(&mut self, api: &impl WebhookApi, channel: u64) -> Option<Hook> {
        match api.create(channel, HOOK_NAME).await {
            Ok(hook) => Some(self.remember(channel, hook)),
            Err(e) => {
                self.failed(channel, &e);
                None
            }
        }
    }

    fn remember(&mut self, channel: u64, hook: Hook) -> Hook {
        self.own.insert(hook.id);
        self.hooks.insert(channel, hook.clone());
        hook
    }

    fn forget(&mut self, channel: u64, hook_id: u64) {
        self.hooks.remove(&channel);
        self.own.remove(&hook_id);
    }

    fn failed(&mut self, channel: u64, e: &ApiError) {
        match e {
            ApiError::Forbidden => {
                warn!("Missing Manage Webhooks in channel {channel}; posting as the bot");
                self.fallback.insert(channel);
            }
            ApiError::NoAccess => {
                warn!("The bot cannot see channel {channel}; grant it View Channel");
                self.fallback.insert(channel);
            }
            _ => error!("Webhook setup in channel {channel} failed: {e}"),
        }
    }
}

/// Maps an HTTP status and Discord's JSON error code; 50001 is Missing Access.
#[must_use]
pub fn classify(status: u16, code: Option<u64>) -> ApiError {
    match (status, code) {
        (403, Some(50001)) => ApiError::NoAccess,
        (403, _) => ApiError::Forbidden,
        (404, _) => ApiError::NotFound,
        _ => ApiError::Other(format!("status {status}")),
    }
}

fn api_error(e: &twilight_http::Error) -> ApiError {
    use twilight_http::api_error::ApiError as Body;
    if let twilight_http::error::ErrorType::Response { status, error, .. } = e.kind() {
        let code = match error {
            Body::General(g) => Some(g.code),
            _ => None,
        };
        match classify(status.get(), code) {
            ApiError::Other(_) => {}
            known => return known,
        }
    }
    ApiError::Other(e.to_string())
}

fn channel_id(channel: u64) -> Result<Id<twilight_model::id::marker::ChannelMarker>, ApiError> {
    Id::new_checked(channel).ok_or(ApiError::NotFound)
}

fn to_hook(w: twilight_model::channel::Webhook) -> Option<Hook> {
    Some(Hook {
        id: w.id.get(),
        token: w.token?,
        name: w.name.unwrap_or_default(),
        owner_id: w.user.map(|u| u.id.get()),
    })
}

impl WebhookApi for Client {
    async fn list(&self, channel: u64) -> Result<Vec<Hook>, ApiError> {
        let response = self
            .channel_webhooks(channel_id(channel)?)
            .await
            .map_err(|e| api_error(&e))?;
        let hooks = response
            .models()
            .await
            .map_err(|e| ApiError::Other(e.to_string()))?;
        Ok(hooks.into_iter().filter_map(to_hook).collect())
    }

    async fn create(&self, channel: u64, name: &str) -> Result<Hook, ApiError> {
        let response = self
            .create_webhook(channel_id(channel)?, name)
            .await
            .map_err(|e| api_error(&e))?;
        let hook = response
            .model()
            .await
            .map_err(|e| ApiError::Other(e.to_string()))?;
        to_hook(hook).ok_or_else(|| ApiError::Other("created webhook has no token".to_owned()))
    }

    async fn execute(
        &self,
        hook: &Hook,
        username: &str,
        avatar_url: Option<&str>,
        text: &str,
    ) -> Result<(), ApiError> {
        let id = Id::new_checked(hook.id).ok_or(ApiError::NotFound)?;
        let mentions = relay_mentions();
        let mut request = self
            .execute_webhook(id, &hook.token)
            .username(username)
            .content(text)
            .allowed_mentions(Some(&mentions));
        if let Some(url) = avatar_url {
            request = request.avatar_url(url);
        }
        request.await.map(|_| ()).map_err(|e| api_error(&e))
    }
}
