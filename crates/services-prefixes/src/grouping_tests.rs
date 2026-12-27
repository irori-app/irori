use super::*;
use crate::test_support::{StubStore, init_test_paths, win_game};
use irori_core::Runner;
use irori_services::Backend;
use std::sync::Arc;

#[test]
fn library_prefix_index_groups_managed_shared_and_collapses_single_unmanaged() {
    let root = init_test_paths();
    let managed_pfx = root.join("prefixes/managed-rpg");
    let shared_pfx = root.join("prefixes/shared-unmanaged");
    let solo_pfx = root.join("prefixes/solo-unmanaged");
    for d in [&managed_pfx, &shared_pfx, &solo_pfx] {
        std::fs::create_dir_all(d.join("drive_c")).unwrap();
    }

    let g1 = win_game(Runner::Gog, "grp-1", "Game 1");
    let g2 = win_game(Runner::Gog, "grp-2", "Game 2");
    let g3 = win_game(Runner::Gog, "grp-3", "Game 3");
    let g4 = win_game(Runner::Gog, "grp-4", "Game 4");
    let (id1, id2, id3, id4) = (g1.id(), g2.id(), g3.id(), g4.id());

    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(StubStore::new(Runner::Gog, vec![g1, g2, g3, g4]))]
    })
    .unwrap();
    crate::register(&backend);

    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        backend
            .wait_until_stores_ready(std::time::Duration::from_secs(5))
            .await;
        use crate::PrefixServiceExt as _;

        let rec = backend.rename_prefix(&managed_pfx, "RPG Hub").unwrap();
        backend
            .move_game_to_prefix(&id1, Some(managed_pfx.clone()))
            .unwrap();
        backend
            .move_game_to_prefix(&id2, Some(shared_pfx.clone()))
            .unwrap();
        backend
            .move_game_to_prefix(&id3, Some(shared_pfx.clone()))
            .unwrap();
        backend
            .move_game_to_prefix(&id4, Some(solo_pfx.clone()))
            .unwrap();

        let idx = backend.library_prefix_index();
        assert_eq!(idx.game_section.get(&id1), Some(&rec.id));
        assert_eq!(
            idx.section_names.get(&rec.id).map(String::as_str),
            Some("RPG Hub")
        );
        assert_eq!(idx.game_section.get(&id2), idx.game_section.get(&id3));
        assert_ne!(
            idx.game_section.get(&id2).map(String::as_str),
            Some(OWN_PREFIX_KEY)
        );
        assert_eq!(
            idx.game_section.get(&id4).map(String::as_str),
            Some(OWN_PREFIX_KEY)
        );
        // Retaining by managed prefix id matches only games in that prefix.
        assert!(idx.retains_game(&id1, Some(&rec.id)));
        assert!(!idx.retains_game(&id2, Some(&rec.id)));
        assert!(!idx.retains_game(&id4, Some(&rec.id)));

        // cached_library_prefix_index invalidates immediately when a game's
        // winePrefix changes via SettingsService without touching prefixes.json.
        let cached_before = backend.cached_library_prefix_index();
        assert!(!cached_before.retains_game(&id4, Some(&rec.id)));
        backend.settings.set_game_value(
            &id4,
            "winePrefix",
            Some(serde_json::json!(managed_pfx.to_string_lossy())),
        );
        let cached_after = backend.cached_library_prefix_index();
        assert!(
            cached_after.retains_game(&id4, Some(&rec.id)),
            "cached prefix index must refresh on per-game winePrefix edit"
        );
    });
}

#[test]
fn category_inputs_reuses_cached_prefix_arc_and_invalidates_on_mutations() {
    let root = init_test_paths();
    let pfx_a = root.join("prefixes/cache-inval-a");
    let pfx_b = root.join("prefixes/cache-inval-b");
    let pfx_shared = root.join("prefixes/cache-inval-shared");
    for d in [&pfx_a, &pfx_b, &pfx_shared] {
        std::fs::create_dir_all(d.join("drive_c")).unwrap();
    }

    let installed = win_game(Runner::Gog, "inval-inst", "Installed Game");
    let mut uninstalled = win_game(Runner::Gog, "inval-uninst", "Uninstalled Game");
    uninstalled.is_installed = false;
    uninstalled.install = None;
    let (id_inst, id_uninst) = (installed.id(), uninstalled.id());

    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(StubStore::new(
            Runner::Gog,
            vec![installed, uninstalled],
        ))]
    })
    .unwrap();
    crate::register(&backend);

    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        backend
            .wait_until_stores_ready(std::time::Duration::from_secs(5))
            .await;
        use crate::PrefixServiceExt as _;

        let rec_a = backend.rename_prefix(&pfx_a, "Cache A").unwrap();
        let rec_b = backend.rename_prefix(&pfx_b, "Cache B").unwrap();
        let rec_shared = backend.rename_prefix(&pfx_shared, "Cache Shared").unwrap();

        // Repeated category_inputs() calls must return the same Arc pointer so
        // CategoryIndex::IndexKey stays stable without rebuilding.
        let inputs_1 = backend.category_inputs();
        let inputs_2 = backend.category_inputs();
        assert!(
            Arc::ptr_eq(&inputs_1.game_prefixes, &inputs_2.game_prefixes),
            "category_inputs must reuse cached game_prefixes Arc across calls"
        );
        assert!(
            !inputs_1.game_prefixes.contains_key(&id_uninst),
            "uninstalled game without winePrefix override should not be indexed"
        );

        // Create per-game winePrefix override on a previously missing-cached game.
        backend.settings.set_game_value(
            &id_uninst,
            "winePrefix",
            Some(serde_json::json!(pfx_a.to_string_lossy())),
        );
        let idx_created = backend.cached_library_prefix_index();
        assert!(
            idx_created.retains_game(&id_uninst, Some(&rec_a.id)),
            "creating winePrefix must invalidate negative override cache and index cache"
        );

        // Edit per-game winePrefix override.
        backend.settings.set_game_value(
            &id_uninst,
            "winePrefix",
            Some(serde_json::json!(pfx_b.to_string_lossy())),
        );
        let idx_edited = backend.cached_library_prefix_index();
        assert!(!idx_edited.retains_game(&id_uninst, Some(&rec_a.id)));
        assert!(idx_edited.retains_game(&id_uninst, Some(&rec_b.id)));

        // Delete per-game winePrefix override via reset (None) and via remove_game.
        backend
            .settings
            .set_game_value(&id_uninst, "winePrefix", None);
        let idx_reset = backend.cached_library_prefix_index();
        assert!(!idx_reset.retains_game(&id_uninst, Some(&rec_b.id)));

        backend.settings.set_game_value(
            &id_inst,
            "winePrefix",
            Some(serde_json::json!(pfx_a.to_string_lossy())),
        );
        assert!(
            backend
                .cached_library_prefix_index()
                .retains_game(&id_inst, Some(&rec_a.id))
        );
        backend.settings.remove_game(&id_inst);
        assert!(
            !backend
                .cached_library_prefix_index()
                .retains_game(&id_inst, Some(&rec_a.id)),
            "remove_game must invalidate cached prefix index"
        );

        // AppSettings mutation (changing shared default winePrefix) must bump
        // monotonic app_settings_rev and invalidate cached index immediately.
        let before_rev = backend
            .settings
            .app_settings_rev
            .load(std::sync::atomic::Ordering::Acquire);
        let before_arc = backend.category_inputs().game_prefixes;
        backend.settings.update_app(|app| {
            app.game.wine_prefix = pfx_shared.to_string_lossy().into_owned();
        });
        let after_rev = backend
            .settings
            .app_settings_rev
            .load(std::sync::atomic::Ordering::Acquire);
        assert!(after_rev > before_rev);
        let after_inputs = backend.category_inputs();
        assert!(!Arc::ptr_eq(&before_arc, &after_inputs.game_prefixes));
        assert!(
            backend
                .cached_library_prefix_index()
                .retains_game(&id_inst, Some(&rec_shared.id)),
            "AppSettings default prefix change must immediately re-index games"
        );
        // Clean up global shared prefix so other tests in the process stay isolated.
        backend.settings.update_app(|app| {
            app.game.wine_prefix.clear();
        });
    });
}

#[cfg(unix)]
#[test]
fn symlinked_prefix_outside_root_matches_managed_prefix_and_settings() {
    let root = init_test_paths();
    let real_dir = tempfile::tempdir().unwrap();
    let link_dir = tempfile::tempdir().unwrap();
    let real_pfx = real_dir.path().join("real-managed");
    std::fs::create_dir_all(real_pfx.join("drive_c")).unwrap();
    let symlink_pfx = link_dir.path().join("external-link-pfx");
    std::os::unix::fs::symlink(&real_pfx, &symlink_pfx).unwrap();
    let _ = root;

    let game = win_game(Runner::Gog, "symlink-game", "Symlink Game");
    let gid = game.id();
    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(StubStore::new(Runner::Gog, vec![game]))]
    })
    .unwrap();
    crate::register(&backend);

    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        backend
            .wait_until_stores_ready(std::time::Duration::from_secs(5))
            .await;
        use crate::PrefixServiceExt as _;

        let rec = backend.rename_prefix(&real_pfx, "Symlink Target").unwrap();
        backend
            .update_prefix_settings(&real_pfx, "enableEsync", Some(serde_json::json!(true)))
            .await
            .unwrap();
        backend.settings.set_game_value(
            &gid,
            "winePrefix",
            Some(serde_json::json!(symlink_pfx.to_string_lossy())),
        );

        let idx = backend.cached_library_prefix_index();
        assert!(
            idx.retains_game(&gid, Some(&rec.id)),
            "symlinked winePrefix outside prefixes_root must match managed prefix"
        );
        let eff = backend.settings.game(&gid);
        assert!(
            eff.enable_esync,
            "3-layer inheritance must resolve managed settings through symlinked winePrefix"
        );
    });
}
