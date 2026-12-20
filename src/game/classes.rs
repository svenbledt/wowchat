//! Class names (GamePackets.scala `Classes.valueOf`) and the class icon files.

use crate::config::Expansion;

/// Conquest of Azeroth's classes, ChrClasses.dbc ids 12-32, enUS names from the CoA client.
const COA_CLASSES: [&str; 21] = [
    "Barbarian",
    "Witch Doctor",
    "Felsworn",
    "Witch Hunter",
    "Stormbringer",
    "Knight of Xoroth",
    "Guardian",
    "Templar",
    "Bloodmage",
    "Ranger",
    "Chronomancer",
    "Necromancer",
    "Pyromancer",
    "Cultist",
    "Starcaller",
    "Sun Cleric",
    "Tinker",
    "Venomancer",
    "Reaper",
    "Primalist",
    "Runemaster",
];

#[must_use]
pub fn class_name(class: u8, expansion: Expansion, coa: bool) -> &'static str {
    match class {
        1 => "Warrior",
        2 => "Paladin",
        3 => "Hunter",
        4 => "Rogue",
        5 => "Priest",
        6 => "Death Knight",
        7 => "Shaman",
        8 => "Mage",
        9 => "Warlock",
        10 if expansion == Expansion::Mop => "Monk",
        11 => "Druid",
        12..=32 if coa => COA_CLASSES[usize::from(class - 12)],
        _ => "Unknown",
    }
}

/// Icon file stem under `assets/class-icons/`: the class's internal name from ChrClasses.dbc,
/// which for several CoA classes differs from the display name (Felsworn is `demonhunter`).
#[must_use]
pub fn icon_slug(class: u8, expansion: Expansion, coa: bool) -> Option<&'static str> {
    const COA_SLUGS: [&str; 21] = [
        "barbarian",
        "witchdoctor",
        "demonhunter",
        "witchhunter",
        "stormbringer",
        "fleshwarden",
        "guardian",
        "monk",
        "sonofarugal",
        "ranger",
        "chronomancer",
        "necromancer",
        "pyromancer",
        "cultist",
        "starcaller",
        "suncleric",
        "tinker",
        "prophet",
        "reaper",
        "wildwalker",
        "spiritmage",
    ];
    Some(match class {
        1 => "warrior",
        2 => "paladin",
        3 => "hunter",
        4 => "rogue",
        5 => "priest",
        6 => "deathknight",
        7 => "shaman",
        8 => "mage",
        9 => "warlock",
        10 if expansion == Expansion::Mop => "monk",
        11 => "druid",
        12..=32 if coa => COA_SLUGS[usize::from(class - 12)],
        _ => return None,
    })
}
