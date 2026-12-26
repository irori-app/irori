use std::collections::HashMap;
use std::sync::Arc;

use irori_core::{GameInfo, Runner};
use irori_ui::hooks::AddonBpShelfEntry;

use super::*;
use crate::model::RowKind;
use crate::shelves::build_rows_from_slots_on;

fn mk_game(runner: Runner, app: &str, installed: bool) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(runner),
            app_name: app.into(),
            title: app.to_uppercase(),
            is_installed: installed,
            installable: true,
            ..Default::default()
        }
        .finalize(),
    )
}

fn sample_snapshot() -> (LibrarySnapshot, UserData, CategoryIndex) {
    let games = vec![
        mk_game(Runner::Gog, "alpha", true),
        mk_game(Runner::Gog, "bravo", false),
        mk_game(Runner::Steam, "charlie", true),
        mk_game(Runner::Steam, "hidden_title", true),
    ];
    let lib = LibrarySnapshot::new(
        1,
        irori_services::copies::Grouped {
            entries: games,
            ..Default::default()
        },
        HashMap::new(),
    );
    let mut user = UserData::default();
    user.hidden.insert("steam:hidden_title".into());
    let index = CategoryIndex::build(
        Default::default(),
        &lib,
        &user,
        &irori_services::smart_categories::Inputs::default(),
        &chrono::Local,
    );
    (lib, user, index)
}

fn build_on(
    lib: &LibrarySnapshot,
    user: &UserData,
    slots: &[BpShelfSlot],
    index: &CategoryIndex,
    ext: &[ExtensionShelfData],
    suppressed: bool,
) -> Vec<Row> {
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 26).unwrap();
    let effective = if suppressed { &[] } else { ext };
    build_rows_from_slots_on(lib, user, 8, slots, index, effective, today)
}

#[test]
fn resolves_extension_shelves_explicit_and_wildcard_and_handles_empty_or_suppressed() {
    let (lib, user, index) = sample_snapshot();
    let converted = convert_addon_shelves(vec![
        AddonBpShelf {
            extension_id: "community.hltb".into(),
            title: "Quick Beat".into(),
            entries: vec![
                AddonBpShelfEntry {
                    runner: "gog".into(),
                    app_name: "bravo".into(),
                    subtitle: Some("3h".into()),
                },
                AddonBpShelfEntry {
                    runner: "steam".into(),
                    app_name: "hidden_title".into(),
                    subtitle: None,
                },
            ],
        },
        AddonBpShelf {
            extension_id: "community.deck".into(),
            title: "Deck Picks".into(),
            entries: vec![AddonBpShelfEntry {
                runner: "steam".into(),
                app_name: "charlie".into(),
                subtitle: None,
            }],
        },
    ]);

    let pack_slots = vec![
        BpShelfSlot::ExtensionShelf("community.hltb".into()),
        BpShelfSlot::Native(ShelfKind::Installed),
        BpShelfSlot::AllCollections,
        BpShelfSlot::AllExtensionShelves,
    ];
    let resolved = resolve_home_shelf_slots(&[ShelfKind::Installed], Some(&pack_slots), None);
    let rows = build_on(&lib, &user, &resolved, &index, &converted, false);
    let kinds: Vec<RowKind> = rows.iter().map(|r| r.kind.clone()).collect();
    assert_eq!(
        kinds,
        vec![
            RowKind::ExtensionShelf {
                extension_id: "community.hltb".into(),
                title: "Quick Beat".into(),
            },
            RowKind::Installed,
            RowKind::ExtensionShelf {
                extension_id: "community.deck".into(),
                title: "Deck Picks".into(),
            },
        ]
    );
    assert_eq!(rows[0].games.len(), 1);
    assert_eq!(rows[0].games[0].app_name, "bravo");

    let suppressed = build_on(&lib, &user, &resolved, &index, &converted, true);
    assert_eq!(
        suppressed
            .iter()
            .map(|r| r.kind.clone())
            .collect::<Vec<_>>(),
        vec![RowKind::Installed]
    );

    let empty = build_on(&lib, &user, &resolved, &index, &[], false);
    assert_eq!(
        empty.iter().map(|r| r.kind.clone()).collect::<Vec<_>>(),
        vec![RowKind::Installed]
    );
}

#[test]
fn default_and_legacy_ui_shelves_append_collections_and_extension_wildcards() {
    let default_slots = resolve_home_shelf_slots(&[ShelfKind::Installed], None, None);
    assert_eq!(
        default_slots,
        vec![
            BpShelfSlot::Native(ShelfKind::Installed),
            BpShelfSlot::AllCollections,
            BpShelfSlot::AllExtensionShelves,
        ]
    );

    let legacy_raw = vec!["favourites".to_owned(), "installed".to_owned()];
    let legacy_slots = resolve_home_shelf_slots(&[ShelfKind::Installed], None, Some(&legacy_raw));
    assert_eq!(
        legacy_slots,
        vec![
            BpShelfSlot::Native(ShelfKind::Favourites),
            BpShelfSlot::Native(ShelfKind::Installed),
            BpShelfSlot::AllCollections,
            BpShelfSlot::AllExtensionShelves,
        ]
    );

    let explicit_raw = vec!["ext:community.hltb".to_owned(), "installed".to_owned()];
    let explicit_slots = resolve_home_shelf_slots(
        &[ShelfKind::Installed],
        Some(&[BpShelfSlot::Native(ShelfKind::Installed)]),
        Some(&explicit_raw),
    );
    assert_eq!(
        explicit_slots,
        vec![
            BpShelfSlot::ExtensionShelf("community.hltb".into()),
            BpShelfSlot::Native(ShelfKind::Installed),
            BpShelfSlot::AllCollections,
        ]
    );
}

#[test]
fn cycles_pack_slots_with_default_and_wraps_cleanly() {
    let ids = vec!["community.ember".to_owned(), "community.glacier".to_owned()];
    assert_eq!(
        cycle_pack_slot(&ids, None, 1),
        Some("community.ember".into())
    );
    assert_eq!(
        cycle_pack_slot(&ids, Some("community.ember"), 1),
        Some("community.glacier".into())
    );
    assert_eq!(cycle_pack_slot(&ids, Some("community.glacier"), 1), None);
    assert_eq!(
        cycle_pack_slot(&ids, None, -1),
        Some("community.glacier".into())
    );
    assert_eq!(cycle_pack_slot(&[], None, 1), None);
}

#[test]
fn packs_pane_rows_include_reset_only_when_slots_assigned() {
    assert_eq!(
        packs_pane_rows(false),
        vec![
            BpPacksRow::BigPictureSlot,
            BpPacksRow::GlyphSlot,
            BpPacksRow::SoundSlot,
        ]
    );
    assert_eq!(
        packs_pane_rows(true),
        vec![
            BpPacksRow::BigPictureSlot,
            BpPacksRow::GlyphSlot,
            BpPacksRow::SoundSlot,
            BpPacksRow::ResetSlots,
        ]
    );
}
