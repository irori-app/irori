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

#[test]
fn big_screen_resolves_temporary_assets_and_independent_sound() {
    let backend = Backend::start_for_tests(|_, _| vec![]).unwrap();
    let dev = tempfile::tempdir().unwrap();
    let dir = dev.path();
    for folder in ["glyphs/xbox", "sounds"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }
    std::fs::write(dir.join("glyphs/xbox/a.svg"),r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M1 1L8 8Z"/></svg>"#).unwrap();
    std::fs::write(dir.join("sounds/ambient.ogg"), b"stub").unwrap();
    std::fs::write(dir.join("manifest.json"), r##"{
        "manifest_version":2,"id":"example.development","name":"Development","version":"1.0.0",
        "bigpicture":{"font":"mono"},
        "seed":{"background":"#111722","surface":"#202A36","foreground":"#EBF6FA","accent":"#73E3BF"}
    }"##).unwrap();
    backend.packs.start_dev_watch(dir).unwrap();
    let load = |slots| {
        backend
            .runtime()
            .block_on(load_bp_pack_assets(
                backend.packs.clone(),
                "en".into(),
                slots,
                backend.clone(),
                false,
                None,
                None,
            ))
            .unwrap()
    };
    let assets = load(PackSlotsPrefs::default());
    assert!(matches!(&assets.bp_pack.as_ref().unwrap().font,
        irori_packs::typeface::Request::Builtin(name) if name=="mono"));
    assert_eq!(assets.bp_pack.unwrap().dir, dir);
    let glyphs = assets.glyph_cache.unwrap();
    assert_eq!(glyphs.pack_id(), "example.development");
    let reloaded = backend
        .runtime()
        .block_on(load_bp_pack_assets(
            backend.packs.clone(),
            "en".into(),
            PackSlotsPrefs {
                sound_pack: Some(PackSlotsPrefs::BUILTIN.into()),
                ..Default::default()
            },
            backend.clone(),
            false,
            Some(glyphs.clone()),
            None,
        ))
        .unwrap();
    assert!(Arc::ptr_eq(&glyphs, reloaded.glyph_cache.as_ref().unwrap()));
    assert!(reloaded.sound_source.is_none());
    assert_eq!(assets.sound_source.unwrap().sound_dir(), dir.join("sounds"));
    assert_eq!(
        assets.ambient_track.unwrap().path,
        dir.join("sounds/ambient.ogg")
    );
    let pinned = load(PackSlotsPrefs {
        sound_pack: Some("example.missing".into()),
        ..Default::default()
    });
    assert!(pinned.sound_source.is_none() && pinned.ambient_track.is_none());
    assert_eq!(pinned.bp_pack.unwrap().dir, dir);
    let builtin = load(PackSlotsPrefs {
        sound_pack: Some(PackSlotsPrefs::BUILTIN.into()),
        glyph_pack: Some(PackSlotsPrefs::BUILTIN.into()),
        ..Default::default()
    });
    assert!(builtin.sound_source.is_none() && builtin.ambient_track.is_none());
    assert!(builtin.glyph_cache.is_none());
    assert_eq!(builtin.bp_pack.unwrap().dir, dir);
    assert!(backend.packs.stop_dev_watch());
    let cleared = load(PackSlotsPrefs::default());
    assert!(cleared.bp_pack.is_none() && cleared.glyph_cache.is_none());
    assert!(cleared.sound_source.is_none() && cleared.ambient_track.is_none());

    let root = tempfile::tempdir().unwrap();
    let service = irori_packs::PacksService::new(root.path().to_owned());
    let id = "example.development";
    let mut slots = PackSlotsPrefs {
        primary_pack: Some(id.into()),
        ..Default::default()
    };
    std::fs::rename(dir, root.path().join(id)).unwrap();
    let installed = |slots| {
        backend
            .runtime()
            .block_on(load_bp_pack_assets(
                service.clone(),
                "en".into(),
                slots,
                backend.clone(),
                false,
                None,
                None,
            ))
            .unwrap()
    };
    let active = installed(slots.clone());
    assert!(
        active.glyph_cache.is_some()
            && active.ambient_track.is_some()
            && active.sound_source.is_some()
    );
    assert!(matches!(active.bp_pack.unwrap().font,
        irori_packs::typeface::Request::Builtin(name) if name=="mono"));
    service
        .uninstall_cleaning_slots(id, Some(&mut slots))
        .unwrap();
    assert!(slots.is_empty());
    let removed = installed(slots);
    assert!(removed.installed.is_empty() && removed.bp_pack.is_none());
    assert!(
        removed.glyph_cache.is_none()
            && removed.ambient_track.is_none()
            && removed.sound_source.is_none()
    );
}

/// Run alone with a fresh IRORI_HOME. Each case uses a new temporary pack root.
/// The first sample includes application cold start for that root. No OS cache flush.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "manual inventory benchmark, run with --ignored --nocapture in an isolated profile"]
fn measure_big_screen_inventory() {
    fn counter(path: &str, key: &str) -> u64 {
        std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .find_map(|line| {
                line.strip_prefix(key)?
                    .split_whitespace()
                    .next()?
                    .parse()
                    .ok()
            })
            .unwrap()
    }
    let backend = Backend::start_for_tests(|_, _| vec![]).unwrap();
    for count in [0, 1, 10, 100] {
        let root = tempfile::tempdir().unwrap();
        for n in 0..count {
            let id = format!("example.p{n:03}");
            let dir = root.path().join(&id);
            std::fs::create_dir(&dir).unwrap();
            let mut doc = serde_json::json!({
                "manifest_version": 2, "id": id, "name": id, "version": "1.0.0"
            });
            if n % 2 == 0 {
                doc["seed"] = serde_json::json!({
                    "background":"#111722", "surface":"#202A36",
                    "foreground":"#EBF6FA", "accent":"#73E3BF"
                });
            } else {
                std::fs::create_dir(dir.join("sounds")).unwrap();
                std::fs::write(dir.join("sounds/move.wav"), b"stub").unwrap();
            }
            std::fs::write(dir.join("manifest.json"), doc.to_string()).unwrap();
        }
        let slots = PackSlotsPrefs {
            bigpicture_pack: Some("example.p000".into()),
            sound_pack: Some("example.p001".into()),
            ..Default::default()
        };
        let service = irori_packs::PacksService::new(root.path().into());
        for run in 0..6 {
            let reads = counter("/proc/self/io", "syscr:");
            let start = std::time::Instant::now();
            let loaded = backend
                .runtime()
                .block_on(load_bp_pack_assets(
                    service.clone(),
                    "en".into(),
                    slots.clone(),
                    backend.clone(),
                    false,
                    None,
                    None,
                ))
                .unwrap();
            let micros = start.elapsed().as_micros();
            let read_calls = counter("/proc/self/io", "syscr:") - reads;
            let rss = counter("/proc/self/status", "VmRSS:");
            println!("inventory,{count},{run},{micros},{read_calls},{rss}");
            // A full pass costs ~450 reads for 100 packs on Linux. Guard
            // both the first linear pass and the cached path without timers.
            if count == 100 {
                let budget = if run == 0 { 2_000 } else { 100 };
                assert!(read_calls < budget, "{read_calls} reads on pass {run}");
            }
            assert_eq!(loaded.installed.len(), count);
            assert_eq!(loaded.bp_pack.is_some(), count > 0);
            assert_eq!(loaded.sound_source.is_some(), count > 1);
            assert!(loaded.installed.windows(2).all(|w| w[0].id < w[1].id));
        }
    }
}

#[test]
fn comparisons_reuse_both_sides_only_for_matching_sessions_and_slots() {
    let key = |epoch, side| PackSyncKey {
        preview: PreviewStamp::Trial(epoch, side),
        language: "en".into(),
        slots: Default::default(),
        inventory_rev: 3,
        suppressed: false,
    };
    let assets = |is_trial| LoadedBpAssets {
        bp_pack: None,
        glyph_cache: None,
        sound_source: None,
        ambient_track: None,
        installed: vec![],
        is_trial,
    };
    let mut runtime = BpPacksRuntime::default();
    let trial = TrialCompareView::Trial;
    let original = TrialCompareView::Original;
    assert!(matches!(
        runtime.next_action(key(1, trial)),
        PackSyncAction::Load { .. }
    ));
    runtime.comparison = Some(Comparison {
        trial: assets(true),
        original: assets(false),
    });
    assert!(
        matches!(runtime.next_action(key(1,original)),PackSyncAction::Compare(side) if !side.is_trial)
    );
    assert!(
        matches!(runtime.next_action(key(1,trial)),PackSyncAction::Compare(side) if side.is_trial)
    );
    assert!(matches!(
        runtime.next_action(key(1, trial)),
        PackSyncAction::Unchanged
    ));
    assert!(matches!(
        runtime.next_action(key(2, original)),
        PackSyncAction::Load { .. }
    ));
    assert!(runtime.comparison.is_none());
    runtime.comparison = Some(Comparison {
        trial: assets(true),
        original: assets(false),
    });
    let mut changed = key(2, trial);
    changed.slots.sound_pack = Some("example.audio".into());
    assert!(matches!(
        runtime.next_action(changed),
        PackSyncAction::Load { .. }
    ));
    assert!(runtime.comparison.is_none());
}

#[test]
fn controller_cycles_only_assets_supplied_by_each_pack() {
    let root = tempfile::tempdir().unwrap();
    for id in ["example.sound", "example.theme"] {
        let dir = root.path().join(id);
        std::fs::create_dir(&dir).unwrap();
        let mut doc =
            serde_json::json!({"id":id, "manifest_version":2, "name":id, "version":"1.0.0"});
        if id == "example.sound" {
            std::fs::create_dir(dir.join("sounds")).unwrap();
            std::fs::write(dir.join("sounds/ambient.ogg"), b"stub").unwrap();
        } else {
            doc["seed"] = serde_json::json!({"background":"#111722","surface":"#202A36","foreground":"#EBF6FA","accent":"#73E3BF"});
        }
        std::fs::write(dir.join("manifest.json"), doc.to_string()).unwrap();
    }
    let service = irori_packs::PacksService::new(root.path().into());
    let options = choices::available(&service.inventory());
    assert_eq!(
        options.ids(PackSlotKind::Sound),
        [PackSlotsPrefs::BUILTIN, "example.sound"]
    );
    assert_eq!(
        options.ids(PackSlotKind::BigPicture),
        [PackSlotsPrefs::BUILTIN, "example.theme"]
    );
    assert_eq!(options.ids(PackSlotKind::Glyph), [PackSlotsPrefs::BUILTIN]);
}

#[test]
fn desktop_edits_skip_big_screen_and_sound_edits_reuse_glyphs_until_revised() {
    let mut runtime = BpPacksRuntime::default();
    let mut slots = PackSlotsPrefs {
        primary_pack: Some("community.app".into()),
        ..Default::default()
    };
    let key = |slots: &PackSlotsPrefs, inventory_rev| PackSyncKey {
        preview: PreviewStamp::Saved,
        language: "en".into(),
        slots: bp_slots(slots),
        inventory_rev,
        suppressed: false,
    };
    assert!(matches!(
        runtime.next_action(key(&slots, 1)),
        PackSyncAction::Load {
            glyphs: None,
            visuals: None,
            ..
        }
    ));
    runtime.active_glyphs = Some(Arc::new(GlyphPackCache::new("community.app")));
    runtime.active_visuals = Some((None, irori_packs::typeface::Request::Builtin("mono".into())));
    slots.icon_pack = Some("local.other".into());
    slots.desktop_pack = Some("local.another".into());
    assert!(matches!(
        runtime.next_action(key(&slots, 1)),
        PackSyncAction::Unchanged
    ));
    slots.sound_pack = Some(PackSlotsPrefs::BUILTIN.into());
    assert!(matches!(
        runtime.next_action(key(&slots, 1)),
        PackSyncAction::Load {
            glyphs: Some(_),
            visuals: Some((None, irori_packs::typeface::Request::Builtin(_))),
            ..
        }
    ));
    assert!(matches!(
        runtime.next_action(key(&slots, 2)),
        PackSyncAction::Load {
            glyphs: None,
            visuals: None,
            ..
        }
    ));
}

#[test]
fn customization_follows_effective_theme_and_reset_only_affects_explicit_tv_choices() {
    let mut runtime = BpPacksRuntime::default();
    let mut slots = PackSlotsPrefs {
        primary_pack: Some("aurora".into()),
        ..Default::default()
    };
    assert_eq!(runtime.pane_rows(&slots), packs_pane_rows(false));
    runtime.installed.push(InstalledPackSummary {
        configurable: true,
        id: "aurora".into(),
        name: "Aurora".into(),
        dir: Default::default(),
    });
    let rows = runtime.pane_rows(&slots);
    assert_eq!(rows.last(), Some(&BpPacksRow::Customize));
    assert!(!rows.contains(&BpPacksRow::ResetSlots));
    slots.bigpicture_pack = Some(PackSlotsPrefs::BUILTIN.into());
    let rows = runtime.pane_rows(&slots);
    assert!(!rows.contains(&BpPacksRow::Customize));
    assert_eq!(rows.last(), Some(&BpPacksRow::ResetSlots));
}
