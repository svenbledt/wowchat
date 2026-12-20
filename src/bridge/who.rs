//! `/who` answers (GamePacketHandler.scala `handle_SMSG_WHO`, CommandHandler.scala `handleWhoResponse`).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::config::Expansion;
use crate::discord::cards::{self, Card, Player};
use crate::game::classes::class_name;
use crate::game::data;
use crate::game::guild::{GuildMember, GuildSnapshot, WhoEntry};

const MAX_PENDING: usize = 5;
const ANSWER_WAIT: Duration = Duration::from_secs(10);

/// How to name classes, races and zones, and where the class icons are.
#[derive(Debug, Clone)]
pub struct Lookup {
    pub expansion: Expansion,
    pub coa: bool,
    /// Base URL ending in `/`; `None` leaves the icons out.
    pub icon_base: Option<String>,
}

impl Lookup {
    fn icon(&self, class: u8) -> Option<String> {
        let slug = crate::game::classes::icon_slug(class, self.expansion, self.coa)?;
        Some(format!("{}{slug}.png", self.icon_base.as_deref()?))
    }

    fn zone(&self, id: u32) -> &'static str {
        data::area_name(self.coa, self.expansion, id)
    }
}

/// Where an answer goes: a deferred slash command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub app_id: u64,
    pub token: String,
}

fn online_card(e: &WhoEntry, look: &Lookup) -> Card {
    let p = Player {
        name: &e.name,
        guild: &e.guild,
        level: e.level,
        class: class_name(e.class, look.expansion, look.coa),
        race: Some(data::race_name(e.race)),
        zone: look.zone(e.zone),
    };
    cards::online_player(&p, look.icon(e.class).as_deref())
}

fn member_card(m: &GuildMember, guild: &str, look: &Lookup) -> Card {
    let p = Player {
        name: &m.name,
        guild,
        level: u32::from(m.level),
        class: class_name(m.class, look.expansion, look.coa),
        race: None,
        zone: look.zone(m.zone),
    };
    let icon = look.icon(m.class);
    if m.online {
        cards::online_player(&p, icon.as_deref())
    } else {
        cards::offline_member(&p, m.last_logoff_days, icon.as_deref())
    }
}

/// The cards answering `/who request`, matched the Scala way: an exact online match, else exact
/// roster names, else (no one online) roster names containing it, else up to 3 online results.
#[must_use]
pub fn answer(request: &str, results: &[WhoEntry], roster: &GuildSnapshot, look: &Lookup) -> Vec<Card> {
    let wanted = request.to_lowercase();
    if let Some(exact) = results.iter().find(|e| e.name.to_lowercase() == wanted) {
        return vec![online_card(exact, look)];
    }
    let members = |hit: &dyn Fn(&str) -> bool| -> Vec<Card> {
        roster
            .members
            .values()
            .filter(|m| hit(&m.name.to_lowercase()))
            .map(|m| member_card(m, &roster.name, look))
            .collect()
    };
    let exact = members(&|n| n == wanted);
    if !exact.is_empty() {
        return exact;
    }
    if results.is_empty() {
        let mut near = members(&|n| n.contains(&wanted));
        if near.is_empty() {
            return vec![cards::not_found(request)];
        }
        near.truncate(3);
        return near;
    }
    results.iter().take(3).map(|e| online_card(e, look)).collect()
}

/// Who requests waiting for the server, answered in order (responses carry no id).
#[derive(Debug, Default)]
pub struct Pending {
    queue: VecDeque<(Reply, String, Instant)>,
}

impl Pending {
    /// Returns the request pushed out when the queue is full; it still needs an answer.
    pub fn push(&mut self, reply: Reply, name: String, now: Instant) -> Option<(Reply, String)> {
        let evicted = if self.queue.len() >= MAX_PENDING {
            self.queue.pop_front().map(|(r, n, _)| (r, n))
        } else {
            None
        };
        self.queue.push_back((reply, name, now));
        evicted
    }

    pub fn pop(&mut self) -> Option<(Reply, String)> {
        self.queue.pop_front().map(|(r, n, _)| (r, n))
    }

    /// Requests the server never answered in time.
    pub fn expired(&mut self, now: Instant) -> Vec<(Reply, String)> {
        let mut out = Vec::new();
        while let Some((_, _, at)) = self.queue.front() {
            if now.duration_since(*at) < ANSWER_WAIT {
                break;
            }
            if let Some((r, n, _)) = self.queue.pop_front() {
                out.push((r, n));
            }
        }
        out
    }
}
