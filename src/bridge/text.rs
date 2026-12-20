//! Message formatting and splitting (Discord.scala: `splitUpByLength`, `splitUpMessageToWow`,
//! `shouldSendDirectly`; MessageResolver.scala: `stripColorCoding`).

use std::collections::HashSet;
use std::hash::BuildHasher;
use std::sync::LazyLock;

use regex::Regex;

const DISCORD_MAX_CHARS: usize = 2000;
const WOW_MAX_BYTES: usize = 255;

#[must_use]
pub fn apply_format(format: &str, time: &str, user: &str, message: &str, target: &str) -> String {
    format
        .replace("%time", time)
        .replace("%user", user)
        .replace("%message", message)
        .replace("%target", target)
}

#[must_use]
pub fn now_hms() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

#[must_use]
pub fn escape_markdown(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '`' | '*' | '_' | '~') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

static COLORED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\|c[0-9a-fA-F]{8}(.*?)\|r").unwrap_or_else(|_| unreachable!("fixed pattern"))
});
static COLOR_START: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\|c[0-9a-fA-F]{8}").unwrap_or_else(|_| unreachable!("fixed pattern")));

#[must_use]
pub fn strip_color_coding(s: &str) -> String {
    let pass1 = COLORED.replace_all(s, |c: &regex::Captures<'_>| c[1].to_owned());
    COLOR_START.replace_all(&pass1, "").into_owned()
}

/// Scala `splitUpByLength`: pieces within `fits`, cut after the last space of the window (the
/// space is dropped) or hard at the window's end.
fn split_by(message: &str, fits: impl Fn(&str) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = message;
    while !fits(rest) {
        let mut end = 0;
        for (i, c) in rest.char_indices() {
            let next = i + c.len_utf8();
            if !fits(&rest[..next]) {
                break;
            }
            end = next;
        }
        if end == 0 {
            end = rest.chars().next().map_or(rest.len(), char::len_utf8);
        }
        let window = &rest[..end];
        if let Some(space) = window.rfind(' ') {
            out.push(window[..space].to_owned());
            rest = &rest[space + 1..];
        } else {
            out.push(window.to_owned());
            rest = &rest[end..];
        }
    }
    if !rest.is_empty() {
        out.push(rest.to_owned());
    }
    out
}

#[must_use]
pub fn split_for_discord(s: &str) -> Vec<String> {
    split_by(s, |p| p.chars().count() <= DISCORD_MAX_CHARS)
}

/// Discord→WoW lines: each formatted piece fits the server's 255-byte limit; a piece that would
/// start with `.` gets a leading space so it is never run as a server command.
#[must_use]
pub fn split_for_wow(format: &str, time: &str, name: &str, message: &str) -> Vec<String> {
    let overhead = apply_format(format, time, name, "", "").len();
    let budget = WOW_MAX_BYTES.saturating_sub(overhead);
    split_by(message, |p| p.len() <= budget)
        .into_iter()
        .map(|piece| {
            let formatted = apply_format(format, time, name, &piece, "");
            if formatted.starts_with('.') {
                format!(" {formatted}")
            } else {
                formatted
            }
        })
        .collect()
}

/// In webhook mode the name is the webhook's display name, so a leading `[%user]: ` goes.
#[must_use]
pub fn webhook_format(format: &str) -> String {
    format
        .strip_prefix("[%user]: ")
        .or_else(|| format.strip_prefix("[%user] "))
        .unwrap_or(format)
        .to_owned()
}

#[must_use]
pub fn should_send_directly<S: BuildHasher>(
    message: &str,
    enabled: bool,
    whitelist: &HashSet<String, S>,
) -> bool {
    let Some(rest) = message.strip_prefix('.') else {
        return false;
    };
    let rest = rest.to_lowercase();
    enabled
        && (whitelist.is_empty()
            || whitelist.contains(&rest)
            || whitelist
                .iter()
                .filter_map(|item| item.strip_suffix('*'))
                .any(|prefix| rest.starts_with(&prefix.to_lowercase())))
}
