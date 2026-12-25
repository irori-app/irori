use super::*;
use crate::test_support::{StubStore, init_test_paths, win_game};
use irori_core::Runner;
use irori_services::Backend;
use std::sync::Arc;

#[test]
fn rename_clone_and_delete_guards_work_offline() {
    let root = init_test_paths();
    let pfx_a = root.join("prefixes/alpha");
    let pfx_clone = root.join("prefixes/alpha-clone");
    std::fs::create_dir_all(pfx_a.join("drive_c")).unwrap();
    std::fs::write(pfx_a.join("system.reg"), "#arch=win64\n").unwrap();

    let game = win_game(Runner::Gog, "ops-linked-game", "Linked RPG");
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

        let rec = backend.rename_prefix(&pfx_a, "RPG Workbench").unwrap();
        assert_eq!(rec.name, "RPG Workbench");
        assert_eq!(
            backend.prefix_display_name(&pfx_a).as_deref(),
            Some("RPG Workbench")
        );

        backend
            .update_prefix_settings(&pfx_a, "enableHDR", Some(serde_json::json!(true)))
            .await
            .unwrap();
        let cloned = backend
            .clone_prefix(
                &pfx_a,
                "RPG Copy".into(),
                pfx_clone.clone(),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(cloned.name, "RPG Copy");
        assert!(cloned.settings.is_overridden("enableHDR"));
        assert!(pfx_clone.join("system.reg").is_file());

        backend
            .move_game_to_prefix(&gid, Some(pfx_a.clone()))
            .unwrap();
        #[cfg(not(windows))]
        {
            let refused = backend.delete_prefix(&pfx_a, false, false).await.unwrap();
            assert_eq!(
                refused,
                DeletePrefixOutcome::RefusedLinkedGames(vec!["Linked RPG".into()])
            );
        }

        let ok = backend.delete_prefix(&pfx_a, false, true).await.unwrap();
        assert_eq!(ok, DeletePrefixOutcome::Deleted);
        assert!(pfx_a.join("system.reg").is_file());
    });
}

#[test]
fn prefix_detail_and_delete_refuse_arbitrary_host_dirs_and_tool_only_prefixes() {
    let root = init_test_paths();
    let random_dir = root.join("documents/work/unrelated");
    std::fs::create_dir_all(&random_dir).unwrap();
    let sentinel = random_dir.join("notes.txt");
    std::fs::write(&sentinel, b"keep").unwrap();

    let tool_pfx = root.join("prefixes/tools-only");
    std::fs::create_dir_all(tool_pfx.join("drive_c")).unwrap();
    std::fs::write(tool_pfx.join("system.reg"), "#arch=win64\n").unwrap();

    let tool = win_game(Runner::Sideload, "mo2-only-tool", "Mod Organizer 2");
    let tool_id = tool.id();

    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(StubStore::new(Runner::Sideload, vec![tool]))]
    })
    .unwrap();
    crate::register(&backend);

    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        backend
            .wait_until_stores_ready(std::time::Duration::from_secs(5))
            .await;
        use crate::PrefixServiceExt as _;

        // Non-prefix host directories are rejected by both prefix_detail and delete_prefix.
        assert!(backend.prefix_detail(&random_dir).await.is_err());
        assert!(
            backend
                .delete_prefix(&random_dir, true, true)
                .await
                .is_err()
        );
        assert!(sentinel.is_file());

        // A prefix with only registered tools still triggers RefusedLinkedGames unless forced.
        backend
            .move_game_to_prefix(&tool_id, Some(tool_pfx.clone()))
            .unwrap();
        backend
            .register_prefix_tool(&tool_pfx, &tool_id, false)
            .unwrap();
        let refused = backend
            .delete_prefix(&tool_pfx, false, false)
            .await
            .unwrap();
        assert_eq!(
            refused,
            DeletePrefixOutcome::RefusedLinkedGames(vec!["Mod Organizer 2".into()])
        );
    });
}
