use std::collections::HashMap;

use irori_core::Runner;
use irori_services::{Match, Rule, SmartCategory};

use super::*;

#[test]
fn the_index_is_reused_until_its_inputs_change() {
    let mut user = UserData::default();
    user.smart_categories.insert(
        "s".into(),
        SmartCategory::new(
            "Installed",
            Match::All,
            vec![Rule::Installed { installed: true }],
            vec![],
        ),
    );
    let user = Arc::new(user);
    let library = LibrarySnapshot::new(
        3,
        irori_services::copies::Grouped {
            entries: vec![Arc::new(
                GameInfo {
                    runner: Some(Runner::Gog),
                    app_name: "1".into(),
                    is_installed: true,
                    ..Default::default()
                }
                .finalize(),
            )],
            ..Default::default()
        },
        HashMap::new(),
    );
    let inputs = irori_services::smart_categories::Inputs::default();
    let first = index_for(None, &library, &user, &inputs);
    assert!(Arc::ptr_eq(
        &first,
        &index_for(Some(&first), &library, &user, &inputs)
    ));
    assert_eq!(first.count(&CategoryRef::Smart("s".into())), 1);
    // New HowLongToBeat times, plays, updates or user data mean a new
    // index.
    let mut newer = inputs.clone();
    newer.hltb.revision = 1;
    assert!(!Arc::ptr_eq(
        &first,
        &index_for(Some(&first), &library, &user, &newer)
    ));
    let mut played = inputs.clone();
    let mut stats = irori_services::sessions::SessionStats::default();
    stats.revision = 5;
    played.plays = Arc::new(stats);
    assert!(!Arc::ptr_eq(
        &first,
        &index_for(Some(&first), &library, &user, &played)
    ));
    let mut updated = inputs.clone();
    updated.updates = Arc::default();
    assert!(!Arc::ptr_eq(
        &first,
        &index_for(Some(&first), &library, &user, &updated)
    ));
    let other_user = Arc::new((*user).clone());
    assert!(!Arc::ptr_eq(
        &first,
        &index_for(Some(&first), &library, &other_user, &inputs)
    ));
}

#[test]
fn curated_collection_icons_and_tag_suggestions_cover_all_slugs() {
    assert_eq!(
        ICON_CATALOG.len(),
        irori_services::smart_categories::ICONS.len()
    );
    for slug in irori_services::smart_categories::ICONS {
        let resolved = icon_by_name(Some(slug), IconName::Tag);
        assert_ne!(
            resolved,
            CategoryIcon::Lucide(IconName::Tag),
            "slug {slug} must map to a known Lucide IconName"
        );
    }
    for quick in QUICK_ICONS {
        assert!(
            irori_services::smart_categories::ICONS.contains(&quick),
            "quick icon {quick} must be present in ICONS"
        );
    }
    // Legacy alias remains readable for older saved collections.
    assert_eq!(
        icon_by_name(Some("chess-pawn"), IconName::Tag),
        CategoryIcon::Lucide(IconName::ChessPawn)
    );
    assert_eq!(
        icon_by_name(Some("future-icon"), IconName::Sparkles),
        CategoryIcon::Lucide(IconName::Sparkles)
    );
    assert_eq!(
        icon_for(&CategoryRef::Smart("s".into()), Some("flame")),
        CategoryIcon::Lucide(IconName::Flame)
    );
    // Console collection icon slugs resolve cleanly and unknown console ids fall back.
    assert_eq!(
        icon_by_name(Some("console:snes"), IconName::Tag),
        CategoryIcon::System("snes")
    );
    assert_eq!(
        icon_for(&CategoryRef::Smart("s".into()), Some("console:ps2")),
        CategoryIcon::System("ps2")
    );
    assert_eq!(
        icon_by_name(Some("console:nonexistent"), IconName::Sparkles),
        CategoryIcon::Lucide(IconName::Sparkles)
    );
    assert_eq!(
        suggest_icon_for_terms(&["Souls-like".into()]),
        Some("flame")
    );
    assert_eq!(suggest_icon_for_terms(&["Horror".into()]), Some("ghost"));
    assert_eq!(suggest_icon_for_terms(&["Anime".into()]), Some("moon-star"));
    assert_eq!(suggest_icon_for_terms(&["Sci-Fi".into()]), Some("rocket"));
    assert_eq!(suggest_icon_for_terms(&["Cozy".into()]), Some("coffee"));
    assert_eq!(
        suggest_icon_for_terms(&["Strategy".into()]),
        Some("chess-knight")
    );
    assert_eq!(suggest_icon_for_terms(&["Retro".into()]), Some("joystick"));
    assert_eq!(suggest_icon_for_terms(&["Romance".into()]), Some("heart"));
    assert_eq!(suggest_icon_for_terms(&["Unknown Tag".into()]), None);

    // Keyword search matches both English and Portuguese hints.
    assert_eq!(filter_icons("").len(), ICON_CATALOG.len());
    assert!(filter_icons("zumbi").iter().any(|e| e.slug == "biohazard"));
    assert!(filter_icons("gato").iter().any(|e| e.slug == "cat"));
    assert!(filter_icons("backlog").iter().any(|e| e.slug == "bookmark"));
    assert!(filter_icons("xyznonexistent").is_empty());

    // Custom hex colour labels format consistently.
    assert_eq!(colour_label("#ff6b2c").as_ref(), "#FF6B2C");
    assert!(is_custom_hex_colour(Some("#ff6b2c")));
    assert!(!is_custom_hex_colour(Some("teal")));
    assert!(!is_custom_hex_colour(None));
}
