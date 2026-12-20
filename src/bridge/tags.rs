//! `@name` tags in WoW chat → Discord mentions (MessageResolver.scala `resolveTags`).

use std::sync::LazyLock;

use regex::Regex;

static QUOTED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""@(.+?)""#).unwrap_or_else(|_| unreachable!("fixed pattern")));
static BARE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"@([\w.]+)").unwrap_or_else(|_| unreachable!("fixed pattern")));

/// Scala `resolveTagMatcher`: (name, mention id), the id prefixed with `&` for roles.
fn matcher(names: &[(String, u64)], tag: &str, role: bool) -> Vec<(String, String)> {
    let tag = tag.to_lowercase();
    if tag == "here" {
        return Vec::new();
    }
    let initial: Vec<&(String, u64)> = names
        .iter()
        .filter(|(n, _)| n.to_lowercase().contains(&tag))
        .collect();
    let chosen = if initial.len() > 1 && !tag.contains(' ') {
        if let Some(exact) = initial.iter().find(|(n, _)| n.to_lowercase() == tag) {
            vec![*exact]
        } else {
            let words: Vec<&(String, u64)> = initial
                .iter()
                .copied()
                .filter(|(n, _)| {
                    n.to_lowercase()
                        .split(|c: char| !c.is_alphanumeric() && c != '_')
                        .any(|w| w == tag)
                })
                .collect();
            if words.is_empty() { initial } else { words }
        }
    } else {
        initial
    };
    chosen
        .into_iter()
        .map(|(n, id)| (n.clone(), if role { format!("&{id}") } else { id.to_string() }))
        .collect()
}

/// Resolves tags against display names, then usernames, then roles. Returns the text and the
/// messages to send back for tags that matched more than one name.
#[must_use]
pub fn resolve(
    message: &str,
    members: &[(String, u64)],
    usernames: &[(String, u64)],
    roles: &[(String, u64)],
) -> (String, Vec<String>) {
    let mut errors = Vec::new();
    let mut out = message.to_owned();
    for (regex, bare) in [(&*QUOTED, false), (&*BARE, true)] {
        let input = out.clone();
        out = regex
            .replace_all(&out, |c: &regex::Captures<'_>| {
                let whole = &c[0];
                let start = c.get(0).map_or(0, |m| m.start());
                if bare && input[..start].ends_with('<') {
                    return whole.to_owned();
                }
                let tag = &c[1];
                let mut matches: Vec<(String, String)> = Vec::new();
                for (names, role) in [(members, false), (usernames, false), (roles, true)] {
                    let found = matcher(names, tag, role);
                    if matches.is_empty() {
                        matches = found;
                    } else if matches.len() > 1 {
                        matches.extend(found);
                    }
                }
                match matches.len() {
                    1 => format!("<@{}>", matches[0].1),
                    2..=4 => {
                        let names: Vec<&str> = matches.iter().map(|(n, _)| n.as_str()).collect();
                        errors.push(format!(
                            "Your tag @{tag} matches multiple channel members: {}. Be more specific in your tag!",
                            names.join(", ")
                        ));
                        whole.to_owned()
                    }
                    0 => whole.to_owned(),
                    _ => {
                        errors.push(format!(
                            "Your tag @{tag} matches too many channel members. Be more specific in your tag!"
                        ));
                        whole.to_owned()
                    }
                }
            })
            .into_owned();
    }
    (out, errors)
}
