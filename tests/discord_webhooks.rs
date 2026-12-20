use std::collections::VecDeque;
use std::sync::Mutex;

use wowchat::discord::send::relay_mentions;
use wowchat::discord::webhooks::{ApiError, Hook, RelayOutcome, WebhookApi, WebhookPool, classify};

const SELF_ID: u64 = 7;

#[derive(Default)]
struct Fake {
    listed: Vec<Hook>,
    list_error: Option<ApiError>,
    executes: Mutex<VecDeque<Result<(), ApiError>>>,
    calls: Mutex<Vec<String>>,
    next_id: Mutex<u64>,
}

impl Fake {
    fn log(&self, call: String) {
        if let Ok(mut c) = self.calls.lock() {
            c.push(call);
        }
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().map(|c| c.clone()).unwrap_or_default()
    }
}

impl WebhookApi for Fake {
    async fn list(&self, channel: u64) -> Result<Vec<Hook>, ApiError> {
        tokio::task::yield_now().await;
        self.log(format!("list {channel}"));
        if let Some(e) = &self.list_error {
            return Err(e.clone());
        }
        Ok(self.listed.clone())
    }

    async fn create(&self, channel: u64, name: &str) -> Result<Hook, ApiError> {
        tokio::task::yield_now().await;
        self.log(format!("create {channel} {name}"));
        let id = self.next_id.lock().map(|mut n| {
            *n += 1;
            100 + *n
        });
        Ok(hook(id.unwrap_or(0), name, Some(SELF_ID)))
    }

    async fn execute(
        &self,
        hook: &Hook,
        username: &str,
        avatar_url: Option<&str>,
        text: &str,
    ) -> Result<(), ApiError> {
        tokio::task::yield_now().await;
        self.log(format!("execute {} {username} {avatar_url:?} {text}", hook.id));
        self.executes
            .lock()
            .ok()
            .and_then(|mut q| q.pop_front())
            .unwrap_or(Ok(()))
    }
}

fn hook(id: u64, name: &str, owner_id: Option<u64>) -> Hook {
    Hook {
        id,
        token: format!("t{id}"),
        name: name.to_owned(),
        owner_id,
    }
}

async fn relay(pool: &mut WebhookPool, api: &Fake) -> RelayOutcome {
    pool.relay(api, 5, "Baesic", Some("https://x/mage.png"), "hi")
        .await
}

#[tokio::test]
async fn reuses_own_webhook() {
    let api = Fake {
        listed: vec![hook(1, "WoWChat", Some(99)), hook(2, "WoWChat", Some(SELF_ID))],
        ..Fake::default()
    };
    let mut pool = WebhookPool::new(SELF_ID);
    assert_eq!(relay(&mut pool, &api).await, RelayOutcome::Sent);
    assert_eq!(relay(&mut pool, &api).await, RelayOutcome::Sent);
    assert_eq!(
        api.calls(),
        [
            "list 5",
            "execute 2 Baesic Some(\"https://x/mage.png\") hi",
            "execute 2 Baesic Some(\"https://x/mage.png\") hi"
        ]
    );
}

#[tokio::test]
async fn creates_when_missing() {
    let api = Fake {
        listed: vec![hook(1, "Other", Some(SELF_ID))],
        ..Fake::default()
    };
    let mut pool = WebhookPool::new(SELF_ID);
    assert_eq!(relay(&mut pool, &api).await, RelayOutcome::Sent);
    assert_eq!(api.calls()[..2], ["list 5", "create 5 WoWChat"]);
    assert!(api.calls()[2].starts_with("execute 101 "));
}

#[tokio::test]
async fn forbidden_falls_back_and_warns_once() {
    let api = Fake {
        list_error: Some(ApiError::Forbidden),
        ..Fake::default()
    };
    let mut pool = WebhookPool::new(SELF_ID);
    assert_eq!(relay(&mut pool, &api).await, RelayOutcome::Fallback);
    assert_eq!(relay(&mut pool, &api).await, RelayOutcome::Fallback);
    assert_eq!(api.calls(), ["list 5"], "the channel is not asked again");
}

#[tokio::test]
async fn hidden_channel_falls_back_and_is_not_asked_again() {
    let api = Fake {
        list_error: Some(ApiError::NoAccess),
        ..Fake::default()
    };
    let mut pool = WebhookPool::new(SELF_ID);
    assert_eq!(relay(&mut pool, &api).await, RelayOutcome::Fallback);
    assert_eq!(relay(&mut pool, &api).await, RelayOutcome::Fallback);
    assert_eq!(api.calls(), ["list 5"]);
}

#[test]
fn missing_access_is_told_apart_from_missing_permissions() {
    assert_eq!(classify(403, Some(50001)), ApiError::NoAccess);
    assert_eq!(classify(403, Some(50013)), ApiError::Forbidden);
    assert_eq!(classify(403, None), ApiError::Forbidden);
    assert_eq!(classify(404, Some(10015)), ApiError::NotFound);
    assert_eq!(classify(500, None), ApiError::Other("status 500".into()));
}

#[tokio::test]
async fn deleted_webhook_is_recreated_once() {
    let api = Fake {
        listed: vec![hook(2, "WoWChat", Some(SELF_ID))],
        executes: Mutex::new([Err(ApiError::NotFound), Ok(())].into()),
        ..Fake::default()
    };
    let mut pool = WebhookPool::new(SELF_ID);
    assert_eq!(relay(&mut pool, &api).await, RelayOutcome::Sent);
    let calls = api.calls();
    assert_eq!(calls.len(), 4);
    assert_eq!(calls[2], "create 5 WoWChat");
    assert!(calls[3].starts_with("execute 101 "));
    assert!(!pool.own_ids().contains(&2));

    let api = Fake {
        listed: vec![hook(2, "WoWChat", Some(SELF_ID))],
        executes: Mutex::new([Err(ApiError::NotFound), Err(ApiError::NotFound)].into()),
        ..Fake::default()
    };
    let mut pool = WebhookPool::new(SELF_ID);
    assert_eq!(relay(&mut pool, &api).await, RelayOutcome::Fallback);
}

#[tokio::test]
async fn own_ids_contains_created_hook() {
    let api = Fake::default();
    let mut pool = WebhookPool::new(SELF_ID);
    assert!(pool.own_ids().is_empty());
    relay(&mut pool, &api).await;
    assert!(pool.own_ids().contains(&101));
}

#[test]
fn relay_mentions_are_users_only() {
    let json = serde_json::to_string(&relay_mentions()).unwrap_or_default();
    assert_eq!(json, r#"{"parse":["users"]}"#);
}
