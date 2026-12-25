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
