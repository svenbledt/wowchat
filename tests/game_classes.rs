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

#[test]
fn every_class_has_an_icon() {
    use wowchat::game::classes::icon_slug;
    let cases = (1..=11u8)
        .map(|c| (c, Expansion::Wotlk, false))
        .chain([(10, Expansion::Mop, false)])
        .chain((1..=32u8).map(|c| (c, Expansion::Wotlk, true)));
    for (class, expansion, coa) in cases {
        let known = class_name(class, expansion, coa) != "Unknown";
        let slug = icon_slug(class, expansion, coa);
        assert_eq!(slug.is_some(), known, "class {class} {expansion:?} coa={coa}");
        if let Some(s) = slug {
            let path = format!("{}/assets/class-icons/{s}.png", env!("CARGO_MANIFEST_DIR"));
            let bytes = std::fs::read(&path).unwrap_or_default();
            assert!(
                bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]),
                "{path}"
            );
        }
    }
    assert_eq!(icon_slug(17, Expansion::Wotlk, true), Some("fleshwarden"));
}
