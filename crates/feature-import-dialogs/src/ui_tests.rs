//! Offline UI test harness for `irori-import-dialogs`.

use std::path::Path;
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

use crate::dialogs::sideload::SideloadDialog;
use anyhow::{Result, bail};
use gpui_kit::TestAppContext;
use gpui_kit::{AppContext as _, Bounds, Entity, WindowBounds, WindowOptions, px, size};
use irori_sideload::{SideloadApp, SideloadPlatform, SideloadStore};

use irori_core::{
    ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LoginFlow, Outcome, Paths, RemoveArgs, Runner, Store, UpdateRequest, UserInfo,
    async_trait,
};
use irori_services::Backend;
use irori_settings_schema::{DynStore, LaunchRequest, OpContext};
use irori_ui::models;

struct MemoryStore {
    games: Vec<Arc<GameInfo>>,
}

impl MemoryStore {
    fn new() -> Arc<Self> {
        let game = |app: &str, title: &str, installed: bool| {
            let install = (app == "3").then(|| irori_core::InstalledInfo {
                install_path: "/nonexistent/irori-import-dialogs-test/hades".into(),
                ..Default::default()
            });
            Arc::new(
                GameInfo {
                    runner: Some(Runner::Gog),
                    app_name: app.into(),
                    title: title.into(),
                    is_installed: installed,
                    installable: true,
                    install,
                    ..Default::default()
                }
                .finalize(),
            )
        };
        Arc::new(Self {
            games: vec![
                game("1", "Alan Wake", false),
                game("2", "Celeste", true),
                game("3", "Hades", true),
                game("4", "Inside", false),
                game("5", "Outer Wilds", true),
            ],
        })
    }
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for MemoryStore {
    fn runner(&self) -> Runner {
        Runner::Gog
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        Some(UserInfo {
            account_id: "1".into(),
            display_name: "Tester".into(),
        })
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    async fn login(&self, _: &str) -> Result<UserInfo> {
        bail!("not supported")
    }
    async fn logout(&self) -> Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.games.clone()
    }
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.games.iter().find(|g| g.app_name == app_name).cloned()
    }
    async fn extra_info(&self, _: &str) -> Result<ExtraInfo> {
        Ok(ExtraInfo::default())
    }
    async fn install_info(
        &self,
        _: &str,
        _: InstallPlatform,
        _: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        bail!("not supported")
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        bail!("not supported")
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!("not supported")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!("not supported")
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("not supported")
    }
}

pub(crate) static UI_TEST_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

pub(crate) struct TestBackend {
    backend: Backend,
    _guard: parking_lot::MutexGuard<'static, ()>,
}

impl std::ops::Deref for TestBackend {
    type Target = Backend;
    fn deref(&self) -> &Self::Target {
        &self.backend
    }
}

pub(crate) fn isolate_paths() -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("irori-import-dialogs-ui-{}", std::process::id()));
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ = irori_core_io::fs_guard::remove_dir_all(&root);
        Paths::init(Paths::under(&root));
    });
    root
}

fn reset_isolated_root(root: &Path) {
    let paths = Paths::get();
    assert!(paths.config.starts_with(root));
    for dir in [&paths.config, &paths.data, &paths.cache] {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => panic!("read isolated test dir {}: {err}", dir.display()),
        };
        for entry in entries {
            let entry = entry.expect("read isolated test entry");
            let path = entry.path();
            if entry.file_type().expect("stat").is_dir() {
                irori_core_io::fs_guard::remove_dir_all(&path).expect("clear dir");
            } else {
                std::fs::remove_file(&path).expect("clear file");
            }
        }
    }
}

pub(crate) fn start(cx: &mut TestAppContext) -> TestBackend {
    let guard = UI_TEST_LOCK.lock();
    let root = isolate_paths();
    reset_isolated_root(&root);
    cx.executor().allow_parking();
    let games = MemoryStore::new().games.clone();
    let expected = games.len();
    let store: DynStore = Arc::new(MemoryStore { games });
    let backend = Backend::start_for_tests(move |_, _| vec![store]).expect("backend starts");
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while cx.read(|cx| models(cx).library.read(cx).snapshot.games.len()) < expected {
        assert!(Instant::now() < deadline, "library never loaded");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    TestBackend {
        backend,
        _guard: guard,
    }
}

#[gpui_kit::test]
fn editing_an_app_keeps_and_changes_its_description(cx: &mut TestAppContext) {
    let backend = start(cx);
    let settings = backend.settings.clone();
    let store = SideloadStore::new(backend.bus.clone(), Arc::new(move || settings.app()));
    cx.update(|cx| {
        crate::install_sideload_store(crate::test_ports::sideload_port(store.clone()), cx)
    });
    let id = backend
        .runtime()
        .block_on(store.add_app(SideloadApp {
            title: "Visual novel".into(),
            platform: SideloadPlatform::Browser,
            browser_url: Some("https://example.com/".into()),
            description: Some("A quiet story.".into()),
            ..Default::default()
        }))
        .expect("app added");

    let app_name = id.app_name.to_string();
    let (window, dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| SideloadDialog::with_app(Some(app_name), None, window, cx))
            })
        })
        .expect("window opens");
    cx.run_until_parked();

    let kept = cx.read(|cx| dialog.read(cx).collect(cx));
    assert_eq!(kept.description.as_deref(), Some("A quiet story."));

    cx.update_window(window, |_, window, cx| {
        let description = dialog.read(cx).description.clone();
        description.update(cx, |state, cx| {
            state.set_value("A louder story.", window, cx)
        });
    })
    .unwrap();
    let changed = cx.read(|cx| dialog.read(cx).collect(cx));
    assert_eq!(changed.description.as_deref(), Some("A louder story."));
}

#[gpui_kit::test]
fn editing_sideload_executable_reconciles_install_folder_live_and_on_save(cx: &mut TestAppContext) {
    struct TempDirGuard(std::path::PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = irori_core_io::fs_guard::remove_dir_all(&self.0);
        }
    }

    let backend = start(cx);
    let root =
        std::env::temp_dir().join(format!("irori-sideload-edit-test-{}", std::process::id()));
    let _ = irori_core_io::fs_guard::remove_dir_all(&root);
    let tmp = TempDirGuard(root.clone());
    let old_dir = tmp.0.join("old-dir");
    let new_dir = tmp.0.join("new-dir");
    let custom_dir = tmp.0.join("custom-dir");
    std::fs::create_dir_all(&old_dir).expect("create old dir");
    std::fs::create_dir_all(&new_dir).expect("create new dir");
    std::fs::create_dir_all(&custom_dir).expect("create custom dir");
    let old_exe = old_dir.join("game.exe");
    let new_exe = new_dir.join("game.exe");
    std::fs::write(&old_exe, b"MZ").expect("write old exe");
    std::fs::write(&new_exe, b"MZ").expect("write new exe");

    let settings = backend.settings.clone();
    let store = SideloadStore::with_config_dir(
        backend.bus.clone(),
        Arc::new(move || settings.app()),
        tmp.0.join("sideload-config"),
    );
    backend.runtime().block_on(store.init()).expect("init");
    cx.update(|cx| {
        crate::install_sideload_store(crate::test_ports::sideload_port(store.clone()), cx)
    });

    let id = backend
        .runtime()
        .block_on(store.add_app(SideloadApp {
            title: "Moved App".into(),
            executable: Some(old_exe.clone()),
            platform: SideloadPlatform::Windows,
            install_folder: Some(old_dir.clone()),
            ..Default::default()
        }))
        .expect("app added");

    let app_name = id.app_name.to_string();
    let (window, dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| SideloadDialog::with_app(Some(app_name), None, window, cx))
            })
        })
        .expect("window opens");
    cx.run_until_parked();

    // Moving executable via Browse to a new folder clears stale `install_folder` live in the form.
    cx.update_window(window, |_, window, cx| {
        dialog.update(cx, |d, cx| {
            d.browse_executable_for_test(new_exe.clone(), window, cx);
        });
    })
    .expect("browse executable");
    cx.run_until_parked();

    let collected = cx.read(|cx| dialog.read(cx).collect(cx));
    assert_eq!(collected.executable.as_deref(), Some(new_exe.as_path()));
    assert_eq!(collected.install_folder, None);
    assert_eq!(collected.install_dir(), Some(new_dir.clone()));

    // Manually choosing an explicit `install_folder` via Browse stops auto-syncing on further exe edits.
    cx.update_window(window, |_, window, cx| {
        dialog.update(cx, |d, cx| {
            d.browse_install_folder_for_test(custom_dir.clone(), window, cx);
        });
    })
    .expect("browse custom install folder");
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        dialog.update(cx, |d, cx| {
            d.browse_executable_for_test(old_exe.clone(), window, cx);
        });
    })
    .expect("browse executable after custom folder");
    cx.run_until_parked();
    let with_custom = cx.read(|cx| dialog.read(cx).collect(cx));
    assert_eq!(
        with_custom.install_folder.as_deref(),
        Some(custom_dir.as_path())
    );
}

#[gpui_kit::test]
fn a_dropped_file_opens_add_game_filled_in(cx: &mut TestAppContext) {
    use irori_ui::store_ports::sideload::{SideloadApp, SideloadPlatform};

    let _backend = start(cx);
    let prefill = SideloadApp {
        title: "Hollow Knight".into(),
        executable: Some("/games/hk/Hollow_Knight.exe".into()),
        platform: SideloadPlatform::Windows,
        launcher_args: "-windowed".into(),
        ..Default::default()
    };
    let (_window, dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| SideloadDialog::with_app(None, Some(prefill), window, cx))
            })
        })
        .expect("window opens");
    cx.run_until_parked();
    let app = cx.read(|cx| dialog.read(cx).collect(cx));
    assert_eq!(app.title, "Hollow Knight");
    assert_eq!(
        app.executable.as_deref(),
        Some(Path::new("/games/hk/Hollow_Knight.exe"))
    );
    assert_eq!(app.platform, SideloadPlatform::Windows);
    assert_eq!(app.launcher_args, "-windowed");
}

#[gpui_kit::test]
fn installer_detection_fills_single_executable_and_asks_for_multiple(cx: &mut TestAppContext) {
    use crate::dialogs::sideload::InstallerRun;
    use irori_ui::store_ports::sideload::{
        DetectionOutcome, InstalledCandidate, PrefixSnapshot, SideloadApp, SideloadPlatform,
    };

    let _backend = start(cx);
    let prefill = SideloadApp {
        title: "Skyrim".into(),
        platform: SideloadPlatform::Windows,
        ..Default::default()
    };
    let (window, dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| SideloadDialog::with_app(None, Some(prefill), window, cx))
            })
        })
        .expect("window opens");
    cx.run_until_parked();

    let run = InstallerRun {
        prefix: "/pfx".into(),
        snapshot: Arc::new(PrefixSnapshot::default()),
        installer: "/tmp/setup.exe".into(),
        extra_dir: None,
        log_file: None,
    };

    // 1. Single detected executable fills Executable, Install folder and Arguments automatically.
    let single = InstalledCandidate {
        executable: "/pfx/drive_c/Games/Skyrim/SkyrimSE.exe".into(),
        args: "-fullscreen".into(),
        install_folder: Some("/pfx/drive_c/Games/Skyrim".into()),
        label: None,
        from_shortcut: false,
    };
    cx.update_window(window, |_, window, cx| {
        dialog.update(cx, |d, cx| {
            d.apply_detection(
                run.clone(),
                DetectionOutcome::Picked(single.clone()),
                window,
                cx,
            );
        });
    })
    .unwrap();
    let app = cx.read(|cx| dialog.read(cx).collect(cx));
    assert_eq!(
        app.executable.as_deref(),
        Some(Path::new("/pfx/drive_c/Games/Skyrim/SkyrimSE.exe"))
    );
    assert_eq!(
        app.install_folder.as_deref(),
        Some(Path::new("/pfx/drive_c/Games/Skyrim"))
    );
    assert_eq!(app.launcher_args, "-fullscreen");

    // 2. Multiple detected executables wait for the user to choose one.
    let launcher = InstalledCandidate {
        executable: "/pfx/drive_c/Games/Skyrim/SkyrimSELauncher.exe".into(),
        args: String::new(),
        install_folder: Some("/pfx/drive_c/Games/Skyrim".into()),
        label: None,
        from_shortcut: false,
    };
    cx.update_window(window, |_, window, cx| {
        dialog.update(cx, |d, cx| {
            d.apply_detection(
                run.clone(),
                DetectionOutcome::Ambiguous(vec![single.clone(), launcher.clone()]),
                window,
                cx,
            );
            d.choose_installer_candidate(1, window, cx);
        });
    })
    .unwrap();
    let chosen = cx.read(|cx| dialog.read(cx).collect(cx));
    assert_eq!(
        chosen.executable.as_deref(),
        Some(Path::new("/pfx/drive_c/Games/Skyrim/SkyrimSELauncher.exe"))
    );
}

#[gpui_kit::test]
fn installer_failure_without_detected_exe_surfaces_error_and_open_log(cx: &mut TestAppContext) {
    use crate::dialogs::sideload::InstallerRun;
    use gpui_kit::VisualTestContext;
    use irori_ui::store_ports::sideload::{
        DetectionOutcome, InstalledCandidate, PrefixSnapshot, SideloadApp, SideloadPlatform,
    };

    crate::i18n::register();
    let _backend = start(cx);
    let prefill = SideloadApp {
        title: "WebPosto".into(),
        platform: SideloadPlatform::Windows,
        ..Default::default()
    };
    let (window, dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| SideloadDialog::with_app(None, Some(prefill), window, cx))
            })
        })
        .expect("window opens");
    cx.run_until_parked();

    let run = InstallerRun {
        prefix: "/pfx".into(),
        snapshot: Arc::new(PrefixSnapshot::default()),
        installer: "/Users/test/Downloads/WebPostoSetup.exe".into(),
        extra_dir: None,
        log_file: Some("/tmp/webposto-op.log".into()),
    };

    // 1. Non-zero exit + nothing installed replaces the info banner with an inline
    //    error alert right above Open log and does not duplicate the error in the footer.
    let failure = irori_services::InstallerFailure {
        code: Some(41),
        detail: Some(
            "0148:err:seh:NtRaiseException Exception frame is not in stack limits => unable to dispatch exception."
                .into(),
        ),
        macos_tcc_hint: false,
    };
    cx.update_window(window, |_, window, cx| {
        dialog.update(cx, |d, cx| {
            d.apply_detection_with_exit(
                run.clone(),
                DetectionOutcome::None,
                Some(failure),
                window,
                cx,
            );
        });
    })
    .unwrap();
    let mut vcx = VisualTestContext::from_window(window, cx);
    vcx.run_until_parked();
    assert_eq!(
        cx.read(|cx| dialog.read(cx).error_for_test().map(str::to_string)),
        None,
        "installer exit errors should render inline instead of duplicating in the dialog footer"
    );
    let inline_err = cx.read(|cx| dialog.read(cx).installer_error_for_test());
    assert!(
        inline_err.as_deref().is_some_and(|m| {
            m.contains("41")
                && m.contains("NtRaiseException")
                && !m.contains("Privacy & Security")
                && !m.contains(".).")
        }),
        "expected structured failure body without false macOS TCC hint, got {inline_err:?}"
    );
    assert!(
        vcx.debug_bounds("sideload-installer-failed-exit").is_some(),
        "inline error alert should be visible when installer exits non-zero"
    );
    assert!(
        vcx.debug_bounds("sideload-installer-started").is_none(),
        "Installer started info banner must not appear alongside a failure alert"
    );
    assert!(
        vcx.debug_bounds("sideload-installer-open-log").is_some(),
        "Open log button should be visible when an operation log file exists"
    );

    // 2. Clean exit (or stopped waiting) + nothing installed shows the manual guidance banner.
    cx.update_window(window, |_, window, cx| {
        dialog.update(cx, |d, cx| {
            d.apply_detection_with_exit(run.clone(), DetectionOutcome::None, None, window, cx);
        });
    })
    .unwrap();
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("sideload-installer-started").is_some(),
        "manual guidance banner should be visible when there is no exit error"
    );
    assert!(
        vcx.debug_bounds("sideload-installer-failed-exit").is_none(),
        "error alert should clear when returning to manual guidance"
    );

    // 3. A benign non-zero exit (e.g. 3010 reboot-required) with a detected exe still succeeds.
    let single = InstalledCandidate {
        executable: "/pfx/drive_c/WebPosto/WebPosto.exe".into(),
        args: String::new(),
        install_folder: Some("/pfx/drive_c/WebPosto".into()),
        label: None,
        from_shortcut: false,
    };
    cx.update_window(window, |_, window, cx| {
        dialog.update(cx, |d, cx| {
            d.apply_detection_with_exit(
                run.clone(),
                DetectionOutcome::Picked(single),
                Some(irori_services::InstallerFailure {
                    code: Some(3010),
                    detail: None,
                    macos_tcc_hint: false,
                }),
                window,
                cx,
            );
        });
    })
    .unwrap();
    let err_after = cx.read(|cx| dialog.read(cx).error_for_test().map(str::to_string));
    assert_eq!(err_after, None);
    assert_eq!(
        cx.read(|cx| dialog.read(cx).installer_error_for_test()),
        None
    );
    let app = cx.read(|cx| dialog.read(cx).collect(cx));
    assert_eq!(
        app.executable.as_deref(),
        Some(Path::new("/pfx/drive_c/WebPosto/WebPosto.exe"))
    );
}

#[gpui_kit::test]
fn the_art_picker_offers_igdb_only_while_it_is_on(cx: &mut TestAppContext) {
    use crate::dialogs::steamgrid::{ArtKind, ArtPicker, ArtSource};

    let _backend = start(cx);
    let open = |igdb_on: bool, cx: &mut TestAppContext| {
        cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| ArtPicker::with_sources(ArtKind::Cover, "", None, igdb_on, window, cx))
            })
        })
        .expect("window opens")
        .1
    };
    let source = |picker: &Entity<ArtPicker>, cx: &mut TestAppContext| {
        cx.read(|cx| picker.read(cx).source())
    };

    // Off: covers default to keyless Steam (no key needed), while switching to
    // SteamGridDB (or "All" with only one keyless source) still asks for its key.
    let picker = open(false, cx);
    cx.run_until_parked();
    assert_eq!(source(&picker, cx), (ArtSource::Steam, false));
    cx.update(|cx| picker.update(cx, |p, cx| p.set_source(ArtSource::SteamGridDb, cx)));
    assert_eq!(source(&picker, cx), (ArtSource::SteamGridDb, true));
    cx.update(|cx| picker.update(cx, |p, cx| p.set_source(ArtSource::All, cx)));
    assert_eq!(source(&picker, cx), (ArtSource::All, true));

    // Logos are not provided by Steam, so without a key they still open on SteamGridDB.
    let logo_picker = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| ArtPicker::with_sources(ArtKind::Logo, "", None, false, window, cx))
            })
        })
        .expect("window opens")
        .1;
    cx.run_until_parked();
    assert_eq!(source(&logo_picker, cx), (ArtSource::SteamGridDb, true));

    // On without a SteamGridDB key: keyless Steam + IGDB search together via All;
    // picking IGDB alone works without a key and SteamGridDB still asks.
    let picker = open(true, cx);
    cx.run_until_parked();
    assert_eq!(source(&picker, cx), (ArtSource::All, false));
    cx.update(|cx| picker.update(cx, |p, cx| p.set_source(ArtSource::Igdb, cx)));
    assert_eq!(source(&picker, cx), (ArtSource::Igdb, false));
    cx.update(|cx| picker.update(cx, |p, cx| p.set_source(ArtSource::SteamGridDb, cx)));
    assert_eq!(source(&picker, cx), (ArtSource::SteamGridDb, true));

    // On with a key: all ready sources together from the start.
    let both = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                let key = irori_extras::steamgrid::ApiKey::new("key");
                cx.new(|cx| ArtPicker::with_sources(ArtKind::Cover, "", key, true, window, cx))
            })
        })
        .expect("window opens")
        .1;
    cx.run_until_parked();
    assert_eq!(source(&both, cx), (ArtSource::All, false));
}

#[gpui_kit::test]
fn the_art_picker_moves_through_pictures_with_the_arrows(cx: &mut TestAppContext) {
    use crate::dialogs::steamgrid::{ArtKind, ArtPicker, ArtPickerEvent, ArtSource, Found};
    use irori_extras::steamgrid::SgdbImage;

    let _backend = start(cx);
    // The shell binds the library's keys at start.
    cx.update(crate::init);
    let (window, picker) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| ArtPicker::with_sources(ArtKind::Cover, "", None, true, window, cx))
            })
        })
        .expect("window opens");
    let picked = Arc::new(parking_lot::Mutex::new(None::<String>));
    let sink = picked.clone();
    cx.update(|cx| {
        cx.subscribe(&picker, move |_, event: &ArtPickerEvent, _| {
            if let ArtPickerEvent::Picked(url) = event {
                *sink.lock() = Some(url.clone());
            }
        })
        .detach()
    });
    let found = (0..5)
        .map(|id| Found {
            source: ArtSource::Igdb,
            image: SgdbImage {
                id,
                url: format!("https://example.invalid/{id}.png"),
                thumb: String::new(),
                width: Some(600),
                height: Some(900),
                mime: None,
            },
        })
        .collect();
    cx.update(|cx| picker.update(cx, |p, cx| p.show_for_test(found, cx)));
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    draw(cx);
    let cursor = |cx: &mut TestAppContext| cx.read(|cx| picker.read(cx).cursor());

    // From the search field, Down reaches the first picture; Right moves on.
    cx.update_window(window, |_, window, cx| {
        picker.read(cx).query_focus(cx).focus(window, cx)
    })
    .unwrap();
    cx.simulate_keystrokes(window, "down");
    draw(cx);
    assert_eq!(cursor(cx), Some(0));
    let holds = cx
        .update_window(window, |_, window, cx| {
            picker.read(cx).holds_keyboard(window)
        })
        .unwrap();
    assert!(holds, "the pictures hold the keyboard");
    cx.simulate_keystrokes(window, "right");
    draw(cx);
    assert_eq!(cursor(cx), Some(1));

    // Enter uses the picture the cursor is on.
    cx.simulate_keystrokes(window, "enter");
    assert_eq!(
        picked.lock().as_deref(),
        Some("https://example.invalid/1.png")
    );

    // Up from the first row goes back to the search field.
    cx.simulate_keystrokes(window, "up");
    assert_eq!(cursor(cx), None);
    let in_search = cx
        .update_window(window, |_, window, cx| {
            picker.read(cx).query_focus(cx).is_focused(window)
        })
        .unwrap();
    assert!(in_search);
}

#[gpui_kit::test]
fn a_roms_cover_picker_opens_on_its_launchbox_boxes(cx: &mut TestAppContext) {
    use irori_extras::launchbox::{BoxArt, IndexState, LaunchBoxGame, SystemIndex, table_key};

    use crate::dialogs::steamgrid::{ArtKind, ArtPicker, ArtSource};

    let backend = start(cx);
    let dir = Paths::get().cache.join("ui-launchbox");
    let rom = dir.join("roms/Super Mario Bros. 3 (Europe).nes");
    std::fs::create_dir_all(rom.parent().unwrap()).unwrap();
    std::fs::write(&rom, b"NES\x1a").unwrap();
    let settings = backend.settings.clone();
    let make = |cache: &str| {
        let settings = settings.clone();
        irori_emulation::EmulationStore::with_dirs(
            backend.bus.clone(),
            Arc::new(move || settings.app()),
            dir.join("config"),
            dir.join(cache),
        )
    };

    // LaunchBox's index as a download leaves it.
    let index = dir.join("cache/launchbox");
    let art = |file: &str, region: &str| BoxArt {
        file: file.into(),
        region: Some(region.into()),
        reconstructed: false,
    };
    irori_core_io::json_store::write(
        &index.join("systems/nes.json"),
        &SystemIndex {
            games: vec![LaunchBoxGame {
                id: 10,
                name: "Super Mario Bros. 3".into(),
                alternate: Vec::new(),
                boxes: vec![art("us.jpg", "North America"), art("eu.jpg", "Europe")],
                logo: None,
                logos: Vec::new(),
                fanart: None,
                media: Vec::new(),
            }],
        },
    )
    .unwrap();
    irori_core_io::json_store::write(
        &index.join("state.json"),
        &IndexState {
            updated_at: irori_extras::launchbox::now(),
            systems: vec!["nes".into()],
            table: table_key(&irori_emulation::launchbox::platforms()),
            ..Default::default()
        },
    )
    .unwrap();

    let open = |store: Arc<irori_emulation::EmulationStore>, cx: &mut TestAppContext| {
        let rt = backend.runtime();
        rt.block_on(store.init()).unwrap();
        let id = rt.block_on(store.add_game(&rom, None, None)).unwrap();
        cx.update(|cx| {
            crate::install_emulation_store(crate::test_ports::emulation_port(store), cx)
        });
        cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| {
                    ArtPicker::for_game(
                        ArtKind::Cover,
                        Some(&id),
                        "Super Mario Bros. 3",
                        window,
                        cx,
                    )
                })
            })
        })
        .expect("window opens")
        .1
    };
    let wait = |picker: &Entity<ArtPicker>, cx: &mut TestAppContext| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            let (captions, offers) = cx.read(|cx| picker.read(cx).launchbox_view());
            if !captions.is_empty() || offers || Instant::now() > deadline {
                return (captions, offers);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    };

    // The ROM's own region comes first, each box labelled with its region.
    let picker = open(make("cache"), cx);
    let (captions, offers) = wait(&picker, cx);
    assert_eq!(
        cx.read(|cx| picker.read(cx).source().0),
        ArtSource::LaunchBox
    );
    assert!(!offers);
    let captions: Vec<String> = captions.iter().map(|c| c.to_string()).collect();
    assert_eq!(captions, ["Europe", "North America"]);

    // Without the game list yet, it offers to download it, and its button
    // turns LaunchBox box art on (this store has nowhere to download from).
    let picker = open(make("cache-empty"), cx);
    let (captions, offers) = wait(&picker, cx);
    assert!(captions.is_empty());
    assert!(offers);
    assert!(!backend.settings.app().launchbox);
    cx.update(|cx| picker.update(cx, |p, cx| p.download_launchbox(cx)));
    let deadline = Instant::now() + Duration::from_secs(10);
    while !backend.settings.app().launchbox {
        assert!(Instant::now() < deadline, "the setting never turned on");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[gpui_kit::test]
fn the_art_picker_offers_vndb_while_it_is_on(cx: &mut TestAppContext) {
    use crate::dialogs::steamgrid::{ArtKind, ArtPicker, ArtSource};

    let _backend = start(cx);
    let open = |igdb_on: bool, vndb_on: bool, cx: &mut TestAppContext| {
        cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| {
                    ArtPicker::with_vndb(ArtKind::Cover, "", None, igdb_on, vndb_on, window, cx)
                })
            })
        })
        .expect("window opens")
        .1
    };
    let source = |picker: &Entity<ArtPicker>, cx: &mut TestAppContext| {
        cx.read(|cx| picker.read(cx).source())
    };

    // VNDB alone, without a SteamGridDB key: VNDB first.
    let picker = open(false, true, cx);
    cx.run_until_parked();
    assert_eq!(source(&picker, cx), (ArtSource::Vndb, false));
    // With IGDB on too: Steam + IGDB search together via All, and both IGDB
    // and VNDB remain selectable as sources of their own without a key.
    let picker = open(true, true, cx);
    cx.run_until_parked();
    assert_eq!(source(&picker, cx), (ArtSource::All, false));
    cx.update(|cx| picker.update(cx, |p, cx| p.set_source(ArtSource::Igdb, cx)));
    assert_eq!(source(&picker, cx), (ArtSource::Igdb, false));
    cx.update(|cx| picker.update(cx, |p, cx| p.set_source(ArtSource::Vndb, cx)));
    assert_eq!(source(&picker, cx), (ArtSource::Vndb, false));
}

#[gpui_kit::test]
fn sideload_dialog_renders_split_preview_and_collapsible_sections(cx: &mut TestAppContext) {
    let _backend = start(cx);
    let (window, dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(960.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| SideloadDialog::with_app(None, None, window, cx)),
            )
        })
        .expect("window opens");
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    draw(cx);

    // Quick import bar, live Library preview panel, and Fetch art button are
    // visible immediately; Compatibility and Launch & details stay collapsed.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("sideload-quick-bar").is_some());
        assert!(vcx.debug_bounds("sideload-panel-artwork").is_some());
        assert!(
            vcx.debug_bounds("sideload-fetch-art").is_some(),
            "Add game dialog must expose the explicit Fetch art button"
        );
        assert!(vcx.debug_bounds("sideload-panel-details").is_none());
        if irori_core::HostPlatform::current() != irori_core::HostPlatform::Windows {
            assert!(vcx.debug_bounds("sideload-compatibility-card").is_some());
        }
    }

    // Expanding Compatibility reveals the Wine/Proton & Prefix controls on non-Windows hosts.
    if irori_core::HostPlatform::current() != irori_core::HostPlatform::Windows {
        cx.update(|cx| dialog.update(cx, |d, cx| d.toggle_compat_for_test(true, cx)));
        draw(cx);
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("sideload-compatibility-body").is_some());
    }

    // Expanding Launch & details reveals the full-width environment variables input
    // alongside launch arguments and metadata while keeping the live preview visible.
    cx.update(|cx| dialog.update(cx, |d, cx| d.toggle_more_for_test(true, cx)));
    draw(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("sideload-panel-artwork").is_some());
        assert!(vcx.debug_bounds("sideload-panel-details").is_some());
        let env_bounds = vcx
            .debug_bounds("sideload-env-vars")
            .expect("Environment variables field must render in Launch & details");
        let details_bounds = vcx
            .debug_bounds("sideload-panel-details")
            .expect("Details panel bounds");
        assert!(
            env_bounds.size.width > details_bounds.size.width * 0.75,
            "Environment variables input should span full form width without a Category column"
        );
    }

    // Setting environment variables updates cleanly without panic.
    cx.update_window(window, |_, window, cx| {
        dialog.update(cx, |d, cx| {
            d.set_env_vars_for_test("PROTON_ENABLE_NVAPI=1 MANGOHUD=1", window, cx);
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn sideload_dialog_create_prefix_renders_followup_actions_and_freezes_prefix_on_rename(
    cx: &mut TestAppContext,
) {
    if irori_core::HostPlatform::current() == irori_core::HostPlatform::Windows {
        return;
    }
    let _backend = start(cx);
    let (window, dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(960.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| SideloadDialog::with_app(None, None, window, cx)),
            )
        })
        .expect("window opens");
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };

    cx.update_window(window, |_, window, cx| {
        dialog.update(cx, |d, cx| {
            d.set_title_for_test("Portable Quest", window, cx);
            d.toggle_compat_for_test(true, cx);
        });
    })
    .unwrap();
    draw(cx);

    // Before creation, Compatibility -> Prefix exposes the Create prefix button.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("sideload-create-prefix").is_some(),
            "Compatibility -> Prefix section must render the Create prefix button"
        );
        assert!(vcx.debug_bounds("sideload-prefix-ready").is_none());
    }

    // Applying a created prefix switches to the 1-click Open folder and Find executable actions.
    let root = std::env::temp_dir().join(format!("irori-prefix-ui-{}", std::process::id()));
    let _ = irori_core_io::fs_guard::remove_dir_all(&root);
    let prefix = root.join("Prefixes/Portable Quest");
    let drive_c = prefix.join("drive_c");
    let games_dir = drive_c.join("Games/Portable Quest");
    std::fs::create_dir_all(&games_dir).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = irori_core_io::fs_guard::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(root);
    let created = irori_runtime::CreatedPrefix {
        prefix: prefix.clone(),
        drive_c,
        games_dir,
        newly_initialized: true,
    };
    cx.update_window(window, |_, window, cx| {
        dialog.update(cx, |d, cx| d.apply_created_prefix(created, window, cx));
    })
    .unwrap();
    draw(cx);

    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("sideload-prefix-ready").is_some());
        assert!(vcx.debug_bounds("sideload-prefix-open-folder").is_some());
        assert!(vcx.debug_bounds("sideload-prefix-find-exe").is_some());
    }

    // Renaming the title before saving must keep the frozen created prefix unchanged.
    cx.update_window(window, |_, window, cx| {
        dialog.update(cx, |d, cx| {
            d.set_title_for_test("Portable Quest Remastered", window, cx);
        });
    })
    .unwrap();
    draw(cx);

    cx.update(|cx| {
        let d = dialog.read(cx);
        let setup = d
            .wine_setup_for_test(cx)
            .expect("Windows sideload app should have wine setup");
        assert_eq!(setup.prefix, prefix.to_string_lossy());
        assert_eq!(
            d.created_prefix_for_test().map(|c| c.prefix.as_path()),
            Some(prefix.as_path())
        );
    });
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn sideload_dialog_uses_shared_default_prefix_without_pinning_override(cx: &mut TestAppContext) {
    let _backend = start(cx);
    let root = std::env::temp_dir().join(format!("irori-shared-pfx-ui-{}", std::process::id()));
    let _ = irori_core_io::fs_guard::remove_dir_all(&root);
    let shared_prefix = root.join("Default");
    let exe_dir = shared_prefix.join("drive_c/Games/Hollow Knight");
    std::fs::create_dir_all(&exe_dir).expect("drive_c dir");
    std::fs::write(shared_prefix.join("system.reg"), "").expect("system.reg");
    let exe_path = exe_dir.join("hollow_knight.exe");
    std::fs::write(&exe_path, b"MZ").expect("fake exe");

    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|a| {
            a.default_wine_prefix_dir = root.display().to_string();
            a.game.wine_prefix = shared_prefix.display().to_string();
        });
    });

    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(900.), px(900.)),
        ))),
        ..Default::default()
    };
    let prefill = irori_ui::store_ports::sideload::SideloadApp {
        title: "Hollow Knight".into(),
        platform: irori_ui::store_ports::sideload::SideloadPlatform::Windows,
        executable: Some(exe_path),
        ..Default::default()
    };
    let (window, dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(opts, cx, |w, cx| {
                cx.new(|cx| SideloadDialog::with_app(None, Some(prefill), w, cx))
            })
        })
        .expect("window opens");

    cx.update_window(window, |_, w, cx| {
        dialog.update(cx, |d, cx| {
            d.set_title_for_test("Hollow Knight: Silksong", w, cx);
            d.toggle_compat_for_test(true, cx);
        });
        w.refresh();
        let _ = w.draw(cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.update(|cx| {
        let setup = dialog
            .read(cx)
            .wine_setup_for_test(cx)
            .expect("Windows sideload app should have wine setup");
        assert!(
            setup.prefix.is_empty(),
            "exe inside active shared prefix must stay unpinned so it inherits Game defaults, got: {:?}",
            setup.prefix
        );
        irori_ui::backend(cx)
            .settings
            .replace_app(irori_settings_schema::AppSettings::default());
    });
    let _ = irori_core_io::fs_guard::remove_dir_all(&root);
}

#[gpui_kit::test]
fn sideload_dialog_steam_art_miss_flashes_find_online_and_opens_web_first(cx: &mut TestAppContext) {
    use crate::dialogs::steamgrid::{ArtKind, ArtPicker, ArtSource};
    use gpui_kit::component::WindowExt as _;

    let _backend = start(cx);
    let opts = || WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(900.), px(900.)),
        ))),
        ..Default::default()
    };
    let (window, dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(opts(), cx, |w, cx| {
                cx.new(|cx| SideloadDialog::with_app(None, None, w, cx))
            })
        })
        .expect("window opens");
    let draw = |w, cx: &mut TestAppContext| {
        cx.update_window(w, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    let flash =
        |cx: &mut TestAppContext| cx.read(|cx| dialog.read(cx).find_online_flash_for_test());
    draw(window, cx);
    assert_eq!(flash(cx), None);
    assert!(
        gpui_kit::VisualTestContext::from_window(window, cx)
            .debug_bounds("sideload-panel-artwork")
            .is_some()
    );

    // Steam miss flashes Find online buttons in the Artwork panel and notifies.
    cx.update_window(window, |_, w, cx| {
        dialog.update(cx, |d, cx| {
            d.apply_fetch_art_result("Obscure Fan Game", Ok(None), w, cx);
        });
        assert_eq!(w.notifications(cx).len(), 1);
    })
    .unwrap();
    draw(window, cx);
    assert_eq!(flash(cx), Some(1));
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("sideload-panel-artwork").is_some());
        assert!(vcx.debug_bounds("preview-find-cover").is_some());
        assert!(vcx.debug_bounds("preview-find-background").is_some());
    }

    // Missing again replays the flash with a new sequence number.
    cx.update_window(window, |_, w, cx| {
        dialog.update(cx, |d, cx| {
            d.apply_fetch_art_result("Unlisted", Ok(None), w, cx);
        });
        // Dismiss stacked top-right toasts so they do not occlude cover art actions.
        w.clear_notifications(cx);
    })
    .unwrap();
    cx.background_executor.advance_clock(Duration::from_secs(1));
    draw(window, cx);
    assert_eq!(flash(cx), Some(2));
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("sideload-panel-artwork").is_some());
        let btn = vcx
            .debug_bounds("preview-find-cover")
            .expect("Find online button");
        vcx.simulate_click(btn.center(), Default::default());
    }
    draw(window, cx);

    // Clicking Find online clears the flash and opens Web-first with only Web + SteamGridDB.
    assert_eq!(flash(cx), None);
    let picker = cx
        .read(|cx| dialog.read(cx).picker_for_test())
        .expect("ArtPicker opened");
    assert_eq!(
        cx.read(|cx| picker.read(cx).source()),
        (ArtSource::Web, false)
    );
    assert_eq!(
        cx.read(|cx| picker.read(cx).offered_sources()),
        vec![ArtSource::Web, ArtSource::SteamGridDb]
    );
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let web = vcx.debug_bounds("art-source-web").expect("Web tab");
        let sgdb = vcx
            .debug_bounds("art-source-sgdb")
            .expect("SteamGridDB tab");
        assert!(vcx.debug_bounds("art-source-steam").is_none());
        assert!(vcx.debug_bounds("art-source-all").is_none());
        assert!(web.left() < sgdb.left());
    }

    // Manage -> Edit details opens on All (Steam + GameDB + Lutris) with the
    // compact All + Source dropdown + Web bar (Web last).
    let (edit_w, edit_picker) = cx
        .update(|cx| {
            let id = GameId::new(Runner::Gog, "3");
            gpui_kit::open_window(opts(), cx, |w, cx| {
                cx.new(|cx| ArtPicker::for_game(ArtKind::Cover, Some(&id), "", w, cx))
            })
        })
        .expect("edit picker opens");
    draw(edit_w, cx);
    assert_eq!(
        cx.read(|cx| edit_picker.read(cx).source()),
        (ArtSource::All, false)
    );
    let mut vcx = gpui_kit::VisualTestContext::from_window(edit_w, cx);
    let all = vcx.debug_bounds("art-source-all").expect("All tab");
    let menu = vcx
        .debug_bounds("art-source-menu")
        .expect("Source dropdown");
    let web = vcx.debug_bounds("art-source-web").expect("Web tab");
    assert!(all.left() < menu.left() && menu.left() < web.left());
}

#[gpui_kit::test]
fn art_picker_enter_in_search_keeps_dialog_open_and_searches(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::{Context, IntoElement, ParentElement as _, Render, Window, div};
    use irori_extras::launchbox::{BoxArt, IndexState, LaunchBoxGame, SystemIndex, table_key};
    use irori_ui::art_picker::ArtSlot;

    use crate::dialogs::steamgrid::{ArtKind, ArtPicker, open_art_picker_dialog};

    struct EmptyHost;
    impl Render for EmptyHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    let backend = start(cx);
    cx.update(crate::init);

    // Offline LaunchBox index so Enter in the search box executes a real
    // search without touching the network.
    let dir = Paths::get().cache.join("ui-art-picker-enter");
    let rom = dir.join("roms/Super Mario Bros. 3 (USA).nes");
    std::fs::create_dir_all(rom.parent().unwrap()).unwrap();
    std::fs::write(&rom, b"NES\x1a").unwrap();
    let settings = backend.settings.clone();
    let emu_store = irori_emulation::EmulationStore::with_dirs(
        backend.bus.clone(),
        Arc::new(move || settings.app()),
        dir.join("config"),
        dir.join("cache"),
    );
    let index = dir.join("cache/launchbox");
    irori_core_io::json_store::write(
        &index.join("systems/nes.json"),
        &SystemIndex {
            games: vec![
                LaunchBoxGame {
                    id: 10,
                    name: "Super Mario Bros. 3".into(),
                    alternate: Vec::new(),
                    boxes: vec![BoxArt {
                        file: "smb3.jpg".into(),
                        region: Some("North America".into()),
                        reconstructed: false,
                    }],
                    logo: None,
                    logos: Vec::new(),
                    fanart: None,
                    media: Vec::new(),
                },
                LaunchBoxGame {
                    id: 11,
                    name: "Metroid".into(),
                    alternate: Vec::new(),
                    boxes: vec![BoxArt {
                        file: "metroid.jpg".into(),
                        region: Some("North America".into()),
                        reconstructed: false,
                    }],
                    logo: None,
                    logos: Vec::new(),
                    fanart: None,
                    media: Vec::new(),
                },
            ],
        },
    )
    .unwrap();
    irori_core_io::json_store::write(
        &index.join("state.json"),
        &IndexState {
            updated_at: irori_extras::launchbox::now(),
            systems: vec!["nes".into()],
            table: table_key(&irori_emulation::launchbox::platforms()),
            ..Default::default()
        },
    )
    .unwrap();
    let rt = backend.runtime();
    rt.block_on(emu_store.init()).unwrap();
    let rom_id = rt.block_on(emu_store.add_game(&rom, None, None)).unwrap();
    cx.update(|cx| {
        crate::install_emulation_store(crate::test_ports::emulation_port(emu_store), cx)
    });

    let (window, _) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |_, cx| cx.new(|_| EmptyHost),
            )
        })
        .expect("window opens");

    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    let has_dialog = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.has_active_dialog(cx))
            .unwrap()
    };

    // Part 1: standalone `open_art_picker_dialog`.
    let picked = Arc::new(parking_lot::Mutex::new(None::<String>));
    let sink = picked.clone();
    cx.update_window(window, |_, window, cx| {
        open_art_picker_dialog(
            ArtSlot::Cover,
            "Super Mario Bros. 3",
            Some(&rom_id),
            std::rc::Rc::new(move |url, _, _| {
                *sink.lock() = Some(url);
            }),
            window,
            cx,
        );
    })
    .unwrap();
    draw(cx);
    assert!(has_dialog(cx), "art picker dialog should open");

    // Type a new query in the focused search input and press Enter.
    let select_all = if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    };
    cx.simulate_keystrokes(window, select_all);
    cx.simulate_input(window, "Metroid");
    draw(cx);
    cx.simulate_keystrokes(window, "enter");
    draw(cx);
    assert!(
        has_dialog(cx),
        "pressing Enter in the search box must not close the artwork dialog"
    );

    // Wait for the offline LaunchBox search to load Metroid's box art, then
    // pick it via Down + Enter and confirm picking DOES close the dialog.
    let deadline = Instant::now() + Duration::from_secs(5);
    while picked.lock().is_none() && Instant::now() < deadline {
        cx.simulate_keystrokes(window, "down");
        draw(cx);
        cx.simulate_keystrokes(window, "enter");
        draw(cx);
        if picked.lock().is_none() {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    let chosen = picked.lock().clone();
    assert!(
        chosen
            .as_deref()
            .is_some_and(|u| u.ends_with("metroid.jpg")),
        "expected Enter in search box to search for Metroid, picked={chosen:?}"
    );
    assert!(
        !has_dialog(cx),
        "picking an artwork image should close the dialog"
    );

    // Part 2: embedded `ArtPicker` in a plain host dialog (without `.on_ok(|_, _, _| false)`,
    // matching EditGameDialog / SideloadDialog / AddFolderDialog).
    let embedded = cx
        .update_window(window, |_, window, cx| {
            let picker = cx.new(|cx| {
                ArtPicker::for_game(
                    ArtKind::Cover,
                    Some(&rom_id),
                    "Super Mario Bros. 3",
                    window,
                    cx,
                )
            });
            let p = picker.clone();
            window.open_dialog(cx, move |dialog, _, _| dialog.child(p.clone()));
            picker
        })
        .unwrap();
    draw(cx);
    assert!(has_dialog(cx));

    // Enter while focused in the search input must keep the host dialog open.
    cx.update_window(window, |_, window, cx| {
        embedded.read(cx).query_focus(cx).focus(window, cx);
    })
    .unwrap();
    draw(cx);
    cx.simulate_keystrokes(window, "enter");
    draw(cx);
    assert!(
        has_dialog(cx),
        "pressing Enter in embedded ArtPicker search box must not close host dialog"
    );

    // Enter while the picker grid is focused with no cursor selected must also
    // keep the host dialog open.
    cx.update_window(window, |_, window, cx| {
        embedded.read(cx).grid_focus().focus(window, cx);
    })
    .unwrap();
    draw(cx);
    assert_eq!(cx.read(|cx| embedded.read(cx).cursor()), None);
    cx.simulate_keystrokes(window, "enter");
    draw(cx);
    assert!(
        has_dialog(cx),
        "pressing Enter on ArtPicker grid without a cursor must not close host dialog"
    );

    // Escape still closes the dialog cleanly.
    cx.simulate_keystrokes(window, "escape");
    draw(cx);
    assert!(!has_dialog(cx), "Escape should still close the dialog");
}

#[gpui_kit::test]
fn sideload_dialog_syncs_artwork_bidirectionally_with_userdata_overrides(cx: &mut TestAppContext) {
    use irori_core::GameOverrides;

    let backend = start(cx);
    let settings = backend.settings.clone();
    let store = SideloadStore::new(backend.bus.clone(), Arc::new(move || settings.app()));
    cx.update(|cx| {
        crate::install_sideload_store(crate::test_ports::sideload_port(store.clone()), cx)
    });
    let id = backend
        .runtime()
        .block_on(store.add_app(SideloadApp {
            title: "Sync Art App".into(),
            platform: SideloadPlatform::Browser,
            browser_url: Some("https://example.com/game".into()),
            cover_art: Some("https://example.invalid/store-cover.png".into()),
            background_art: Some("https://example.invalid/store-bg.png".into()),
            ..Default::default()
        }))
        .expect("app added");

    // Simulate Game Settings (ArtworkPanel) overriding cover, wide, and logo.
    backend.userdata.set_overrides(
        &id,
        GameOverrides {
            art_cover: Some("/local/override-cover.png".into()),
            art_wide: Some("/local/override-wide.png".into()),
            art_logo: Some("/local/override-logo.png".into()),
            ..Default::default()
        },
    );

    // Opening "Edit app" must show the effective cover override from UserData,
    // while falling back to SideloadStore for background.
    let app_name = id.app_name.to_string();
    let (window, dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| SideloadDialog::with_app(Some(app_name.clone()), None, window, cx))
            })
        })
        .expect("window opens");
    cx.run_until_parked();

    let loaded = cx.read(|cx| dialog.read(cx).collect(cx));
    assert_eq!(
        loaded.cover_art.as_deref(),
        Some("/local/override-cover.png")
    );
    assert_eq!(
        loaded.background_art.as_deref(),
        Some("https://example.invalid/store-bg.png")
    );

    // Updating Cover and clearing Background in "Edit app" must persist to
    // SideloadStore AND clear stale art_cover/art_background overrides while
    // keeping unrelated overrides (art_wide, art_logo) intact.
    cx.update_window(window, |_, window, cx| {
        dialog.update(cx, |d, cx| {
            d.set_art_for_test(
                Some("https://example.invalid/edited-cover.png"),
                Some(""),
                window,
                cx,
            );
            d.save_for_test(window, cx);
        });
    })
    .unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        let saved = store.app(&app_name);
        if saved.as_ref().and_then(|a| a.cover_art.as_deref())
            == Some("https://example.invalid/edited-cover.png")
            && backend
                .userdata
                .snapshot()
                .overrides
                .get(&id.key())
                .is_none_or(|o| o.art_cover.is_none() && o.art_background.is_none())
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "sideload save did not sync store and overrides"
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    let stored = store.app(&app_name).expect("stored app");
    assert_eq!(
        stored.cover_art.as_deref(),
        Some("https://example.invalid/edited-cover.png")
    );
    assert_eq!(stored.background_art, None);

    let remaining = backend
        .userdata
        .snapshot()
        .overrides
        .get(&id.key())
        .cloned()
        .expect("unrelated overrides stay");
    assert_eq!(remaining.art_cover, None);
    assert_eq!(remaining.art_background, None);
    assert_eq!(
        remaining.art_wide.as_deref(),
        Some("/local/override-wide.png")
    );
    assert_eq!(
        remaining.art_logo.as_deref(),
        Some("/local/override-logo.png")
    );
}

#[gpui_kit::test]
fn editing_sideload_title_and_local_jpg_clears_stale_title_override_and_resolves_cover(
    cx: &mut TestAppContext,
) {
    use irori_core::GameOverrides;

    let _guard = UI_TEST_LOCK.lock();
    let root = isolate_paths();
    reset_isolated_root(&root);
    cx.executor().allow_parking();

    let cover_dir = root.join("data").join("My Covers #1");
    std::fs::create_dir_all(&cover_dir).expect("mkdir cover dir");
    let cover_jpg = cover_dir.join("custom box art.jpg");
    std::fs::write(&cover_jpg, b"placeholder-jpg-bytes").expect("write cover file");

    let slot: Arc<parking_lot::Mutex<Option<Arc<SideloadStore>>>> =
        Arc::new(parking_lot::Mutex::new(None));
    let slot_init = Arc::clone(&slot);
    let backend = Backend::start_for_tests(move |bus, settings| {
        let store = SideloadStore::new(bus, settings);
        *slot_init.lock() = Some(Arc::clone(&store));
        vec![store as DynStore]
    })
    .expect("backend starts");
    let store = slot.lock().clone().expect("sideload store registered");
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
        crate::install_sideload_store(crate::test_ports::sideload_port(store.clone()), cx);
    });
    let rt = backend.runtime();
    let id = rt
        .block_on(store.add_app(SideloadApp {
            title: "Original Exe Name".into(),
            platform: SideloadPlatform::Browser,
            browser_url: Some("https://example.com/local-game".into()),
            ..Default::default()
        }))
        .expect("app added");
    backend.rebuild_library();

    // Simulate an earlier standalone "Download metadata" run that wrote stale
    // title/cover/developer/genres overrides into UserData.
    backend.userdata.set_overrides(
        &id,
        GameOverrides {
            title: Some("Default Fetched Title".into()),
            art_cover: Some("https://example.invalid/old-online.jpg".into()),
            cleared_art: [irori_core::ArtSlotKind::Cover].into_iter().collect(),
            ..Default::default()
        },
    );
    backend.userdata.set_metadata(
        std::slice::from_ref(&id),
        &irori_core::MetadataEdit {
            developer: Some(Some("Fetched Studio".into())),
            publisher: None,
            genres: Some(Some(vec!["Fetched Genre".into()])),
        },
    );
    backend.rebuild_library();
    assert_eq!(
        backend.game(&id).expect("game").title,
        "Default Fetched Title"
    );

    let app_name = id.app_name.to_string();
    let (window, dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| SideloadDialog::with_app(Some(app_name.clone()), None, window, cx))
            })
        })
        .expect("window opens");
    cx.run_until_parked();

    let loaded = cx.read(|cx| dialog.read(cx).collect(cx));
    assert_eq!(loaded.title, "Default Fetched Title");
    assert_eq!(loaded.developer.as_deref(), Some("Fetched Studio"));

    let cover_str = cover_jpg.to_string_lossy().into_owned();
    cx.update_window(window, |_, window, cx| {
        dialog.update(cx, |d, cx| {
            d.set_title_for_test("My Custom Title", window, cx);
            d.set_art_for_test(Some(&cover_str), None, window, cx);
            d.save_for_test(window, cx);
        });
    })
    .unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        let game = backend.game(&id);
        let ov = backend
            .userdata
            .snapshot()
            .overrides
            .get(&id.key())
            .cloned();
        if game.as_ref().is_some_and(|g| g.title == "My Custom Title")
            && ov.as_ref().is_none_or(|o| {
                o.title.is_none()
                    && o.art_cover.is_none()
                    && o.developer.is_none()
                    && o.genres.is_none()
                    && !o.is_art_cleared(irori_core::ArtSlotKind::Cover)
            })
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "sideload save did not update library title/cover and clear stale overrides"
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    let game = backend.game(&id).expect("updated library game");
    assert_eq!(game.title, "My Custom Title");
    let cover_url = game.art_cover.as_deref().expect("cover url published");
    assert!(
        cover_url.starts_with("file://"),
        "expected file:// url, got {cover_url}"
    );
    assert_eq!(
        irori_core_io::file_url::local_path(cover_url),
        Some(cover_jpg),
        "published file:// URL must resolve back to the local .jpg path"
    );
}
