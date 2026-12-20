//! Gives the Discord role to the users named in officer notes (Discord.scala `syncGuildRoles`).

use std::collections::HashSet;

use fancy_regex::Regex;

use crate::game::guild::GuildSnapshot;

/// What to change in one Discord server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RolePlan {
    /// (user id, username, the character whose note names them)
    pub add: Vec<(u64, String, String)>,
    /// (user id, username)
    pub remove: Vec<(u64, String)>,
}

/// `members` are (user id, username, has the role). A note's first word naming a username keeps
/// that user; everyone else with the role loses it.
#[must_use]
pub fn plan(roster: &GuildSnapshot, members: &[(u64, String, bool)], pattern: &Regex) -> RolePlan {
    let mut kept: HashSet<String> = HashSet::new();
    let mut out = RolePlan::default();
    for m in roster.members.values().filter(|m| !m.officer_note.is_empty()) {
        let hit = pattern
            .captures_iter(&m.officer_note)
            .filter_map(Result::ok)
            .filter_map(|c| {
                c.get(1)
                    .map(|g| g.as_str().trim_start_matches('@').to_lowercase())
            })
            .find_map(|word| members.iter().find(|(_, user, _)| user.to_lowercase() == word));
        let Some((id, user, has_role)) = hit else { continue };
        if kept.insert(user.to_lowercase()) && !has_role {
            out.add.push((*id, user.clone(), m.name.clone()));
        }
    }
    out.remove = members
        .iter()
        .filter(|(_, user, has_role)| *has_role && !kept.contains(&user.to_lowercase()))
        .map(|(id, user, _)| (*id, user.clone()))
        .collect();
    out
}

#[must_use]
pub fn missing_role_warning(role_id: u64, guild_name: &str) -> String {
    format!("Role with ID {role_id} not found in Discord guild {guild_name}")
}
