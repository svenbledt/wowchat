use wowchat::bridge::filters::Filters;
use wowchat::bridge::{emoji, tags};
use wowchat::config::FiltersConfig;

fn defaults() -> FiltersConfig {
    FiltersConfig {
        enabled: true,
        patterns: vec![
            ".*(?i)(?=.*g.?ld)(?=.*level)(?=.*item).*$".to_owned(),
            ".*(?=.*>>)(?=.*<<).*$".to_owned(),
        ],
    }
}

#[test]
fn unicode_emoji_become_wow_emoticons() {
    assert_eq!(emoji::to_wow("👍🏽 ❤️ 😄"), "+1 <3 :D");
    assert_eq!(emoji::to_wow("plain text :)"), "plain text :)");
    assert_eq!(emoji::to_wow("😴"), "Zzz");
    assert_eq!(emoji::to_wow("🦄"), ":unicorn:");
}

#[test]
fn custom_emoji_resolve() {
    let lookup = |n: &str| match n {
        "pepe" => Some((77, false)),
        "dance" => Some((78, true)),
        _ => None,
    };
    assert_eq!(
        emoji::resolve_custom("gg :pepe: and :PEPE: :nope: :dance:", lookup),
        "gg <:pepe:77> and <:PEPE:77> :nope: <a:dance:78>"
    );
    assert_eq!(emoji::resolve_custom("at 12:30:45", lookup), "at 12:30:45");
}

#[test]
fn default_filters_match_like_java() {
    let global = defaults();
    let f = Filters::new(Some(&global), std::iter::empty());
    assert!(f.matches(None, "Selling GOLD and LEVEL boosts, any ITEM"));
    assert!(f.matches(None, ">> join <<"));
    assert!(!f.matches(None, "hello"));
    let off = FiltersConfig {
        enabled: false,
        patterns: vec![".*".to_owned()],
    };
    let f = Filters::new(Some(&global), [&off]);
    assert!(
        !f.matches(Some(&off), ">> join <<"),
        "a local config replaces the global one"
    );
}

#[test]
fn invalid_filter_is_skipped() {
    let bad = FiltersConfig {
        enabled: true,
        patterns: vec!["([".to_owned(), "spam".to_owned()],
    };
    let f = Filters::new(Some(&bad), std::iter::empty());
    assert!(f.matches(None, "spam"));
    assert!(!f.matches(None, "ham"));
}

type Names = Vec<(String, u64)>;

fn people() -> (Names, Names, Names) {
    let s = |v: &[(&str, u64)]| v.iter().map(|(n, i)| ((*n).to_owned(), *i)).collect::<Vec<_>>();
    (
        s(&[("Trojan", 1), ("Troll Lord", 2)]),
        s(&[("trojan_", 1), ("trolllord", 2)]),
        s(&[("Officers", 9)]),
    )
}

#[test]
fn tags_resolve_like_scala() {
    let (m, u, r) = people();
    let t = |s: &str| tags::resolve(s, &m, &u, &r);
    assert_eq!(t("@Trojan hi"), ("<@1> hi".to_owned(), vec![]));
    assert_eq!(t("\"@Troll Lord\" hey"), ("<@2> hey".to_owned(), vec![]));
    assert_eq!(t("@Officers"), ("<@&9>".to_owned(), vec![]));
    assert_eq!(t("@here"), ("@here".to_owned(), vec![]));
    assert_eq!(t("@nobody"), ("@nobody".to_owned(), vec![]));
    assert_eq!(
        t("@tro"),
        (
            "@tro".to_owned(),
            vec![
                "Your tag @tro matches multiple channel members: Trojan, Troll Lord, trojan_, trolllord. Be more specific in your tag!"
                    .to_owned()
            ]
        )
    );
}

#[test]
fn tags_too_many() {
    let m: Vec<(String, u64)> = (1..=5).map(|i| (format!("Al{i}"), i)).collect();
    let (out, errors) = tags::resolve("@al", &m, &[], &[]);
    assert_eq!(out, "@al");
    assert_eq!(
        errors,
        ["Your tag @al matches too many channel members. Be more specific in your tag!"]
    );
}

#[test]
fn resolved_mention_is_not_retagged() {
    let m = vec![("2".to_owned(), 7)];
    let (out, _) = tags::resolve("<@2> hi", &m, &[], &[]);
    assert_eq!(out, "<@2> hi");
}
