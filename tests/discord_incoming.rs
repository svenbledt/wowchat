use std::collections::HashSet;

use twilight_model::channel::Message;
use wowchat::discord::incoming::{content_display, to_incoming};
use wowchat::discord::{Directory, Names};

struct FakeDirectory;

impl Directory for FakeDirectory {
    fn text_channels(&self) -> Vec<(u64, String)> {
        vec![(5, "general".to_owned())]
    }
    fn channel_members(&self, _channel_id: u64) -> (Names, Names) {
        (Vec::new(), Vec::new())
    }
    fn roles(&self) -> Vec<(String, u64)> {
        vec![("Officers".to_owned(), 9)]
    }
    fn emoji(&self, lower_name: &str) -> Option<(u64, bool)> {
        (lower_name == "pepe").then_some((77, false))
    }
    fn bot_avatar_url(&self) -> Option<String> {
        None
    }
}

fn fixture(name: &str) -> Message {
    let path = format!(
        "{}/tests/fixtures/discord/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    match serde_json::from_str(&text) {
        Ok(m) => m,
        Err(e) => panic!("{path}: {e}"),
    }
}

const SELF_ID: u64 = 42;

#[test]
fn only_member_messages_in_text_channels_are_kept() {
    let hooks = HashSet::from([800]);
    let kept: Vec<&str> = ["plain", "reply", "webhook", "self", "thread"]
        .into_iter()
        .filter(|n| to_incoming(&fixture(n), SELF_ID, &hooks, &FakeDirectory).is_some())
        .collect();
    assert_eq!(kept, ["plain", "reply"]);
}

#[test]
fn plain_message_fields() {
    let hooks = HashSet::new();
    let Some(m) = to_incoming(&fixture("plain"), SELF_ID, &hooks, &FakeDirectory) else {
        panic!("plain message dropped");
    };
    assert_eq!(m.channel_id, 5);
    assert_eq!(m.channel_name, "general");
    assert_eq!(m.author_name, "Trojan");
    assert_eq!(m.text, "hi @Troll Lord");
    assert_eq!(
        m.attachments,
        ["https://cdn.discordapp.com/attachments/5/900/a.png"]
    );
    assert_eq!(m.reply_to, None);
}

#[test]
fn reply_to_our_webhook_names_the_character() {
    let hooks = HashSet::from([800]);
    let m = to_incoming(&fixture("reply"), SELF_ID, &hooks, &FakeDirectory);
    assert_eq!(m.and_then(|m| m.reply_to).as_deref(), Some("Baesic"));
    let m = to_incoming(&fixture("reply"), SELF_ID, &HashSet::new(), &FakeDirectory);
    assert_eq!(m.and_then(|m| m.reply_to), None, "someone else's webhook");
}

#[test]
fn mentions_display_as_names() {
    let names = |id: u64| (id == 1).then(|| "Trojan".to_owned());
    assert_eq!(
        content_display("<@1> hi <@&9> <#5> <:pepe:77>", &FakeDirectory, names),
        "@Trojan hi @Officers #general :pepe:"
    );
    assert_eq!(
        content_display("<@!1> <a:dance:78> <@3> <#8>", &FakeDirectory, names),
        "@Trojan :dance: <@3> <#8>"
    );
}
