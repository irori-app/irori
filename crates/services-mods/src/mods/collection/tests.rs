use std::sync::Once;
use std::time::Duration;

use irori_core::{GameId, Paths, Runner};
use irori_mods::nexus::collections::plan::{Origin, PlanMod};
use irori_services::Backend;

use super::*;
use crate::ModsServiceExt as _;

/// Keep every file the backend writes in a private temporary directory.
fn isolate_paths() {
    static ONCE: Once = Once::new();
    let root = std::env::temp_dir().join(format!("irori-services-mods-{}", std::process::id()));
    ONCE.call_once(|| {
        let _ = irori_core_io::fs_guard::remove_dir_all(&root);
        Paths::init(Paths::under(&root));
    });
    assert!(
        Paths::get().config.starts_with(&root),
        "a test used Irori's folders before isolate_paths(); call it first there"
    );
}

fn test_game_id() -> GameId {
    GameId::new(Runner::Steam, "489830")
}

fn nexus_mod(index: usize, mod_id: u64, file_id: u64, optional: bool) -> PlanMod {
    PlanMod {
        index,
        name: format!("Mod {index}"),
        version: String::new(),
        author: String::new(),
        file_name: String::new(),
        addon: false,
        size_bytes: 0,
        optional,
        phase: 0,
        origin: Origin::Nexus {
            domain: "skyrimspecialedition".into(),
            mod_id,
            file_id,
        },
        md5: None,
        choices: None,
    }
}

fn link(mod_id: u64, file_id: u64) -> NxmLink {
    NxmLink {
        domain: "skyrimspecialedition".into(),
        mod_id,
        file_id,
        key: Some("k".into()),
        expires: Some(1),
    }
}

#[test]
fn optional_mods_are_in_a_run_only_when_chosen() {
    let mods = vec![nexus_mod(0, 1, 10, false), nexus_mod(1, 2, 20, true)];
    let run = CollectionRun::from_mods(test_game_id(), "Pack".into(), mods);
    assert_eq!(run.mods().len(), 2);
    assert!(matches!(run.items()[0], ItemState::Waiting));
}

#[test]
fn a_link_or_archive_goes_only_to_the_run_waiting_for_that_file() {
    let run = CollectionRun::from_mods(
        test_game_id(),
        "Pack".into(),
        vec![nexus_mod(0, 1, 10, false), nexus_mod(1, 2, 20, false)],
    );
    assert!(!run.take_link(&link(2, 20)), "nothing waits yet");
    run.set(
        1,
        ItemState::NeedsLink {
            domain: "skyrimspecialedition".into(),
            mod_id: 2,
            file_id: 20,
            page: "p".into(),
        },
    );
    assert!(!run.take_link(&link(2, 99)), "another file of the mod");
    assert!(!run.take_link(&link(1, 10)), "that mod does not wait");
    assert!(run.take_link(&link(2, 20)));
    assert!(matches!(
        run.inner.lock().deliveries.get(&1),
        Some(FreeDelivery::Link(l)) if l.file_id == 20
    ));

    run.inner.lock().deliveries.clear();
    assert!(run.take_archive("skyrimspecialedition", 2, 20, "/tmp/m.zip".into()));
    assert!(matches!(
        run.inner.lock().deliveries.get(&1),
        Some(FreeDelivery::Archive(p)) if p == &PathBuf::from("/tmp/m.zip")
    ));
}

#[tokio::test]
async fn notify_wait_wakes_immediately_on_file_skip_or_cancel() {
    let run = CollectionRun::from_mods(
        test_game_id(),
        "Pack".into(),
        vec![nexus_mod(0, 1, 10, false)],
    );
    let waiting = {
        let run = run.clone();
        tokio::spawn(async move { run.wait(0, |i| i.files.remove(&0)).await })
    };
    tokio::task::yield_now().await;
    run.provide_file(0, "/tmp/a.zip".into());
    assert_eq!(
        tokio::time::timeout(Duration::from_millis(200), waiting)
            .await
            .ok()
            .and_then(|r| r.ok())
            .flatten(),
        Some(PathBuf::from("/tmp/a.zip"))
    );

    run.skip(0);
    assert_eq!(run.wait(0, |i| i.files.remove(&0)).await, None);

    let run = CollectionRun::from_mods(
        test_game_id(),
        "Pack".into(),
        vec![nexus_mod(0, 1, 10, false)],
    );
    let waiting = {
        let run = run.clone();
        tokio::spawn(async move { run.wait(0, |i| i.files.remove(&0)).await })
    };
    tokio::task::yield_now().await;
    run.cancel();
    assert_eq!(
        tokio::time::timeout(Duration::from_millis(200), waiting)
            .await
            .ok()
            .and_then(|r| r.ok())
            .flatten(),
        None
    );
}

#[test]
fn merge_plugin_order_preserves_unrelated_user_plugins() {
    let existing = vec![
        "Custom.esp".to_string(),
        "B.esp".to_string(),
        "KeepMe.esp".to_string(),
    ];
    let collection = vec!["A.esp".to_string(), "b.esp".to_string()];
    assert_eq!(
        merge_plugin_order(&existing, &collection),
        vec!["Custom.esp", "KeepMe.esp", "A.esp", "b.esp"]
    );
}

#[test]
fn a_download_name_is_the_last_part_of_the_link_and_safe() {
    assert_eq!(
        file_name_of("https://example.org/dl/Pack-1.2.zip?token=a/b"),
        "Pack-1.2.zip"
    );
    assert_eq!(file_name_of("https://example.org/"), "download.zip");
    assert!(!file_name_of("https://example.org/..%2f..%2fx").contains('/'));
}

#[tokio::test]
async fn an_install_that_stopped_half_way_can_be_removed() -> Result<()> {
    isolate_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new())?;
    let id = GameId::new(irori_core::Runner::Gog, "collection-removal");
    let lib = ModLibrary::for_game(&id);
    let source = ModSource::Nexus {
        domain: "skyrimspecialedition".into(),
        mod_id: 1,
        file_id: 10,
    };
    let entry = irori_mods::ModEntry {
        id: "one".into(),
        ..new_entry("One".into(), None, source.clone())
    };
    lib.save(&irori_mods::ModList {
        mods: vec![entry],
        ..Default::default()
    })?;

    Svc(&backend)
        .record_collection_mod(&id, "slug".into(), "Pack".into(), source, true)
        .await?;
    let installed = backend.installed_collections(&id).await?;
    assert_eq!(installed.iter().map(|c| c.mods).collect::<Vec<_>>(), [1]);
    let removal = backend
        .collection_removal(&id, "slug".into(), Vec::new())
        .await?;
    assert!(removal.tracked && removal.mods.iter().all(|m| m.by_default()));

    backend
        .uninstall_collection(&id, "slug".into(), vec!["one".into()])
        .await?;
    assert!(lib.load()?.mods.is_empty());
    assert!(lib.collections()?.is_empty());
    Ok(())
}
