use wowchat::config::Expansion;
use wowchat::game::classes::class_name;

#[test]
fn class_names() {
    assert_eq!(class_name(8, Expansion::Wotlk, false), "Mage");
    assert_eq!(class_name(6, Expansion::Wotlk, true), "Death Knight");
    assert_eq!(class_name(10, Expansion::Wotlk, true), "Unknown");
    assert_eq!(class_name(10, Expansion::Mop, false), "Monk");
    assert_eq!(class_name(15, Expansion::Wotlk, true), "Witch Hunter");
    assert_eq!(class_name(32, Expansion::Wotlk, true), "Runemaster");
    assert_eq!(class_name(15, Expansion::Wotlk, false), "Unknown");
    assert_eq!(class_name(33, Expansion::Wotlk, true), "Unknown");
}
