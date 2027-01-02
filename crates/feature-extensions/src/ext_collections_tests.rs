use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use gpui_kit::TestAppContext;
use irori_core::{GameInfo, Paths, Runner};

use super::*;

fn sample_library() -> LibrarySnapshot {
    let games = vec![Arc::new(GameInfo {
        runner: Some(Runner::Steam),
        app_name: "620".into(),
        title: "Portal 2".into(),
        is_installed: true,
        ..Default::default()
    })];
    LibrarySnapshot::new(
        7,
        irori_services::copies::Grouped {
            entries: games,
            ..Default::default()
        },
        HashMap::new(),
    )
}

#[test]
fn only_collection_inputs_and_extensions_change_the_result_key() {
    let mut library = sample_library();
    let mut user = UserData::default();
    let key = library.games[0].id().key();
    let before = input_revision(&build_inputs(&library, &user), 1);
    user.favourites.insert(key.clone());
    assert_eq!(input_revision(&build_inputs(&library, &user), 1), before);
    Arc::make_mut(&mut library.games[0])
        .store_tags
        .push("Puzzle".into());
    let tagged = input_revision(&build_inputs(&library, &user), 1);
    assert_ne!(tagged, before);
    user.overrides.entry(key).or_default().genres = Some(vec!["Co-op".into()]);
    let edited = build_inputs(&library, &user);
    assert_ne!(input_revision(&edited, 1), tagged);
    assert_ne!(input_revision(&edited, 1), input_revision(&edited, 2));
}

#[test]
fn hidden_titles_never_enter_a_collection_payload() {
    let mut library = sample_library();
    let mut user = UserData::default();
    user.hidden.insert(library.games[0].id().key());
    assert!(build_inputs(&library, &user).is_empty());
    user.hidden.clear();
    Arc::make_mut(&mut library.games[0]).store_hidden = true;
    assert!(build_inputs(&library, &user).is_empty());
}

#[gpui_kit::test]
async fn evaluate_extension_collections_skips_with_zero_spawns_when_empty_or_suppressed(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    static TEST_ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
    let root = TEST_ROOT.get_or_init(|| {
        let dir =
            std::env::temp_dir().join(format!("irori-ext-colls-ui-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        dir
    });
    let _ = Paths::init(Paths::under(root));

    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let lib = sample_library();
    let user = UserData::default();

    assert!(!has_eligible_extensions(&backend));
    let out = evaluate_extension_collections(&backend, &lib, &user).await;
    assert!(out.is_empty());
    assert_eq!(backend.ext_host.active_worker_count(), 0);

    backend.ext_host.set_suppressed(true);
    assert!(!has_eligible_extensions(&backend));
    let out = evaluate_extension_collections(&backend, &lib, &user).await;
    assert!(out.is_empty());
    assert_eq!(backend.ext_host.active_worker_count(), 0);
}
