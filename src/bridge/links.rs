//! Item, spell, quest, achievement and trade links → Markdown links (MessageResolver.scala).

use std::collections::HashMap;
use std::hash::BuildHasher;

use regex::Regex;

use crate::config::Expansion;

const ITEM: &str = r"\|.+?\|Hitem:(\d+):.+?\|h\[(.+?)\]\|h\|r";
const QUEST: &str = r"\|.+?\|Hquest:(\d+):.+?\|h\[(.+?)\]\|h\|r";
const ACHIEVEMENT: &str = r"\|.+?\|Hachievement:(\d+):.+?\|h\[(.+?)\]\|h\|r";
const SPELL_VANILLA: &str = r"\|.+?\|(?:Hspell|Henchant)?:(\d+).*?\|h\[(.+?)\]\|h\|r";
const SPELL: &str = r"\|.+?\|(?:Hspell|Henchant|Htalent)?:(\d+).*?\|h\[(.+?)\]\|h\|r";
const TRADE: &str = r"\|Htrade:(\d+):.+?\|h\[(.+?)\]\|h";
const TRADE_MOP: &str = r"\|Htrade:.+?:(\d+):.+?\|h\[(.+?)\]\|h";

pub struct LinkResolver {
    rules: Vec<(&'static str, Regex)>,
    site: String,
    templates: HashMap<String, String>,
}

impl LinkResolver {
    #[must_use]
    pub fn new<S: BuildHasher>(
        expansion: Expansion,
        item_database: Option<&str>,
        link_urls: &HashMap<String, String, S>,
    ) -> Self {
        let (table, default_site): (&[(&'static str, &str)], &str) = match expansion {
            Expansion::Vanilla => (
                &[("item", ITEM), ("spell", SPELL_VANILLA), ("quest", QUEST)],
                "http://classicdb.ch",
            ),
            Expansion::Tbc => (
                &[("item", ITEM), ("spell", SPELL), ("quest", QUEST)],
                "http://tbc-twinhead.twinstar.cz",
            ),
            Expansion::Wotlk | Expansion::Cataclysm => (
                &[
                    ("item", ITEM),
                    ("spell", SPELL),
                    ("quest", QUEST),
                    ("achievement", ACHIEVEMENT),
                    ("spell", TRADE),
                ],
                if expansion == Expansion::Wotlk {
                    "http://wotlk-twinhead.twinstar.cz"
                } else {
                    "https://cata-twinhead.twinstar.cz/"
                },
            ),
            Expansion::Mop => (
                &[
                    ("item", ITEM),
                    ("spell", SPELL),
                    ("quest", QUEST),
                    ("achievement", ACHIEVEMENT),
                    ("spell", TRADE_MOP),
                ],
                "http://mop-shoot.tauri.hu",
            ),
        };
        let rules = table
            .iter()
            .filter_map(|(kind, pattern)| Regex::new(pattern).ok().map(|r| (*kind, r)))
            .collect();
        let site = item_database
            .filter(|s| !s.is_empty())
            .unwrap_or(default_site)
            .to_owned();
        Self {
            rules,
            site,
            templates: link_urls.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        }
    }

    #[must_use]
    pub fn url(&self, kind: &str, id: &str) -> String {
        self.templates
            .get(kind)
            .map_or_else(|| format!("{}?{kind}={id}", self.site), |t| t.replace("{id}", id))
    }

    #[must_use]
    pub fn resolve(&self, message: &str) -> String {
        let mut out = message.to_owned();
        for (kind, regex) in &self.rules {
            out = regex
                .replace_all(&out, |c: &regex::Captures<'_>| {
                    format!("[[{}]]({})", &c[2], self.url(kind, &c[1]))
                })
                .into_owned();
        }
        out
    }
}
