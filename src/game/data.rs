//! Static tables (GameResources.scala, GamePackets.scala Races/Genders), embedded in the binary.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::config::Expansion;

fn id_names(csv: &'static str) -> HashMap<u32, &'static str> {
    csv.lines()
        .filter_map(|l| {
            let (id, name) = l.split_once(',')?;
            Some((id.trim().parse().ok()?, name.trim_end_matches('\r')))
        })
        .collect()
}

static COA_AREAS: LazyLock<HashMap<u32, &str>> =
    LazyLock::new(|| id_names(include_str!("../../data/coa_areas.csv")));
static PRE_CATA_AREAS: LazyLock<HashMap<u32, &str>> =
    LazyLock::new(|| id_names(include_str!("../../data/pre_cata_areas.csv")));
static POST_CATA_AREAS: LazyLock<HashMap<u32, &str>> =
    LazyLock::new(|| id_names(include_str!("../../data/post_cata_areas.csv")));
static ACHIEVEMENTS: LazyLock<HashMap<u32, &str>> =
    LazyLock::new(|| id_names(include_str!("../../data/achievements.csv")));

#[must_use]
pub fn area_name(coa: bool, expansion: Expansion, id: u32) -> &'static str {
    let table = if coa {
        &COA_AREAS
    } else if matches!(expansion, Expansion::Vanilla | Expansion::Tbc | Expansion::Wotlk) {
        &PRE_CATA_AREAS
    } else {
        &POST_CATA_AREAS
    };
    table.get(&id).copied().unwrap_or("Unknown Zone")
}

#[must_use]
pub fn achievement_name(id: u32) -> Option<&'static str> {
    ACHIEVEMENTS.get(&id).copied()
}

#[must_use]
pub fn race_name(race: u32) -> &'static str {
    match race {
        0x01 => "Human",
        0x02 => "Orc",
        0x03 => "Dwarf",
        0x04 => "Night Elf",
        0x05 => "Undead",
        0x06 => "Tauren",
        0x07 => "Gnome",
        0x08 => "Troll",
        0x09 => "Goblin",
        0x0A => "Blood Elf",
        0x0B => "Draenei",
        0x16 => "Worgen",
        0x18 => "Pandaren",
        0x19 => "Alliance Pandaren",
        0x1A => "Horde Pandaren",
        _ => "Unknown",
    }
}

#[must_use]
pub fn gender_name(gender: u8) -> &'static str {
    match gender {
        0 => "Male",
        1 => "Female",
        _ => "Unknown",
    }
}
