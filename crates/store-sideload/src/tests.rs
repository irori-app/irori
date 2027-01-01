use std::ffi::OsString;

use irori_core::LaunchEnvironment;
use irori_settings_schema::{AppSettings, GameSettings};

use super::*;

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    store: Arc<SideloadStore>,
    bus: EventBus,
}

fn settings() -> SettingsFn {
    Arc::new(|| Arc::new(AppSettings::default()))
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let bus = EventBus::new();
    let store = SideloadStore::with_config_dir(bus.clone(), settings(), root.join("config"));
    Fixture {
        _dir: dir,
        root,
        store,
        bus,
    }
}

fn touch(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"#!/bin/sh\n").unwrap();
}

fn linux_app(exe: &Path) -> SideloadApp {
    SideloadApp {
        title: "Native".into(),
        executable: Some(exe.to_path_buf()),
        platform: if cfg!(target_os = "macos") {
            SideloadPlatform::Mac
        } else if cfg!(windows) {
            SideloadPlatform::Windows
        } else {
            SideloadPlatform::Linux
        },
        ..Default::default()
    }
}

fn request() -> LaunchRequest {
    LaunchRequest {
        settings: GameSettings::default(),
        environment: LaunchEnvironment::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: "/tmp/irori-test.log".into(),
    }
}

#[tokio::test]
async fn account_is_local() {
    let f = fixture();
    assert!(f.store.is_logged_in());
    assert_eq!(f.store.user().unwrap().account_id, "local");
    assert_eq!(f.store.login_flow(), LoginFlow::None);
}

#[tokio::test]
async fn add_edit_remove_persist() {
    let f = fixture();
    let mut events = f.bus.subscribe();
    let exe = f.root.join("games/native/run.sh");
    touch(&exe);
    f.store.init().await.unwrap();
    assert!(f.store.games().is_empty());

    assert!(
        f.store
            .add_app(linux_app(&f.root.join("missing")))
            .await
            .is_err()
    );
    let id = f.store.add_app(linux_app(&exe)).await.unwrap();
    assert_eq!(id.runner, Runner::Sideload);
    assert_eq!(id.app_name.len(), 22);
    assert_eq!(
        events.recv().await.unwrap(),
        Event::LibraryChanged(Runner::Sideload)
    );
    assert_eq!(f.store.game(&id.app_name).unwrap().title, "Native");

    let mut edited = f.store.app(&id.app_name).unwrap();
    edited.title = "Renamed".into();
    edited.description = Some("  First line.\n\nSecond line.\n".into());
    edited.developer = Some(" Studio ".into());
    edited.release_date = Some("2024-05-30".into());
    edited.genres = vec![" Visual novel ".into(), " ".into()];
    f.store.edit_app(&id.app_name, edited).await.unwrap();
    assert!(f.store.edit_app("nope", linux_app(&exe)).await.is_err());

    let reopened =
        SideloadStore::with_config_dir(EventBus::new(), settings(), f.root.join("config"));
    reopened.init().await.unwrap();
    let game = reopened.game(&id.app_name).unwrap();
    assert_eq!(game.title, "Renamed");
    assert_eq!(
        game.description.as_deref(),
        Some("First line.\n\nSecond line.")
    );
    assert_eq!(game.developer.as_deref(), Some("Studio"));
    assert_eq!(game.release_date.as_deref(), Some("2024-05-30"));
    assert_eq!(game.genres, ["Visual novel"]);

    f.store.remove_app(&id.app_name, false).await.unwrap();
    assert!(f.store.games().is_empty());
    assert!(exe.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn missing_program_is_not_installed_until_it_returns() {
    let f = fixture();
    let exe = f.root.join("games/native/run.sh");
    touch(&exe);
    f.store.init().await.unwrap();
    let id = f.store.add_app(linux_app(&exe)).await.unwrap();
    let installed = |store: &SideloadStore| store.game(&id.app_name).unwrap().is_installed;
    assert!(installed(&f.store));

    // Gone: still listed with its details, not installed.
    std::fs::remove_file(&exe).unwrap();
    let wait = |want: bool| {
        let store = f.store.clone();
        async move {
            for _ in 0..100 {
                if installed(&store) == want {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            false
        }
    };
    assert!(wait(false).await, "the watcher saw the program go");
    assert_eq!(f.store.game(&id.app_name).unwrap().title, "Native");
    // Back: installed again without a refresh.
    touch(&exe);
    assert!(wait(true).await, "the watcher saw the program return");

    // Locate: a program somewhere else keeps the app and its details.
    std::fs::remove_file(&exe).unwrap();
    let moved = f.root.join("elsewhere/run.sh");
    touch(&moved);
    f.store
        .import(
            &id.app_name,
            &moved,
            linux_app(&moved).platform.install_platform(),
        )
        .await
        .unwrap();
    let game = f.store.game(&id.app_name).unwrap();
    assert!(game.is_installed);
    assert_eq!(game.title, "Native");
    assert_eq!(
        game.install.as_ref().unwrap().executable,
        moved.display().to_string()
    );
}

#[tokio::test]
async fn uninstall_deletes_own_folder_only() {
    let f = fixture();
    f.store.init().await.unwrap();
    let shared_a = f.root.join("games/shared/a.sh");
    let shared_b = f.root.join("games/shared/b.sh");
    let own = f.root.join("games/own/run.sh");
    for p in [&shared_a, &shared_b, &own] {
        touch(p);
    }
    let a = f.store.add_app(linux_app(&shared_a)).await.unwrap();
    f.store.add_app(linux_app(&shared_b)).await.unwrap();
    let o = f.store.add_app(linux_app(&own)).await.unwrap();

    let err = f
        .store
        .uninstall(
            &a.app_name,
            RemoveArgs {
                delete_files: true,
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("also uses it"), "{err}");
    assert!(f.store.game(&a.app_name).is_some());

    f.store
        .uninstall(
            &o.app_name,
            RemoveArgs {
                delete_files: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(f.store.game(&o.app_name).is_none());
    assert!(!own.parent().unwrap().exists());
    assert!(shared_a.exists());
}

#[tokio::test]
async fn availability_never_hangs() {
    let f = fixture();
    f.store.init().await.unwrap();
    let exe = f.root.join("g/run.sh");
    touch(&exe);
    let id = f.store.add_app(linux_app(&exe)).await.unwrap();
    let web = f
        .store
        .add_app(SideloadApp {
            title: "Web".into(),
            platform: SideloadPlatform::Browser,
            browser_url: Some("example.com".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    let check = |name: String| {
        let store = f.store.clone();
        async move {
            tokio::time::timeout(Duration::from_secs(5), store.is_available(&name))
                .await
                .expect("is_available must not hang")
        }
    };
    assert!(check(id.app_name.to_string()).await);
    assert!(check(web.app_name.to_string()).await);
    assert!(!check("unknown".into()).await);
    std::fs::remove_file(&exe).unwrap();
    assert!(!check(id.app_name.to_string()).await);
}

#[tokio::test]
async fn launches_native_and_windows_apps() {
    let f = fixture();
    f.store.init().await.unwrap();
    let exe = f.root.join("g/run.sh");
    touch(&exe);
    let mut app = linux_app(&exe);
    app.launcher_args = "--fast".into();
    let id = f.store.add_app(app).await.unwrap();
    let plan = f
        .store
        .launch(&id.app_name, &request(), OpContext::detached())
        .await
        .unwrap();
    assert_eq!(plan.command.program, exe);
    assert_eq!(plan.command.args, vec![OsString::from("--fast")]);
    assert_eq!(plan.command.cwd.as_deref(), exe.parent());
    assert!(irori_core::util::is_executable(&exe));

    let win_exe = f.root.join("w/game.exe");
    touch(&win_exe);
    let win = f
        .store
        .add_app(SideloadApp {
            title: "Win".into(),
            executable: Some(win_exe.clone()),
            platform: SideloadPlatform::Windows,
            ..Default::default()
        })
        .await
        .unwrap();
    let result = f
        .store
        .launch(&win.app_name, &request(), OpContext::detached())
        .await;
    if cfg!(windows) {
        let plan = result.unwrap();
        assert_eq!(plan.command.program, win_exe);
        assert!(!plan.track_wineserver);
    } else {
        assert!(result.unwrap_err().to_string().contains("Wine or Proton"));
    }
}

#[tokio::test]
async fn apps_another_launcher_starts_follow_their_folder() {
    let f = fixture();
    f.store.init().await.unwrap();
    let folder = f.root.join("Playnite games/Hades");
    let id = f
        .store
        .add_app(SideloadApp {
            title: "Hades".into(),
            platform: SideloadPlatform::Windows,
            install_folder: Some(folder.clone()),
            launch_link: Some("playnite://playnite/start/abc".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    // Installed while its folder is there.
    assert!(!f.store.game(&id.app_name).unwrap().is_installed);
    assert!(!f.store.is_available(&id.app_name).await);
    std::fs::create_dir_all(&folder).unwrap();
    touch(&folder.join("Hades.exe"));
    f.store.recheck().await;
    assert!(f.store.game(&id.app_name).unwrap().is_installed);
    assert!(f.store.is_available(&id.app_name).await);

    let result = f
        .store
        .launch(&id.app_name, &request(), OpContext::detached())
        .await;
    if cfg!(windows) {
        let plan = result.unwrap();
        assert_eq!(plan.command.program, PathBuf::from("rundll32.exe"));
        assert_eq!(
            plan.command.args.last(),
            Some(&OsString::from("playnite://playnite/start/abc"))
        );
        assert!(plan.watch.is_some());
    } else {
        assert!(result.unwrap_err().to_string().contains("Windows"));
    }

    // Its files are the other launcher's.
    f.store
        .uninstall(
            &id.app_name,
            RemoveArgs {
                delete_files: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(f.store.game(&id.app_name).is_none());
    assert!(folder.join("Hades.exe").is_file());
}

#[tokio::test]
async fn imports_executables_and_folders() {
    let f = fixture();
    f.store.init().await.unwrap();
    let exe = f.root.join("Imported Game/game.exe");
    touch(&exe);
    f.store
        .import("given-id", &exe, InstallPlatform::Windows)
        .await
        .unwrap();
    let g = f.store.game("given-id").unwrap();
    assert_eq!(g.title, "game");
    assert_eq!(
        g.install.as_ref().unwrap().executable,
        exe.to_string_lossy()
    );

    let moved = f.root.join("Moved");
    touch(&moved.join("game.exe"));
    f.store
        .import("given-id", &moved, InstallPlatform::Windows)
        .await
        .unwrap();
    let app = f.store.app("given-id").unwrap();
    assert_eq!(app.executable, Some(moved.join("game.exe")));
    assert_eq!(app.install_folder, Some(moved.clone()));

    let dir = f.root.join("Folder Game");
    touch(&dir.join("start.sh"));
    f.store
        .import("", &dir, InstallPlatform::Linux)
        .await
        .unwrap();
    assert!(f.store.games().iter().any(|g| g.title == "Folder Game"));

    assert!(
        f.store
            .import("x", &exe, InstallPlatform::Browser)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn set_install_path_reroots_executable() {
    let f = fixture();
    f.store.init().await.unwrap();
    let exe = f.root.join("old/bin/run.sh");
    touch(&exe);
    let mut app = linux_app(&exe);
    app.install_folder = Some(f.root.join("old"));
    let id = f.store.add_app(app).await.unwrap();
    f.store
        .set_install_path(&id.app_name, &f.root.join("new"))
        .await
        .unwrap();
    let app = f.store.app(&id.app_name).unwrap();
    assert_eq!(app.executable, Some(f.root.join("new/bin/run.sh")));
    assert_eq!(app.install_folder, Some(f.root.join("new")));
}

#[tokio::test]
async fn corrupt_library_is_moved_aside() {
    let f = fixture();
    let file = f.root.join("config/library.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, b"{not json").unwrap();
    f.store.init().await.unwrap();
    assert!(f.store.games().is_empty());
    assert!(f.root.join("config/library.json.corrupt").exists());
}

#[tokio::test]
async fn install_operations_are_rejected() {
    let f = fixture();
    let out = f
        .store
        .install("x", &InstallRequest::default(), OpContext::detached())
        .await
        .unwrap();
    assert!(matches!(out, Outcome::Error(_)));
    assert!(f.store.updatable_games().await.unwrap().is_empty());
    assert!(
        f.store
            .install_info("x", InstallPlatform::Windows, &InstallInfoQuery::default())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn renaming_windows_app_preserves_existing_prefix_name() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let prefixes = root.join("Prefixes");
    std::fs::create_dir_all(&prefixes).unwrap();
    let prefixes_for_settings = prefixes.clone();
    let settings: SettingsFn = Arc::new(move || {
        Arc::new(AppSettings {
            default_wine_prefix_dir: prefixes_for_settings.display().to_string(),
            ..Default::default()
        })
    });
    let store =
        SideloadStore::with_config_dir(EventBus::new(), settings.clone(), root.join("config"));
    store.init().await.unwrap();

    // 1. Typo fix before any prefix exists keeps `prefix_name` unset.
    let exe = root.join("games/game.exe");
    touch(&exe);
    let id = store
        .add_app(SideloadApp {
            title: "Freelncer".into(),
            executable: Some(exe.clone()),
            platform: SideloadPlatform::Windows,
            ..Default::default()
        })
        .await
        .unwrap();
    let mut edited = store.app(&id.app_name).unwrap();
    edited.title = "Freelancer (2003)".into();
    store.edit_app(&id.app_name, edited).await.unwrap();
    assert_eq!(store.game(&id.app_name).unwrap().prefix_name, None);

    // 2. Once a prefix exists on disk, renaming freezes `prefix_name`.
    let old_prefix = prefixes.join("Freelancer (2003)");
    std::fs::create_dir_all(old_prefix.join("drive_c")).unwrap();
    std::fs::write(old_prefix.join("system.reg"), "").unwrap();

    let mut edited = store.app(&id.app_name).unwrap();
    edited.title = "Freelancer".into();
    store.edit_app(&id.app_name, edited).await.unwrap();
    assert_eq!(
        store.game(&id.app_name).unwrap().prefix_name.as_deref(),
        Some("Freelancer (2003)")
    );

    // 3. Subsequent renames and reload from disk keep the frozen prefix name.
    let mut edited = store.app(&id.app_name).unwrap();
    edited.title = "Freelancer HD".into();
    store.edit_app(&id.app_name, edited).await.unwrap();

    let reopened = SideloadStore::with_config_dir(EventBus::new(), settings, root.join("config"));
    reopened.init().await.unwrap();
    let game = reopened.game(&id.app_name).unwrap();
    assert_eq!(game.title, "Freelancer HD");
    assert_eq!(game.prefix_name.as_deref(), Some("Freelancer (2003)"));
}

#[tokio::test]
async fn renaming_windows_app_preserves_prefix_when_volume_unmounted() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let unmounted_prefixes = root.join("unmounted/Prefixes");
    let prefixes_for_settings = unmounted_prefixes.clone();
    let settings: SettingsFn = Arc::new(move || {
        Arc::new(AppSettings {
            default_wine_prefix_dir: prefixes_for_settings.display().to_string(),
            ..Default::default()
        })
    });
    let store = SideloadStore::with_config_dir(EventBus::new(), settings, root.join("config"));
    store.init().await.unwrap();

    let exe = root.join("unmounted/game.exe");
    touch(&exe);
    let id = store
        .add_app(SideloadApp {
            title: "Freelancer (2003)".into(),
            executable: Some(exe.clone()),
            platform: SideloadPlatform::Windows,
            ..Default::default()
        })
        .await
        .unwrap();

    // Simulate external drive unmounted: both prefixes root and executable disappear.
    irori_core_io::fs_guard::remove_dir_all(root.join("unmounted")).unwrap();

    let mut edited = store.app(&id.app_name).unwrap();
    edited.title = "Freelancer".into();
    store.edit_app(&id.app_name, edited).await.unwrap();
    assert_eq!(
        store.game(&id.app_name).unwrap().prefix_name.as_deref(),
        Some("Freelancer (2003)")
    );
}

#[tokio::test]
async fn editing_executable_directory_reconciles_stale_install_folder() {
    let f = fixture();
    f.store.init().await.unwrap();

    // 1. Flat folder game added with explicit `install_folder` (e.g. via folder scan / installer).
    let old_dir = f.root.join("old-location");
    let old_exe = old_dir.join("game.exe");
    touch(&old_exe);
    let id = f
        .store
        .add_app(SideloadApp {
            title: "Moved Game".into(),
            executable: Some(old_exe),
            platform: SideloadPlatform::Windows,
            install_folder: Some(old_dir.clone()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(
        f.store.game(&id.app_name).unwrap().install_path(),
        Some(old_dir.clone())
    );

    // Changing only `executable` to a new directory must update `install_path` instead of
    // leaving the stale `old_dir` in `GameInfo` (issue #773).
    let new_dir = f.root.join("new-location");
    let new_exe = new_dir.join("game.exe");
    touch(&new_exe);
    let mut edited = f.store.app(&id.app_name).unwrap();
    edited.executable = Some(new_exe.clone());
    f.store.edit_app(&id.app_name, edited).await.unwrap();
    let updated_game = f.store.game(&id.app_name).unwrap();
    assert_eq!(updated_game.install_path(), Some(new_dir.clone()));
    assert_eq!(
        updated_game.install.as_ref().unwrap().executable,
        new_exe.to_string_lossy()
    );
    assert_eq!(f.store.app(&id.app_name).unwrap().install_folder, None);

    // 2. Nested executable (`old_root/Binaries/Win64/Game.exe`) with `install_folder = old_root`:
    // moving to `new_root/Binaries/Win64/Game.exe` re-roots `install_folder` to `new_root`.
    let old_root = f.root.join("unreal-old");
    let old_nested = old_root.join("Binaries/Win64/Game.exe");
    touch(&old_nested);
    let nested_id = f
        .store
        .add_app(SideloadApp {
            title: "Nested Game".into(),
            executable: Some(old_nested),
            platform: SideloadPlatform::Windows,
            install_folder: Some(old_root.clone()),
            ..Default::default()
        })
        .await
        .unwrap();
    let new_root = f.root.join("unreal-new");
    let new_nested = new_root.join("Binaries/Win64/Game.exe");
    touch(&new_nested);
    let mut edited_nested = f.store.app(&nested_id.app_name).unwrap();
    edited_nested.executable = Some(new_nested);
    f.store
        .edit_app(&nested_id.app_name, edited_nested)
        .await
        .unwrap();
    assert_eq!(
        f.store.game(&nested_id.app_name).unwrap().install_path(),
        Some(new_root.clone())
    );
    assert_eq!(
        f.store.app(&nested_id.app_name).unwrap().install_folder,
        Some(new_root.clone())
    );

    // 3. Picking another executable inside the SAME `install_folder` keeps `install_folder`.
    let alt_nested = new_root.join("Binaries/Win64/GameDX12.exe");
    touch(&alt_nested);
    let mut edited_same = f.store.app(&nested_id.app_name).unwrap();
    edited_same.executable = Some(alt_nested);
    f.store
        .edit_app(&nested_id.app_name, edited_same)
        .await
        .unwrap();
    assert_eq!(
        f.store.app(&nested_id.app_name).unwrap().install_folder,
        Some(new_root.clone())
    );

    // 4. Explicitly changing `install_folder` alongside `executable` respects the caller's choice.
    let custom_root = f.root.join("custom-root");
    let custom_exe = f.root.join("elsewhere/run.exe");
    touch(&custom_exe);
    let mut edited_explicit = f.store.app(&nested_id.app_name).unwrap();
    edited_explicit.executable = Some(custom_exe);
    edited_explicit.install_folder = Some(custom_root.clone());
    f.store
        .edit_app(&nested_id.app_name, edited_explicit)
        .await
        .unwrap();
    assert_eq!(
        f.store.app(&nested_id.app_name).unwrap().install_folder,
        Some(custom_root.clone())
    );
    assert_eq!(
        f.store.game(&nested_id.app_name).unwrap().install_path(),
        Some(custom_root)
    );
}

#[tokio::test]
async fn flatpak_apps_launch_ignoring_target_exe_attach_watch_and_never_delete_files() {
    let f = fixture();
    f.store.init().await.unwrap();
    let id = f
        .store
        .add_app(SideloadApp {
            title: "Prism Launcher".into(),
            platform: SideloadPlatform::Linux,
            flatpak_id: Some("org.prismlauncher.PrismLauncher".into()),
            launcher_args: "--launch Survival".into(),
            track: SessionTrack::Process {
                query: "java".into(),
            },
            ..Default::default()
        })
        .await
        .unwrap();

    let game = f.store.game(&id.app_name).unwrap();
    assert_eq!(
        game.flatpak_app_id.as_deref(),
        Some("org.prismlauncher.PrismLauncher")
    );
    assert!(
        f.store
            .executable_candidates(&id.app_name)
            .await
            .unwrap()
            .is_empty()
    );

    if cfg!(target_os = "linux") && !irori_core_io::host::is_flatpak() {
        let mut req = request();
        req.settings.target_exe = "/bin/false".into();
        req.environment.env.insert("MANGOHUD".into(), "1".into());
        let plan = f
            .store
            .launch(&id.app_name, &req, OpContext::detached())
            .await
            .unwrap();
        assert_eq!(plan.command.program, PathBuf::from("flatpak"));
        let args: Vec<String> = plan
            .command
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let app_idx = args
            .iter()
            .position(|a| a == "org.prismlauncher.PrismLauncher")
            .unwrap();
        assert!(args[..app_idx].iter().any(|a| a == "--env=MANGOHUD=1"));
        assert_eq!(args[app_idx + 1], "--launch");
        assert_eq!(args[app_idx + 2], "Survival");
        assert!(plan.watch.is_some());
    }

    // Even with delete_files = true, removal only forgets the library entry.
    f.store
        .uninstall(
            &id.app_name,
            RemoveArgs {
                delete_files: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(f.store.game(&id.app_name).is_none());
}

#[tokio::test]
async fn command_only_app_without_folder_is_installed_and_launches() {
    let f = fixture();
    f.store.init().await.unwrap();
    let id = f
        .store
        .add_app(SideloadApp {
            title: "Custom Command".into(),
            platform: if cfg!(target_os = "macos") {
                SideloadPlatform::Mac
            } else {
                SideloadPlatform::Linux
            },
            command: Some("env FOO=1".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(f.store.game(&id.app_name).unwrap().is_installed);
    assert!(f.store.is_available(&id.app_name).await);
    if cfg!(unix) {
        let plan = f
            .store
            .launch(&id.app_name, &request(), OpContext::detached())
            .await
            .unwrap();
        assert_eq!(plan.command.program, PathBuf::from("env"));
        assert_eq!(plan.command.args, vec![OsString::from("FOO=1")]);
    }
}

#[tokio::test]
async fn synced_app_keeps_id_hint_and_stays_uninstalled_until_located() {
    let f = fixture();

    // Reject unsafe ids.
    assert!(
        f.store
            .add_synced_app(
                "../evil".into(),
                SideloadApp {
                    title: "Bad".into(),
                    ..Default::default()
                },
            )
            .await
            .is_err()
    );

    // Non-browser synced entry strips any remote executable/command/link/flatpak/ms_store and
    // stays uninstalled with `remote_path_hint` preserved.
    let id = f
        .store
        .add_synced_app(
            "abc123XYZ".into(),
            SideloadApp {
                title: "Hollow Knight".into(),
                platform: SideloadPlatform::Windows,
                executable: Some(PathBuf::from("/remote/game.exe")),
                install_folder: Some(PathBuf::from("/remote")),
                command: Some("flatpak run org.example.Game".into()),
                launch_link: Some("playnite://playnite/start/1".into()),
                flatpak_id: Some("org.example.Game".into()),
                ms_store_aumid: Some("Microsoft.MinecraftUWP_8wekyb3d8bbwe!App".into()),
                track: SessionTrack::Process {
                    query: "game".into(),
                },
                launcher_args: "--evil".into(),
                cover_art: Some("https://cdn.example/cover.png".into()),
                remote_path_hint: Some("~/Games/HollowKnight/hollow_knight.exe".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(id, GameId::new(Runner::Sideload, "abc123XYZ"));

    let game = f.store.game("abc123XYZ").unwrap();
    assert!(!game.is_installed);
    assert_eq!(game.flatpak_app_id, None);
    assert_eq!(game.ms_store_aumid, None);
    assert_eq!(
        game.art_cover.as_deref(),
        Some("https://cdn.example/cover.png")
    );
    let install = game.install.as_ref().unwrap();
    assert!(install.executable.is_empty());
    assert!(install.install_path.is_empty());
    assert_eq!(
        install.remote_path_hint.as_deref(),
        Some("~/Games/HollowKnight/hollow_knight.exe")
    );
    assert!(!f.store.is_available("abc123XYZ").await);

    // Editing metadata while still unlinked succeeds and keeps the hint.
    let mut edited = f.store.app("abc123XYZ").unwrap();
    assert_eq!(edited.flatpak_id, None);
    assert_eq!(edited.ms_store_aumid, None);
    assert_eq!(edited.track, SessionTrack::Auto);
    edited.title = "Hollow Knight: Voidheart".into();
    f.store.edit_synced_app("abc123XYZ", edited).await.unwrap();
    let updated = f.store.game("abc123XYZ").unwrap();
    assert_eq!(updated.title, "Hollow Knight: Voidheart");
    assert!(!updated.is_installed);
    assert_eq!(
        updated
            .install
            .as_ref()
            .unwrap()
            .remote_path_hint
            .as_deref(),
        Some("~/Games/HollowKnight/hollow_knight.exe")
    );

    // Locating the local executable installs the game and clears the hint.
    let local_exe = f.root.join("hk/hollow_knight.exe");
    touch(&local_exe);
    f.store
        .import("abc123XYZ", &local_exe, InstallPlatform::Windows)
        .await
        .unwrap();
    let linked = f.store.game("abc123XYZ").unwrap();
    assert!(linked.is_installed);
    assert_eq!(
        linked.install.as_ref().unwrap().executable,
        local_exe.to_string_lossy()
    );
    assert_eq!(linked.install.as_ref().unwrap().remote_path_hint, None);
    assert!(f.store.is_available("abc123XYZ").await);

    // Browser synced entry validates URL and rejects non-http schemes.
    assert!(
        f.store
            .add_synced_app(
                "badweb".into(),
                SideloadApp {
                    title: "Bad Web".into(),
                    platform: SideloadPlatform::Browser,
                    browser_url: Some("file:///etc/passwd".into()),
                    ..Default::default()
                },
            )
            .await
            .is_err()
    );
    let web_id = f
        .store
        .add_synced_app(
            "goodweb1".into(),
            SideloadApp {
                title: "GeForce NOW".into(),
                platform: SideloadPlatform::Browser,
                browser_url: Some("play.geforcenow.com".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let web = f.store.game(&web_id.app_name).unwrap();
    assert!(web.is_installed);
    assert_eq!(
        web.browser_url.as_deref(),
        Some("https://play.geforcenow.com/")
    );
}

#[tokio::test]
async fn ms_store_apps_stay_installed_never_delete_files_and_build_auto_watch() {
    let f = fixture();
    let pkg_dir = f.root.join("WindowsApps/Minecraft");
    std::fs::create_dir_all(&pkg_dir).unwrap();
    let marker = pkg_dir.join("Minecraft.Windows.exe");
    std::fs::write(&marker, b"bin").unwrap();

    let id = f
        .store
        .add_app(SideloadApp {
            title: "Minecraft for Windows".into(),
            platform: SideloadPlatform::Windows,
            ms_store_aumid: Some("Microsoft.MinecraftUWP_8wekyb3d8bbwe!App".into()),
            install_folder: Some(pkg_dir.clone()),
            executable: Some(PathBuf::from("Minecraft.Windows.exe")),
            ..Default::default()
        })
        .await
        .unwrap();

    let info = f.store.game(&id.app_name).unwrap();
    assert!(info.is_installed);
    assert_eq!(
        info.ms_store_aumid.as_deref(),
        Some("Microsoft.MinecraftUWP_8wekyb3d8bbwe!App")
    );
    assert!(f.store.is_available(&id.app_name).await);

    // Auto-watch resolves folder first, then falls back to non-helper exe name.
    assert!(ms_store::auto_watch(Some(&pkg_dir), None).is_some());
    assert!(ms_store::auto_watch(None, Some(Path::new("Minecraft.Windows.exe"))).is_some());
    assert!(ms_store::auto_watch(None, Some(Path::new("gamelaunchhelper.exe"))).is_none());

    if !cfg!(windows) {
        assert!(
            f.store
                .launch(&id.app_name, &request(), OpContext::detached())
                .await
                .is_err()
        );
    }

    // Removing with `delete_files: true` must never delete Microsoft Store files.
    f.store.remove_app(&id.app_name, true).await.unwrap();
    assert!(marker.is_file(), "Microsoft Store files must stay on disk");
    assert!(f.store.game(&id.app_name).is_none());
}

#[tokio::test]
async fn streaming_bom_load_and_empty_refresh_behave_cleanly_with_compact_extras() {
    let f = fixture();
    let mut rx = f.store.bus.subscribe();
    f.store.init().await.unwrap();
    f.store.refresh(false).await.unwrap();
    assert!(
        rx.try_recv().is_err(),
        "empty Sideload init and refresh must not emit spurious LibraryChanged"
    );

    let games_dir = f.root.join("seed-games");
    let exe = games_dir.join("game.sh");
    touch(&exe);
    let cover = f.root.join("cover.png");
    touch(&cover);

    let apps: Vec<StoredApp> = (0..128)
        .map(|i| StoredApp {
            app_name: format!("seed{i:04}"),
            prefix_name: None,
            app: SideloadApp {
                title: format!("Seeded Game {i}"),
                executable: Some(exe.clone()),
                platform: SideloadPlatform::Linux,
                cover_art: Some(cover.to_string_lossy().into_owned()),
                install_folder: Some(games_dir.clone()),
                ..Default::default()
            },
        })
        .collect();
    let payload = format!(
        "\u{FEFF}{}",
        serde_json::to_string(&LibraryFile {
            version: LIBRARY_VERSION,
            apps,
        })
        .unwrap()
    );
    std::fs::create_dir_all(f.store.library_file.parent().unwrap()).unwrap();
    std::fs::write(&f.store.library_file, payload).unwrap();

    f.store.refresh(false).await.unwrap();
    assert!(
        matches!(rx.try_recv(), Ok(Event::LibraryChanged(Runner::Sideload))),
        "transition from empty to non-empty library must emit LibraryChanged"
    );
    assert_eq!(f.store.games().len(), 128);
    {
        let state = f.store.state.read();
        assert!(
            state.extras.is_empty(),
            "explicit install_folder matching executable parent must not allocate AppExtras entries"
        );
        assert_eq!(state.explicit_install_folders.len(), 2);
    }
    let roundtrip = f.store.app("seed0127").unwrap();
    assert_eq!(
        roundtrip.install_folder.as_deref(),
        Some(games_dir.as_path())
    );
    assert_eq!(
        roundtrip.cover_art.as_deref(),
        Some(cover.to_string_lossy().as_ref())
    );
}

#[tokio::test]
async fn studio_examples_load_as_metadata_only_even_when_art_is_missing() {
    let f = fixture();
    let path = f.root.join("library.json");
    std::fs::write(&path, include_bytes!("../tests/fixtures/studio.json")).unwrap();
    let file = files::read_library_streaming(&path).unwrap().unwrap();
    assert_eq!(file.version, LIBRARY_VERSION);
    assert_eq!(file.apps.len(), 8);
    let missing = presence::missing_programs(&file.apps, &presence::TimedOutDirs::default()).await;
    assert_eq!(missing.len(), file.apps.len());
    for item in file.apps {
        assert!(item.app_name.starts_with("demo-"));
        assert!(missing.contains(&item.app_name));
        let a = item.app;
        assert_eq!(
            a,
            SideloadApp {
                title: a.title.clone(),
                platform: SideloadPlatform::Linux,
                description: a.description.clone(),
                developer: a.developer.clone(),
                release_date: a.release_date.clone(),
                genres: a.genres.clone(),
                ..Default::default()
            }
        );
    }
}
