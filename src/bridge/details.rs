//! Details! damage-meter reports, collected line by line and posted as one card (DetailsReports.scala).

use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use fancy_regex::Regex;

use crate::discord::cards::{self, Card};

/// Chat type and lowercase channel name, as routes are keyed.
pub type Key = (u8, Option<String>);

/// The addon sends one line at a time under chat throttling: wait until its sender goes quiet.
const IDLE_FLUSH: Duration = Duration::from_millis(5000);
const MAX_ROWS: usize = 40;
const MAX_LIST_TEXT: usize = 3500;

#[expect(clippy::unwrap_used, reason = "constant patterns")]
static HEADER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*Details!\s*:?\s+(.+?)\s*$").unwrap());
#[expect(clippy::unwrap_used, reason = "constant patterns")]
static HEADER_PARTS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.+?)(?:\s+for\s+(.+?))?(?:\s*\[([^\]]+)\])?$").unwrap());
#[expect(clippy::unwrap_used, reason = "constant patterns")]
static ROW_START: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\d+\.\s+\S.*$").unwrap());
#[expect(clippy::unwrap_used, reason = "constant patterns")]
static ROW: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(\d+)\.\s+(.+?)(?:\s+\.+)?\s+(\d[\d.,]*\s*[KkMmBbGg]?)(?:\s*\((.*)\))?\s*$").unwrap()
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub key: Key,
    pub sender: String,
    pub header: String,
    pub rows: Vec<String>,
}

/// What to do with an offered line: post `flushed` first, then relay the line unless swallowed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub flushed: Option<Report>,
    pub swallow: bool,
}

#[derive(Debug, Default)]
pub struct Collector {
    pending: HashMap<(Key, String), (Report, Instant)>,
}

fn is_match(re: &Regex, text: &str) -> bool {
    re.is_match(text).unwrap_or(false)
}

impl Collector {
    pub fn offer(&mut self, key: &Key, sender: &str, text: &str, now: Instant) -> Offer {
        let id = (key.clone(), sender.to_owned());
        if is_match(&HEADER, text) {
            let report = Report {
                key: key.clone(),
                sender: sender.to_owned(),
                header: text.trim().to_owned(),
                rows: Vec::new(),
            };
            let flushed = self.pending.insert(id, (report, now)).map(|(r, _)| r);
            return Offer {
                flushed,
                swallow: true,
            };
        }
        match self.pending.get_mut(&id) {
            Some((report, last)) if report.rows.len() < MAX_ROWS && is_match(&ROW_START, text) => {
                report.rows.push(text.trim().to_owned());
                *last = now;
                Offer {
                    flushed: None,
                    swallow: true,
                }
            }
            Some(_) => Offer {
                flushed: self.pending.remove(&id).map(|(r, _)| r),
                swallow: false,
            },
            None => Offer {
                flushed: None,
                swallow: false,
            },
        }
    }

    /// Reports whose sender has been quiet long enough.
    pub fn due(&mut self, now: Instant) -> Vec<Report> {
        let quiet: Vec<(Key, String)> = self
            .pending
            .iter()
            .filter(|(_, (_, last))| now.duration_since(*last) >= IDLE_FLUSH)
            .map(|(id, _)| id.clone())
            .collect();
        quiet
            .into_iter()
            .filter_map(|id| self.pending.remove(&id))
            .map(|(r, _)| r)
            .collect()
    }
}

/// Header and rows, for the log and the filters.
#[must_use]
pub fn plain_text(r: &Report) -> String {
    std::iter::once(r.header.as_str())
        .chain(r.rows.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join("\n")
}

fn esc(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('*', "\\*")
        .replace('_', "\\_")
        .replace('~', "\\~")
        .replace('`', "\\`")
        .replace('|', "\\|")
        .replace('#', "\\#")
}

fn group(c: &fancy_regex::Captures<'_, str>, i: usize) -> Option<String> {
    c.get(i).map(|m| m.as_str().to_owned())
}

fn style(title: &str) -> (&'static str, u32) {
    let t = title.to_lowercase();
    if t.contains("heal") {
        ("💚", 0x2E_CC71)
    } else if t.contains("taken") {
        ("🛡️", 0xE6_7E22)
    } else if t.contains("death") {
        ("💀", 0x7F_8C8D)
    } else if t.contains("damage") || t.contains("dps") {
        ("⚔️", 0xC0_392B)
    } else {
        ("📊", 0xF1_C40F)
    }
}

fn title_block(header: &str) -> (String, u32) {
    let rest = HEADER
        .captures(header)
        .ok()
        .flatten()
        .and_then(|c| group(&c, 1))
        .unwrap_or_else(|| header.to_owned());
    let parts = HEADER_PARTS.captures(rest.as_str()).ok().flatten();
    let (title, target, time) = match &parts {
        Some(c) => (
            group(c, 1).unwrap_or_else(|| rest.clone()),
            group(c, 2),
            group(c, 3),
        ),
        None => (rest.clone(), None, None),
    };
    let (emoji, color) = style(&title);
    let subtitle: Vec<String> = [target.map(|t| format!("**{}**", esc(&t))), time.map(|t| esc(&t))]
        .into_iter()
        .flatten()
        .collect();
    let mut block = format!("## {emoji} {}", esc(&title));
    if !subtitle.is_empty() {
        block.push('\n');
        block.push_str(&subtitle.join("  ·  "));
    }
    (block, color)
}

fn format_row(row: &str) -> String {
    let Some(c) = ROW.captures(row).ok().flatten() else {
        return esc(row);
    };
    let rank = match group(&c, 1).and_then(|r| r.parse::<u32>().ok()) {
        Some(1) => "🥇".to_owned(),
        Some(2) => "🥈".to_owned(),
        Some(3) => "🥉".to_owned(),
        Some(n) => format!("`{n}.`"),
        None => return esc(row),
    };
    let name = group(&c, 2).unwrap_or_default();
    let amount = group(&c, 3).unwrap_or_default();
    let mut parts = vec![
        format!("{rank} **{}**", esc(name.trim())),
        format!("**{}**", esc(&amount)),
    ];
    if let Some(extra) = group(&c, 4) {
        parts.extend(extra.split(',').map(str::trim).filter(|s| !s.is_empty()).map(esc));
    }
    parts.join("  ·  ")
}

/// One card per message; a long report goes over several.
#[must_use]
pub fn render(r: &Report) -> Vec<Card> {
    let (title, color) = title_block(&r.header);
    let lines: Vec<String> = if r.rows.is_empty() {
        vec!["No entries.".to_owned()]
    } else {
        r.rows.iter().map(|row| format_row(row)).collect()
    };
    let mut footer = format!("-# Details! report by {}", esc(&r.sender));
    if !r.rows.is_empty() {
        let n = r.rows.len();
        footer.push_str("  ·  ");
        footer.push_str(&n.to_string());
        footer.push_str(if n == 1 { " entry" } else { " entries" });
    }
    let mut chunks: Vec<String> = vec![String::new()];
    for line in lines {
        let fits = chunks
            .last()
            .is_none_or(|c| c.is_empty() || c.len() + line.len() < MAX_LIST_TEXT);
        if !fits {
            chunks.push(String::new());
        }
        if let Some(c) = chunks.last_mut() {
            if !c.is_empty() {
                c.push('\n');
            }
            c.push_str(&line);
        }
    }
    let last = chunks.len() - 1;
    chunks
        .into_iter()
        .enumerate()
        .map(|(i, chunk)| {
            let mut comps = Vec::new();
            if i == 0 {
                comps.extend([cards::text(title.clone()), cards::divider()]);
            }
            comps.push(cards::text(chunk));
            if i == last {
                comps.extend([cards::divider(), cards::text(footer.clone())]);
            }
            cards::container(color, comps)
        })
        .collect()
}
