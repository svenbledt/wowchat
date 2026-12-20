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

/// Who requests, sent one at a time: SMSG_WHO carries no id, so only one may be in flight.
#[derive(Debug, Default)]
pub struct Pending {
    /// The head is in flight since its `Instant`; the others wait unsent.
    queue: VecDeque<(Reply, String, Option<Instant>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Push {
    /// Send CMSG_WHO for the new request now.
    pub send: bool,
    /// Pushed out of a full queue before it was sent; it still needs an answer.
    pub evicted: Option<(Reply, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub answered: Option<(Reply, String)>,
    /// The request to send next.
    pub send_next: Option<String>,
}

impl Pending {
    pub fn push(&mut self, reply: Reply, name: String, now: Instant) -> Push {
        let evicted = if self.queue.len() >= MAX_PENDING {
            self.queue.remove(1).map(|(r, n, _)| (r, n))
        } else {
            None
        };
        let send = self.queue.is_empty();
        self.queue.push_back((reply, name, send.then_some(now)));
        Push { send, evicted }
    }

    /// An SMSG_WHO arrived. Results naming none of the request are a late answer to an expired one.
    pub fn answer(&mut self, results: &[WhoEntry], now: Instant) -> Answer {
        let wanted = match self.queue.front() {
            Some((_, name, Some(_))) => name.to_lowercase(),
            _ => {
                return Answer {
                    answered: None,
                    send_next: None,
                };
            }
        };
        let plausible = results.is_empty() || results.iter().any(|e| e.name.to_lowercase().contains(&wanted));
        if !plausible {
            return Answer {
                answered: None,
                send_next: None,
            };
        }
        let answered = self.queue.pop_front().map(|(r, n, _)| (r, n));
        Answer {
            answered,
            send_next: self.start_next(now),
        }
    }

    /// The request in flight when the server took too long, and the request to send next.
    pub fn expired(&mut self, now: Instant) -> Option<((Reply, String), Option<String>)> {
        let Some((_, _, Some(at))) = self.queue.front() else {
            return None;
        };
        if now.duration_since(*at) < ANSWER_WAIT {
            return None;
        }
        let (reply, name, _) = self.queue.pop_front()?;
        Some(((reply, name), self.start_next(now)))
    }

    fn start_next(&mut self, now: Instant) -> Option<String> {
        let (_, name, sent) = self.queue.front_mut()?;
        *sent = Some(now);
        Some(name.clone())
    }
}
