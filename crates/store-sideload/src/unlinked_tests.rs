use std::path::{Path, PathBuf};
use std::sync::Arc;

use irori_core::{EventBus, RemoveArgs, Runner, Store as _};
use irori_settings_schema::{AppSettings, SettingsFn};

use crate::{SideloadApp, SideloadPlatform, SideloadStore};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    store: Arc<SideloadStore>,
}

fn settings() -> SettingsFn {
    Arc::new(|| Arc::new(AppSettings::default()))
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    // Nest so `fs_guard::ensure_deletable` permits deleting per-game folders.
    let root = dir.path().join("irori-test").join("sandbox");
    std::fs::create_dir_all(&root).unwrap();
    let store = SideloadStore::with_config_dir(EventBus::new(), settings(), root.join("config"));
    Fixture {
        _dir: dir,
        root,
        store,
    }
}

fn touch(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"#!/bin/sh\n").unwrap();
}

fn host_platform() -> SideloadPlatform {
    if cfg!(target_os = "macos") {
        SideloadPlatform::Mac
    } else if cfg!(windows) {
        SideloadPlatform::Windows
    } else {
        SideloadPlatform::Linux
    }
}

#[tokio::test]
async fn add_uninstalled_app_persists_stays_uninstalled_and_can_be_located_later() {
    let f = fixture();
    f.store.init().await.unwrap();

    // Rejects browser apps and empty titles.
    assert!(
        f.store
            .add_uninstalled_app(SideloadApp {
                title: "   ".into(),
                platform: host_platform(),
                ..Default::default()
            })
            .await
            .is_err()
    );
    assert!(
        f.store
            .add_uninstalled_app(SideloadApp {
                title: "Web Game".into(),
                platform: SideloadPlatform::Browser,
                browser_url: Some("https://example.invalid".into()),
                ..Default::default()
            })
            .await
            .is_err()
    );

    let id = f
        .store
        .add_uninstalled_app(SideloadApp {
            title: "  Hollow Knight  ".into(),
            platform: host_platform(),
            cover_art: Some("https://example.invalid/cover.png".into()),
            background_art: Some("https://example.invalid/bg.png".into()),
            developer: Some("Team Cherry".into()),
            release_date: Some("2017-02-24".into()),
            genres: vec!["Metroidvania".into()],
            description: Some("Tracked before install.".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(id.runner, Runner::Sideload);

    let game = f.store.game(&id.app_name).unwrap();
    assert!(!game.is_installed);
    assert_eq!(game.title, "Hollow Knight");
    assert_eq!(
        game.art_cover.as_deref(),
        Some("https://example.invalid/cover.png")
    );
    assert_eq!(game.developer.as_deref(), Some("Team Cherry"));
    assert_eq!(
        game.installed_platform(),
        Some(host_platform().install_platform())
    );
    assert!(!f.store.is_available(&id.app_name).await);

    // Recheck keeps it uninstalled, and reloading from disk preserves everything.
    f.store.recheck().await;
    assert!(!f.store.game(&id.app_name).unwrap().is_installed);

    let reopened =
        SideloadStore::with_config_dir(EventBus::new(), settings(), f.root.join("config"));
    reopened.init().await.unwrap();
    let persisted = reopened.game(&id.app_name).unwrap();
    assert!(!persisted.is_installed);
    assert_eq!(persisted.title, "Hollow Knight");
    assert_eq!(
        persisted.art_background.as_deref(),
        Some("https://example.invalid/bg.png")
    );

    // Later locating the executable via `Store::import` links it and keeps id/art/metadata.
    let exe = f.root.join("games/hollow-knight/run.sh");
    touch(&exe);
    f.store
        .import(&id.app_name, &exe, host_platform().install_platform())
        .await
        .unwrap();
    let linked = f.store.game(&id.app_name).unwrap();
    assert!(linked.is_installed);
    assert_eq!(linked.title, "Hollow Knight");
    assert_eq!(
        linked.art_cover.as_deref(),
        Some("https://example.invalid/cover.png")
    );
    assert_eq!(
        linked.install.as_ref().map(|i| i.executable.as_str()),
        Some(exe.to_string_lossy().as_ref())
    );
}

#[tokio::test]
async fn uninstall_with_keep_in_library_unlinks_and_optionally_deletes_files() {
    let f = fixture();
    f.store.init().await.unwrap();

    let exe_keep = f.root.join("games/celeste/celeste.sh");
    touch(&exe_keep);
    let keep_id = f
        .store
        .add_app(SideloadApp {
            title: "Celeste".into(),
            executable: Some(exe_keep.clone()),
            platform: host_platform(),
            cover_art: Some("https://example.invalid/celeste.png".into()),
            developer: Some("EXOK".into()),
            ..Default::default()
        })
        .await
        .unwrap();

    // Keep in library + delete_files: false -> unlinked, files stay on disk.
    f.store
        .uninstall(
            &keep_id.app_name,
            RemoveArgs {
                delete_files: false,
                keep_in_library: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(exe_keep.is_file());
    let unlinked = f.store.game(&keep_id.app_name).unwrap();
    assert!(!unlinked.is_installed);
    assert_eq!(unlinked.title, "Celeste");
    assert_eq!(
        unlinked.art_cover.as_deref(),
        Some("https://example.invalid/celeste.png")
    );
    assert_eq!(unlinked.developer.as_deref(), Some("EXOK"));
    assert!(f.store.app(&keep_id.app_name).unwrap().executable.is_none());

    // Removing the already-uninstalled entry with keep_in_library: false deletes it from library.json.
    f.store
        .uninstall(
            &keep_id.app_name,
            RemoveArgs {
                delete_files: false,
                keep_in_library: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(f.store.game(&keep_id.app_name).is_none());

    // Keep in library + delete_files: true -> deletes folder and keeps uninstalled entry.
    let exe_del = f.root.join("games/hades/hades.sh");
    touch(&exe_del);
    let del_id = f
        .store
        .add_app(SideloadApp {
            title: "Hades".into(),
            executable: Some(exe_del.clone()),
            platform: host_platform(),
            ..Default::default()
        })
        .await
        .unwrap();
    f.store
        .uninstall(
            &del_id.app_name,
            RemoveArgs {
                delete_files: true,
                keep_in_library: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(!exe_del.parent().unwrap().exists());
    let kept = f.store.game(&del_id.app_name).unwrap();
    assert!(!kept.is_installed);
    assert_eq!(kept.title, "Hades");

    // Edit installed app directly into uninstalled state.
    let exe_edit = f.root.join("games/dead-cells/run.sh");
    touch(&exe_edit);
    let edit_id = f
        .store
        .add_app(SideloadApp {
            title: "Dead Cells".into(),
            executable: Some(exe_edit.clone()),
            platform: host_platform(),
            ..Default::default()
        })
        .await
        .unwrap();
    let mut edited = f.store.app(&edit_id.app_name).unwrap();
    edited.developer = Some("Motion Twin".into());
    f.store
        .edit_uninstalled_app(&edit_id.app_name, edited)
        .await
        .unwrap();
    let edited_game = f.store.game(&edit_id.app_name).unwrap();
    assert!(!edited_game.is_installed);
    assert_eq!(edited_game.developer.as_deref(), Some("Motion Twin"));
    assert!(exe_edit.is_file());
}

#[tokio::test]
async fn unlink_refuses_shared_folder_deletion_before_mutating_library() {
    let f = fixture();
    f.store.init().await.unwrap();

    let shared = f.root.join("games/shared");
    let exe_a = shared.join("a.sh");
    let exe_b = shared.join("b.sh");
    touch(&exe_a);
    touch(&exe_b);
    let a = f
        .store
        .add_app(SideloadApp {
            title: "Game A".into(),
            executable: Some(exe_a.clone()),
            platform: host_platform(),
            ..Default::default()
        })
        .await
        .unwrap();
    let _b = f
        .store
        .add_app(SideloadApp {
            title: "Game B".into(),
            executable: Some(exe_b.clone()),
            platform: host_platform(),
            ..Default::default()
        })
        .await
        .unwrap();

    let err = f
        .store
        .uninstall(
            &a.app_name,
            RemoveArgs {
                delete_files: true,
                keep_in_library: true,
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("also uses it"), "{err}");
    assert!(shared.is_dir());
    // Refusal happened before mutating library.json: Game A remains installed.
    assert!(f.store.game(&a.app_name).unwrap().is_installed);
    assert_eq!(
        f.store.app(&a.app_name).unwrap().executable.as_deref(),
        Some(exe_a.as_path())
    );
}
