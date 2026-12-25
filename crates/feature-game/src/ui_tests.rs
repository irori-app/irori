//! UI integration tests: the real game page in a headless window, backed by
//! a backend with one in-memory store whose files live in a temp directory.
//!
//! GPUI's test scheduler rejects wake-ups from other threads, and the
//! backend runs on its own Tokio runtime. The tests therefore let backend
//! work settle (real time) before running GPUI tasks, so every backend
//! result is ready when first polled, and drive only commands whose events
//! are emitted on the test thread.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Entity, Keystroke, TestAppContext, VisualTestContext,
    WindowOptions,
};
use irori_core::{
    DynStore, ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform,
    InstallRequest, LaunchPlan, LaunchRequest, LoginFlow, OpContext, Outcome, Paths, RemoveArgs,
    Runner, Store, StoreAccount, UpdateRequest, UserInfo, async_trait,
};
use irori_services::Backend;

use crate::{GamePage, PrimaryAction};

struct FakeStore {
    game: Arc<GameInfo>,
}

#[async_trait]
impl Store for FakeStore {
    fn runner(&self) -> Runner {
        self.game.runner()
    }
    async fn init(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        None
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    /// Two accounts own the game, so installing it offers a choice.
    fn accounts(&self) -> Vec<StoreAccount> {
        ["Alice", "Bob"]
            .into_iter()
            .map(|name| StoreAccount {
                slot: name.to_lowercase(),
                account_id: name.to_lowercase(),
                display_name: name.into(),
                signed_in: true,
                games: 1,
                ..Default::default()
            })
            .collect()
    }
    fn game_owners(&self) -> std::collections::HashMap<String, Vec<String>> {
        [(
            self.game.app_name.clone(),
            vec!["alice".to_string(), "bob".to_string()],
        )]
        .into()
    }
    async fn login(&self, _: &str) -> anyhow::Result<UserInfo> {
        anyhow::bail!("not supported")
    }
    async fn logout(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> anyhow::Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        vec![self.game.clone()]
    }
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        (app_name == self.game.app_name).then(|| self.game.clone())
    }
    async fn extra_info(&self, _: &str) -> anyhow::Result<ExtraInfo> {
        let is_steam = self.game.runner() == Runner::Steam;
        let videos = is_steam
            .then(|| irori_core::Video {
                name: "Launch trailer".into(),
                thumbnail: None,
                url: "https://example.invalid/trailer.mp4".into(),
            })
            .into_iter()
            .collect();
        let screenshots = if is_steam {
            vec![
                "https://example.invalid/s1.jpg".into(),
                "https://example.invalid/s2.jpg".into(),
            ]
        } else {
            Vec::new()
        };
        let requirements = if self.game.runner() == Runner::Gog {
            vec![irori_core::Requirement {
                title: "Windows".into(),
                minimum: "OS: Windows 10\nMemory: 1 GB RAM\nStorage: 2 GB".into(),
                recommended: "OS: Windows 11\nMemory: 2 GB RAM\nStorage: 4 GB".into(),
            }]
        } else {
            Vec::new()
        };
        Ok(ExtraInfo {
            description: Some("A test game.".into()),
            videos,
            screenshots,
            requirements,
            ..Default::default()
        })
    }
    async fn achievements(&self, _: &str, _: &str) -> anyhow::Result<Vec<irori_core::Achievement>> {
        if self.game.runner() != Runner::Steam {
            return Ok(Vec::new());
        }
        let mk = |id: &str, name: &str, u: Option<&str>| irori_core::Achievement {
            id: id.into(),
            key: id.into(),
            visible: true,
            name: name.into(),
            unlocked_at: u.map(String::from),
            ..Default::default()
        };
        let a = mk("a1", "First Portal", Some("2026-01-01T00:00:00Z"));
        Ok(vec![a, mk("a2", "Still Alive", None)])
    }
    async fn install_info(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        _: &InstallInfoQuery,
    ) -> anyhow::Result<InstallInfo> {
        let dlcs = if app_name == "installed-quest" {
            vec![
                irori_core::DlcInfo {
                    app_name: "dlc-alpha".into(),
                    title: "Alpha Expansion".into(),
                    is_installed: true,
                    owned: true,
                },
                irori_core::DlcInfo {
                    app_name: "dlc-beta".into(),
                    title: "Beta Pack".into(),
                    is_installed: false,
                    owned: true,
                },
            ]
        } else {
            Vec::new()
        };
        Ok(InstallInfo {
            app_name: app_name.into(),
            platform,
            download_size: 1 << 30,
            disk_size: 2 << 30,
            languages: vec!["en-US".into(), "pt-BR".into()],
            dlcs,
            ..Default::default()
        })
    }
    async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> anyhow::Result<Outcome> {
        Ok(Outcome::Done)
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> anyhow::Result<Outcome> {
        Ok(Outcome::Done)
    }
    async fn repair(&self, _: &str, _: OpContext) -> anyhow::Result<Outcome> {
        Ok(Outcome::Done)
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> anyhow::Result<()> {
        Ok(())
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> anyhow::Result<()> {
        Ok(())
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> anyhow::Result<()> {
        Ok(())
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> anyhow::Result<LaunchPlan> {
        anyhow::bail!("not supported")
    }
}

fn test_game() -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: "1207658924".into(),
            title: "Test Quest".into(),
            installable: true,
            is_linux_native: true,
            platforms: vec![InstallPlatform::Windows, InstallPlatform::Linux],
            ..Default::default()
        }
        .finalize(),
    )
}

/// An installed Steam game, as the Steam store lists one.
fn steam_game() -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            app_name: "620".into(),
            title: "Portal 2".into(),
            is_installed: true,
            is_linux_native: true,
            platforms: vec![InstallPlatform::Linux],
            ..Default::default()
        }
        .finalize(),
    )
}

/// An installed Epic game with recorded disk size and an installed DLC, for
/// Modify-mode modal tests.
fn installed_game(install_dir: &Path) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(Runner::Legendary),
            app_name: "installed-quest".into(),
            title: "Installed Quest".into(),
            is_installed: true,
            installable: true,
            platforms: vec![InstallPlatform::Windows],
            install: Some(irori_core::InstalledInfo {
                install_path: install_dir.to_string_lossy().into_owned(),
                install_size_bytes: 140 << 30,
                version: "1.4.2".into(),
                platform: InstallPlatform::Windows,
                installed_dlcs: vec!["dlc-alpha".into()],
                language: Some("en-US".into()),
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    )
}

pub(crate) fn test_root() -> &'static std::path::Path {
    static ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&root));
        // No catalogue refresh at startup: it would emit events from the
        // backend runtime while the test runs.
        irori_core::json_store::write(
            &Paths::get().settings_file(),
            &serde_json::json!({ "checkForUpdatesOnStartup": false }),
        )
        .expect("write settings");
        root
    })
}

fn backend() -> Backend {
    let root = test_root();
    let game = test_game();
    let installed = installed_game(root);
    let id = game.id();
    let b = Backend::start_for_tests(move |_, _| {
        vec![
            Arc::new(FakeStore { game }) as DynStore,
            Arc::new(FakeStore { game: steam_game() }) as DynStore,
            Arc::new(FakeStore { game: installed }) as DynStore,
        ]
    })
    .expect("backend");
    for _ in 0..400 {
        if b.library().get(&id).is_some() {
            break;
        }
        settle();
    }
    settle();
    b
}

/// Give the backend runtime time to finish work started by the last step.
fn settle() {
    std::thread::sleep(std::time::Duration::from_millis(50));
}

fn open_page(cx: &mut TestAppContext, id: GameId) -> (Backend, AnyWindowHandle, Entity<GamePage>) {
    open_page_with_compat(cx, id, crate::CompatibilityInfo::default())
}

fn open_page_with_compat(
    cx: &mut TestAppContext,
    id: GameId,
    compat: crate::CompatibilityInfo,
) -> (Backend, AnyWindowHandle, Entity<GamePage>) {
    // This integration test receives events from the real Tokio backend.
    cx.executor().allow_parking();
    let b = backend();
    let shared = b.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(shared, cx);
        crate::init(cx);
        // Keep the compatibility panel off the network.
        crate::install_hooks(
            crate::GameHooks::new().with_compatibility(Arc::new(move |_, _| {
                irori_ui::BackendTask::ready(Ok(compat.clone()))
            })),
            cx,
        );
    });
    let (handle, page) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| GamePage::new(id, window, cx))
        })
        .expect("open window")
    });
    settle();
    cx.run_until_parked();
    (b, handle, page)
}

fn primary(cx: &mut TestAppContext, page: &Entity<GamePage>) -> Option<PrimaryAction> {
    cx.update(|cx| page.read(cx).primary_action(cx))
}

#[gpui_kit::test]
fn ctrl_enter_opens_the_install_sheet(cx: &mut TestAppContext) {
    let id = test_game().id();
    let (_b, handle, page) = open_page(cx, id);

    cx.update(|cx| assert_eq!(page.read(cx).title().as_deref(), Some("Test Quest")));
    assert_eq!(primary(cx, &page), Some(PrimaryAction::Install));
    let has_dialog = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("window")
    };
    assert!(!has_dialog(cx));

    // The key binding runs the same command as the Install button.
    cx.dispatch_keystroke(handle, Keystroke::parse("ctrl-enter").expect("keystroke"));
    settle();
    cx.run_until_parked();
    assert!(has_dialog(cx));
    // Both accounts own the game: the dialog asks which one installs it.
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("install-header").is_some());
    assert!(vcx.debug_bounds("install-account").is_some());
    let toggle = vcx
        .debug_bounds("more-options-toggle")
        .expect("more options toggle should be visible");
    if !cfg!(target_os = "macos") {
        assert!(vcx.debug_bounds("more-options-body").is_none());
        // Clicking the collapsible header expands the advanced options body.
        vcx.simulate_click(toggle.center(), gpui_kit::Modifiers::default());
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("more-options-body").is_some());
    }

    // An unbound key leaves the page alone.
    cx.update_window(handle, |_, window, cx| window.close_dialog(cx))
        .expect("window");
    cx.dispatch_keystroke(handle, Keystroke::parse("ctrl-shift-z").expect("keystroke"));
    cx.run_until_parked();
    assert!(!has_dialog(cx));
}

#[gpui_kit::test]
fn modify_dialog_auto_expands_more_options(cx: &mut TestAppContext) {
    let id = GameId::new(Runner::Legendary, "installed-quest");
    let (_b, handle, _page) = open_page(cx, id.clone());

    cx.update_window(handle, |_, window, cx| {
        crate::open_modify_sheet(id.clone(), window, cx);
    })
    .expect("window");
    settle();
    cx.run_until_parked();

    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("window")
    );
    assert!(vcx.debug_bounds("install-header").is_some());
    assert!(vcx.debug_bounds("more-options-toggle").is_some());
    assert!(vcx.debug_bounds("more-options-body").is_some());
    assert!(vcx.debug_bounds("import-instead").is_none());
    assert!(vcx.debug_bounds("run-offline-installer").is_none());

    cx.update_window(handle, |_, window, cx| window.close_dialog(cx))
        .expect("window");
    cx.run_until_parked();
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("window")
    );
}

#[gpui_kit::test]
fn install_modal_handles_keyboard_enter_space_and_escape(cx: &mut TestAppContext) {
    let id = test_game().id();
    let (_b, handle, _page) = open_page(cx, id.clone());

    cx.update_window(handle, |_, window, cx| {
        crate::open_install_sheet(id.clone(), window, cx);
    })
    .expect("window");
    settle();
    cx.run_until_parked();

    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    let toggle = vcx
        .debug_bounds("more-options-toggle")
        .expect("more options toggle");

    // Click focuses the toggle and expands the body (unless auto-expanded on macOS).
    let initially_open = vcx.debug_bounds("more-options-body").is_some();
    vcx.simulate_click(toggle.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(
        vcx.debug_bounds("more-options-body").is_some(),
        !initially_open
    );

    // Pressing Enter while focused activates the toggle via Confirm without
    // accidentally dismissing the modal.
    cx.dispatch_keystroke(handle, Keystroke::parse("enter").expect("keystroke"));
    vcx.run_until_parked();
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("window"),
        "Enter on a focused toggle must not close the modal"
    );
    assert_eq!(
        vcx.debug_bounds("more-options-body").is_some(),
        initially_open
    );

    // Pressing Space while focused toggles it again via native KeyboardClickEvent.
    let space = Keystroke::parse("space").expect("keystroke");
    vcx.simulate_event(gpui_kit::KeyDownEvent {
        keystroke: space.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    vcx.simulate_event(gpui_kit::KeyUpEvent { keystroke: space });
    vcx.run_until_parked();
    assert_eq!(
        vcx.debug_bounds("more-options-body").is_some(),
        !initially_open
    );

    // Escape closes the modal cleanly.
    cx.dispatch_keystroke(handle, Keystroke::parse("escape").expect("keystroke"));
    vcx.run_until_parked();
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("window"),
        "Escape should close the install modal"
    );
}

#[gpui_kit::test]
fn import_instead_transitions_from_install_to_import_dialog(cx: &mut TestAppContext) {
    let id = test_game().id();
    let (_b, handle, _page) = open_page(cx, id.clone());

    cx.update_window(handle, |_, window, cx| {
        crate::open_install_sheet(id.clone(), window, cx);
    })
    .expect("window");
    settle();
    cx.run_until_parked();

    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("install-sheet").is_some());
    let import_btn = vcx
        .debug_bounds("import-instead")
        .expect("import button should be visible in install mode");
    let offline_btn = vcx
        .debug_bounds("run-offline-installer")
        .expect("run offline installer button should be visible in install mode");
    assert!(
        offline_btn.left() >= import_btn.right(),
        "run offline installer button should sit beside Locate… in the install footer"
    );
    vcx.simulate_click(import_btn.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();

    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("window"),
        "import dialog should now be open"
    );
    assert!(
        vcx.debug_bounds("install-sheet").is_none(),
        "install modal should have closed before opening import"
    );
    assert!(vcx.debug_bounds("install-header").is_none());
}

#[gpui_kit::test]
fn offline_installer_detection_shows_manual_choose_and_auto_imports(cx: &mut TestAppContext) {
    use gpui_kit::ParentElement as _;

    let game = test_game();
    let id = game.id();
    let (_b, handle, _page) = open_page(cx, id.clone());
    let tmp = tempfile::tempdir().expect("tempdir");
    let first = tmp.path().join("GameA");
    let second = tmp.path().join("GameB");
    std::fs::create_dir_all(&first).expect("dir a");
    std::fs::create_dir_all(&second).expect("dir b");

    let sheet = cx
        .update_window(handle, |_, window, cx| {
            let sheet = cx.new(|cx| {
                crate::InstallSheet::new(game.clone(), crate::InstallMode::Install, window, cx)
            });
            let footer = cx.new(|cx| crate::InstallFooter::new(sheet.clone(), cx));
            let dialog_sheet = sheet.clone();
            window.open_dialog(cx, move |d, _, _| {
                d.child(dialog_sheet.clone()).footer(footer.clone())
            });
            sheet
        })
        .expect("window");
    settle();
    cx.run_until_parked();

    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("run-offline-installer").is_some());

    // Non-zero exit + zero folders -> error alert with Open log, Locate folder…, and Scan again.
    cx.update_window(handle, |_, window, cx| {
        sheet.update(cx, |s, cx| {
            s.apply_offline_detection_for_test(
                tmp.path().to_path_buf(),
                Vec::new(),
                Some(tmp.path().join("setup.log")),
                Some(irori_services::InstallerFailure {
                    code: Some(1),
                    detail: Some("Operation not permitted".into()),
                    macos_tcc_hint: true,
                }),
                window,
                cx,
            );
        });
    })
    .expect("window");
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("offline-installer-manual").is_some());
    assert!(vcx.debug_bounds("offline-installer-failed-exit").is_some());
    assert!(vcx.debug_bounds("offline-installer-open-log").is_some());
    assert!(vcx.debug_bounds("offline-installer-locate").is_some());
    assert!(vcx.debug_bounds("offline-installer-scan-again").is_some());

    // Multiple folders detected -> inline chooser list.
    cx.update_window(handle, |_, window, cx| {
        sheet.update(cx, |s, cx| {
            s.apply_offline_detection_for_test(
                tmp.path().to_path_buf(),
                vec![first.clone(), second.clone()],
                None,
                None,
                window,
                cx,
            );
        });
    })
    .expect("window");
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("offline-installer-choose").is_some());

    // Exactly one folder detected (even after a benign non-zero exit like 3010) -> auto-imports.
    cx.update_window(handle, |_, window, cx| {
        sheet.update(cx, |s, cx| {
            s.apply_offline_detection_for_test(
                tmp.path().to_path_buf(),
                vec![first.clone()],
                None,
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
    .expect("window");
    settle();
    cx.run_until_parked();
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("window"),
        "auto-importing a single detected folder should close the install dialog"
    );
}

#[gpui_kit::test]
fn download_queue_drives_the_primary_action(cx: &mut TestAppContext) {
    let id = test_game().id();
    let (b, _handle, page) = open_page(cx, id.clone());
    assert_eq!(primary(cx, &page), Some(PrimaryAction::Install));

    // A paused queue keeps the install waiting: the page offers Resume.
    b.pause_downloads();
    b.enqueue_install(
        id.clone(),
        "Test Quest".into(),
        InstallRequest::default(),
        0,
    );
    settle();
    cx.run_until_parked();
    assert_eq!(primary(cx, &page), Some(PrimaryAction::Resume));

    // Removing it from the queue returns the page to Install.
    b.cancel_download(&id, true);
    settle();
    cx.run_until_parked();
    assert_eq!(primary(cx, &page), Some(PrimaryAction::Install));
}

#[gpui_kit::test]
fn play_twice_with_a_missing_emulator_opens_one_dialog(cx: &mut TestAppContext) {
    let id = test_game().id();
    let (_b, handle, _page) = open_page(cx, id.clone());
    let error = anyhow::Error::new(irori_engines::EngineMissing {
        engine: "retroarch".into(),
        name: "RetroArch".into(),
        core: None,
        pinned: None,
    });
    let play = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| {
            let params = irori_services::LaunchParams::default();
            assert!(irori_ui::save_conflict::resolve_launch_error(
                &id, params, &error, window, cx
            ));
        })
        .expect("window");
        cx.run_until_parked();
    };
    let has_dialog = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("window")
    };

    // A second press before the first dialog is answered doesn't stack another.
    play(cx);
    play(cx);
    assert!(has_dialog(cx));
    cx.update_window(handle, |_, window, cx| window.close_dialog(cx))
        .expect("window");
    cx.run_until_parked();
    assert!(!has_dialog(cx));

    // Once it's closed, Play offers the fix again.
    play(cx);
    assert!(has_dialog(cx));
}

#[gpui_kit::test]
fn an_emulator_without_a_build_here_is_explained(cx: &mut TestAppContext) {
    let id = test_game().id();
    let (_b, handle, _page) = open_page(cx, id.clone());
    let error = anyhow::Error::new(irori_engines::EngineUnavailable {
        engine: "anyps5".into(),
        name: "AnyPS5".into(),
        reason: irori_engines::Unavailable::NoBuild {
            hosts: vec!["linux-x86_64".into(), "windows-x86_64".into()],
        },
    });
    cx.update_window(handle, |_, window, cx| {
        let params = irori_services::LaunchParams::default();
        assert!(irori_ui::save_conflict::resolve_launch_error(
            &id, params, &error, window, cx
        ));
    })
    .expect("window");
    cx.run_until_parked();
    // It explains why in a dialog rather than failing silently.
    let has_dialog = cx
        .update_window(handle, |_, window, cx| window.has_active_dialog(cx))
        .expect("window");
    assert!(has_dialog);
}

#[gpui_kit::test]
fn a_launch_being_prepared_is_cancelled_with_escape_or_its_button(cx: &mut TestAppContext) {
    let id = test_game().id();
    let (b, handle, page) = open_page(cx, id.clone());
    // Escape on an idle page goes on to whatever else takes it.
    cx.dispatch_keystroke(handle, Keystroke::parse("escape").expect("keystroke"));
    cx.run_until_parked();

    let (guard, token) = b.statuses.launch_guard(&id);
    settle();
    cx.run_until_parked();
    assert_eq!(primary(cx, &page), Some(PrimaryAction::Launching));
    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .expect("window");
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("cancel-launch").is_some(),
        "a Cancel button"
    );

    cx.dispatch_keystroke(handle, Keystroke::parse("escape").expect("keystroke"));
    cx.run_until_parked();
    assert!(token.is_cancelled());
    drop(guard);

    // The launch then ends with an error nobody needs to see.
    let quiet = cx
        .update_window(handle, |_, window, cx| {
            let e = anyhow::Error::new(irori_services::LaunchCancelled);
            irori_ui::save_conflict::resolve_launch_error(&id, Default::default(), &e, window, cx)
                && !window.has_active_dialog(cx)
        })
        .expect("window");
    assert!(quiet);
}

#[gpui_kit::test]
fn a_running_game_offers_back_to_game_beside_stop(cx: &mut TestAppContext) {
    let id = test_game().id();
    let (b, handle, page) = open_page(cx, id.clone());
    let drawn = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("window");
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.run_until_parked();
        vcx.debug_bounds("back-to-game").is_some()
    };
    assert!(!drawn(cx), "nothing to go back to while it isn't running");

    b.statuses.set(&id, irori_core::StatusKind::Playing);
    settle();
    cx.run_until_parked();
    assert_eq!(primary(cx, &page), Some(PrimaryAction::Stop));
    assert!(drawn(cx), "Back to game sits beside Stop");
    b.statuses.clear(&id);
}

#[gpui_kit::test]
fn the_settings_shortcut_reaches_a_steam_games_launch_settings(cx: &mut TestAppContext) {
    let id = steam_game().id();
    let (_b, handle, page) = open_page(cx, id.clone());
    cx.update(|cx| assert_eq!(page.read(cx).title().as_deref(), Some("Portal 2")));

    // The Settings button runs the same command as this shortcut.
    cx.dispatch_keystroke(handle, Keystroke::parse("ctrl-shift-s").expect("keystroke"));
    cx.run_until_parked();
    let route = cx.update(|cx| irori_ui::nav::navigator(cx).read(cx).current().clone());
    assert_eq!(route, irori_ui::Route::GameSettings(id, "launch".into()));
}

#[gpui_kit::test]
fn a_store_pages_trailer_gets_a_stage(cx: &mut TestAppContext) {
    let steam = steam_game().id();
    let (_b, handle, page) = open_page(cx, steam.clone());
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    // The screenshots strip offers the trailer; its stage opens on demand.
    let toggle = vcx
        .debug_bounds("focus-toggle-trailer")
        .expect("focus-toggle-trailer");
    vcx.simulate_click(toggle.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("focus-trailer-stage").is_some());
    cx.update(|cx| {
        assert!(page.read(cx).has_trailer(cx));
        // The palette reaches the open page's player.
        assert!(irori_ui::trailer::has_trailer(&steam, cx));
    });
}

#[gpui_kit::test]
fn toggle_trailer_action_expands_collapsed_stage(cx: &mut TestAppContext) {
    let steam = steam_game().id();
    let (_b, handle, _page) = open_page(cx, steam);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("focus-trailer-stage").is_none());
    vcx.dispatch_action(crate::ToggleTrailer);
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("focus-trailer-stage").is_some());
}

#[gpui_kit::test]
fn a_page_without_trailers_has_no_stage(cx: &mut TestAppContext) {
    let gog = test_game().id();
    let (_b, handle, page) = open_page(cx, gog.clone());
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("focus-toggle-trailer").is_none());
    cx.update(|cx| {
        assert!(!page.read(cx).has_trailer(cx));
        assert!(!irori_ui::trailer::has_trailer(&gog, cx));
    });
}

#[gpui_kit::test]
fn hero_cards_badges_tabs_and_screenshots(cx: &mut TestAppContext) {
    let hltb = crate::HowLongToBeat {
        main: Some(11.),
        main_extra: Some(14.),
        completionist: Some(19.),
        url: None,
    };
    let compat = crate::CompatibilityInfo {
        protondb_tier: Some("Platinum".into()),
        steam_deck: Some(crate::SteamDeckStatus::Verified),
        how_long_to_beat: Some(hltb),
        known_fixes: vec!["Winetricks: vcrun2019".into()],
        ..Default::default()
    };
    let (_b, handle, page) = open_page_with_compat(cx, steam_game().id(), compat);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    let expected = [
        "game-hero-banner",
        "focus-bento-grid",
        "focus-bento-playtime",
        "focus-bento-achievements",
        "focus-bento-hltb",
        "hero-rating-pill",
        "game-install-setup",
        "focus-screenshots-strip",
        "hero-badge-deck",
    ];
    for sel in expected {
        assert!(vcx.debug_bounds(sel).is_some(), "missing {sel}");
    }
    assert!(
        vcx.debug_bounds("game-hltb-card").is_none(),
        "HowLongToBeat is consolidated into focus-bento-hltb instead of duplicated in the inspector"
    );
    let click = |vcx: &mut VisualTestContext, sel: &'static str| {
        let b = vcx.debug_bounds(sel).expect(sel);
        vcx.simulate_click(b.center(), gpui_kit::Modifiers::default());
        vcx.run_until_parked();
    };
    let tab = |vcx: &mut VisualTestContext| vcx.update(|_, cx| page.read(cx).active_tab());
    assert_eq!(tab(&mut vcx), crate::InfoTab::About);
    assert!(
        vcx.debug_bounds("game-tabs-bar").is_some(),
        "missing game-tabs-bar"
    );
    click(&mut vcx, "hero-badge-protondb");
    assert_eq!(tab(&mut vcx), crate::InfoTab::Compatibility);
    for (k, exp) in [
        ("pageup", crate::InfoTab::News),
        ("pageup", crate::InfoTab::Achievements),
        ("pageup", crate::InfoTab::About),
    ] {
        cx.dispatch_keystroke(handle, Keystroke::parse(k).expect("keystroke"));
        vcx.run_until_parked();
        assert_eq!(tab(&mut vcx), exp);
    }
    click(&mut vcx, "focus-bento-achievements");
    assert_eq!(tab(&mut vcx), crate::InfoTab::Achievements);
    for (k, exp) in [
        ("pagedown", crate::InfoTab::News),
        ("pageup", crate::InfoTab::Achievements),
        ("pageup", crate::InfoTab::About),
    ] {
        cx.dispatch_keystroke(handle, Keystroke::parse(k).expect("keystroke"));
        vcx.run_until_parked();
        assert_eq!(tab(&mut vcx), exp);
    }
    // The screenshots sit below the cards in Overview: scroll to them.
    let banner = vcx
        .debug_bounds("game-hero-banner")
        .expect("game-hero-banner");
    vcx.simulate_event(gpui_kit::ScrollWheelEvent {
        position: banner.center(),
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
            gpui_kit::px(0.),
            gpui_kit::px(-600.),
        )),
        modifiers: Default::default(),
        touch_phase: gpui_kit::TouchPhase::Moved,
    });
    vcx.run_until_parked();
    click(&mut vcx, "focus-shot-0");
    assert!(vcx.debug_bounds("screenshot-viewer").is_some());
}

#[gpui_kit::test]
fn compat_tab_hidden_when_only_hero_and_hltb_data_exist(cx: &mut TestAppContext) {
    let compat = crate::CompatibilityInfo {
        protondb_tier: Some("Gold".into()),
        protondb_url: Some("https://www.protondb.com/app/1091500".into()),
        steam_deck: Some(crate::SteamDeckStatus::Unsupported),
        how_long_to_beat: Some(crate::HowLongToBeat {
            main: Some(25.),
            main_extra: Some(45.),
            completionist: Some(80.),
            url: None,
        }),
        ..Default::default()
    };
    let (_b, handle, page) = open_page_with_compat(cx, steam_game().id(), compat);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("hero-badge-protondb").is_some());
    assert!(vcx.debug_bounds("hero-badge-deck").is_some());
    let has_compat_tab = vcx.update(|_, cx| {
        page.read(cx)
            .tabs(cx)
            .iter()
            .any(|(t, _)| *t == crate::InfoTab::Compatibility)
    });
    assert!(
        !has_compat_tab,
        "Compatibility tab should stay hidden when no extra details exist beyond Hero/HLTB"
    );
}

#[gpui_kit::test]
fn controller_hint_bar_follows_gamepad_and_mouse(cx: &mut TestAppContext) {
    use irori_ui::controller_hint::{HintFamily, set_active};
    let (_b, handle, _page) = open_page(cx, test_game().id());
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("game-controller-hints").is_none());
    vcx.update(|_, cx| set_active(HintFamily::PlayStation, cx));
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("game-controller-hints").is_some());
    let hero = vcx.debug_bounds("game-hero-banner").expect("hero banner");
    let pt = hero.origin + gpui_kit::point(gpui_kit::px(8.), gpui_kit::px(8.));
    vcx.simulate_click(pt, gpui_kit::Modifiers::default());
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("game-controller-hints").is_none());
}

#[test]
fn settings_open_where_they_apply() {
    use crate::ops::settings_section;
    assert_eq!(settings_section(&test_game().id()), Some("general"));
    let steam = steam_game().id();
    assert_eq!(settings_section(&steam), Some("launch"));
    assert_eq!(
        settings_section(&GameId::new(Runner::Launchers, "battlenet:wow")),
        None
    );
}

#[gpui_kit::test]
fn more_actions_dropdown_stays_within_visible_bounds_below_trigger(cx: &mut TestAppContext) {
    use gpui_kit::component::button::Button;
    use gpui_kit::component::menu::PopupMenu;
    use gpui_kit::component::popover::Popover;
    use gpui_kit::{
        Bounds, InteractiveElement as _, ParentElement as _, Render, Styled as _, WindowBounds,
        div, point, px, size,
    };

    cx.executor().allow_parking();
    let b = backend();
    let shared = b.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(shared, cx);
        crate::init(cx);
        crate::install_hooks(
            crate::GameHooks::new().with_compatibility(Arc::new(move |_, _| {
                irori_ui::BackendTask::ready(Ok(crate::CompatibilityInfo::default()))
            })),
            cx,
        );
    });
    let id = GameId::new(Runner::Legendary, "installed-quest");
    let win_bounds = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(720.)));
    let (handle, page) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(win_bounds)),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| GamePage::new(id.clone(), window, cx)),
        )
        .expect("open window")
    });
    settle();
    cx.run_until_parked();

    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    let trigger = vcx
        .debug_bounds("game-more-trigger")
        .expect("game-more-trigger");
    let measured = vcx.update(|_, cx| page.read(cx).more_anchor_bottom());
    assert_eq!(
        measured,
        Some(trigger.bottom()),
        "GamePage should record the More actions button bottom edge during prepaint"
    );

    // Clicking the real More actions trigger opens the dropdown and moves focus into it.
    let focus_before = vcx.update(|window, cx| window.focused(cx));
    vcx.simulate_click(trigger.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();
    let focus_while_open = vcx.update(|window, cx| window.focused(cx));
    assert_ne!(
        focus_while_open, focus_before,
        "clicking More actions should open and focus the PopupMenu"
    );
    vcx.dispatch_keystroke(handle, Keystroke::parse("escape").expect("escape"));
    vcx.run_until_parked();

    // Render the exact `build_menu` output inside a Popover
    // anchored at the same vertical position as the hero's More actions button
    // so we can assert its painted bounds stay below the trigger and inside
    // `visible_bounds(window)`.
    struct MenuHost {
        menu: Entity<PopupMenu>,
        trigger_top: gpui_kit::Pixels,
        trigger_bottom: gpui_kit::Pixels,
    }
    impl Render for MenuHost {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            let menu = self.menu.clone();
            let trigger_h = (self.trigger_bottom - self.trigger_top).max(px(32.));
            div().size_full().pt(self.trigger_top).pl(px(400.)).child(
                Popover::new("test-more-actions-popover")
                    .appearance(false)
                    .default_open(true)
                    .trigger(Button::new("test-more-trigger").h(trigger_h).label("..."))
                    .content(move |_, _, _| {
                        div()
                            .debug_selector(|| "test-more-actions-menu".into())
                            .child(menu.clone())
                    }),
            )
        }
    }

    let weak_page = page.downgrade();
    let (menu_win, _host) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(win_bounds)),
                ..Default::default()
            },
            cx,
            |window, cx| {
                let menu_id = id.clone();
                let anchor_bottom = trigger.bottom();
                let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
                    crate::page::build_menu(
                        menu,
                        &menu_id,
                        crate::page::MenuOptions {
                            shortcuts_exist: Some(false),
                            store_url: Some("https://example.invalid/game".into()),
                            page: Some(weak_page.clone()),
                            anchor_bottom: Some(anchor_bottom),
                        },
                        window,
                        cx,
                    )
                });
                cx.new(|_| MenuHost {
                    menu,
                    trigger_top: trigger.top(),
                    trigger_bottom: trigger.bottom(),
                })
            },
        )
        .expect("open menu host window")
    });
    for _ in 0..2 {
        cx.update_window(menu_win, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("draw menu host");
        cx.run_until_parked();
    }
    let mut mvcx = VisualTestContext::from_window(menu_win, cx);
    mvcx.run_until_parked();

    let visible = mvcx.update(|window, _| irori_ui::style::visible_bounds(window));
    let menu_bounds = mvcx
        .debug_bounds("test-more-actions-menu")
        .expect("test-more-actions-menu");
    assert!(
        menu_bounds.top() >= visible.top(),
        "menu top ({:?}) overflowed above visible top ({:?})",
        menu_bounds.top(),
        visible.top(),
    );
    assert!(
        menu_bounds.bottom() <= visible.bottom(),
        "menu bottom ({:?}) overflowed below visible bottom ({:?})",
        menu_bounds.bottom(),
        visible.bottom(),
    );
    assert!(
        menu_bounds.top() >= trigger.bottom() - px(1.),
        "menu top ({:?}) overlapped above trigger bottom ({:?})",
        menu_bounds.top(),
        trigger.bottom(),
    );
}

#[gpui_kit::test]
fn copy_switcher_remembers_the_selected_default_copy(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let _ = test_root();

    let epic_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Legendary),
            app_name: "dual-epic".into(),
            title: "Dual Copy Quest".into(),
            installable: true,
            platforms: vec![InstallPlatform::Windows],
            ..Default::default()
        }
        .finalize(),
    );
    let steam_copy = Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            app_name: "dual-steam".into(),
            title: "Dual Copy Quest".into(),
            platforms: vec![InstallPlatform::Linux],
            ..Default::default()
        }
        .finalize(),
    );
    let epic = epic_game.id();
    let steam = steam_copy.id();

    let b = Backend::start_for_tests(move |_, _| {
        vec![
            Arc::new(FakeStore {
                game: epic_game.clone(),
            }) as DynStore,
            Arc::new(FakeStore {
                game: steam_copy.clone(),
            }) as DynStore,
        ]
    })
    .expect("backend");
    for _ in 0..400 {
        if b.library().copies_of(&epic).len() == 2 {
            break;
        }
        settle();
    }
    settle();

    struct Cleanup {
        backend: Backend,
        keys: [String; 2],
    }
    impl Drop for Cleanup {
        fn drop(&mut self) {
            self.backend.userdata.update(None, |d| {
                for key in &self.keys {
                    d.overrides.remove(key);
                }
            });
        }
    }
    let _cleanup = Cleanup {
        backend: b.clone(),
        keys: [epic.key(), steam.key()],
    };
    b.userdata.update(Some(&epic), |d| {
        d.overrides.remove(&epic.key());
        d.overrides.remove(&steam.key());
    });
    for _ in 0..100 {
        if b.library().entry_of(&epic).map(|g| g.id()) == Some(epic.clone()) {
            break;
        }
        settle();
    }

    // Without a user choice, Epic leads Steam when neither copy is installed.
    assert_eq!(
        b.library().entry_of(&epic).map(|g| g.id()),
        Some(epic.clone())
    );

    let shared = b.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(shared, cx);
        crate::init(cx);
        crate::install_hooks(
            crate::GameHooks::new().with_compatibility(Arc::new(|_, _| {
                irori_ui::BackendTask::ready(Ok(crate::CompatibilityInfo::default()))
            })),
            cx,
        );
    });
    let epic_open = epic.clone();
    let (handle, _page) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| GamePage::new(epic_open, window, cx))
        })
        .expect("open window")
    });
    settle();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .expect("draw");
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    let steam_pill = vcx
        .debug_bounds("game-copy-steam:dual-steam")
        .expect("Steam copy switcher button should be visible");
    vcx.simulate_click(steam_pill.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();

    let route = cx.update(|cx| irori_ui::nav::navigator(cx).read(cx).current().clone());
    assert_eq!(route, irori_ui::Route::Game(steam.clone()));

    for _ in 0..100 {
        if b.library().entry_of(&epic).map(|g| g.id()) == Some(steam.clone()) {
            break;
        }
        settle();
    }
    assert!(
        b.userdata
            .snapshot()
            .overrides
            .get(&steam.key())
            .is_some_and(|o| o.default_copy),
        "copy switcher should persist default_copy for the chosen copy"
    );
    assert_eq!(
        b.library().entry_of(&epic).map(|g| g.id()),
        Some(steam),
        "Steam should now lead the grouped entry"
    );
}

#[gpui_kit::test]
fn viewer_mode_hides_hero_primary_and_keeps_rating(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let b = backend();
    let id = GameId::new(Runner::Legendary, "installed-quest");
    let shared = b.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(shared, cx);
        crate::init(cx);
        crate::install_hooks(
            crate::GameHooks::new().with_compatibility(Arc::new(|_, _| {
                irori_ui::BackendTask::ready(Ok(crate::CompatibilityInfo::default()))
            })),
            cx,
        );
    });
    let open_id = id.clone();
    let (handle, page) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| GamePage::new(open_id, window, cx))
        })
        .expect("open window")
    });
    let redraw = |cx: &mut TestAppContext| {
        settle();
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("draw");
    };
    redraw(cx);

    // Outside Viewer mode, the hero renders its primary Play/Install button,
    // which hosts the unified menu trigger (`game-more-trigger` inside
    // `game-primary-action`), eliminating the separate `...` button.
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.run_until_parked();
        let primary = vcx
            .debug_bounds("game-primary-action")
            .expect("hero primary action should render outside Viewer mode");
        let trigger = vcx
            .debug_bounds("game-more-trigger")
            .expect("unified split trigger should render inside primary action");
        assert!(
            trigger.left() >= primary.left() && trigger.right() <= primary.right(),
            "unified menu chevron ({trigger:?}) must sit inside primary button ({primary:?})"
        );
    }

    // Enable Viewer mode: primary action disappears live across page state and hero,
    // and the fallback `...` trigger remains available in the tools row.
    cx.update(|cx| {
        let settings = irori_ui::models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            Arc::make_mut(&mut s.app).ui.viewer_mode = true;
            cx.notify();
        });
    });
    redraw(cx);
    assert_eq!(
        cx.read(|cx| page.read(cx).primary_action(cx)),
        None,
        "primary_action must be None in Viewer mode"
    );
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.run_until_parked();
        assert!(
            vcx.debug_bounds("game-primary-action").is_none(),
            "hero primary action must be hidden in Viewer mode"
        );
        assert!(
            vcx.debug_bounds("game-more-trigger").is_some(),
            "fallback More actions button must appear when primary button is hidden"
        );
    }

    // Triggering run_primary in Viewer mode is a no-op (no launch or install sheet).
    cx.update_window(handle, |_, window, cx| {
        page.update(cx, |p, cx| p.run_primary(window, cx));
        assert!(!window.has_active_dialog(cx));
    })
    .expect("run_primary");
    assert_eq!(
        cx.read(|cx| irori_ui::models(cx).statuses.read(cx).kind(&id)),
        None
    );

    // Rating still works while Viewer mode is active.
    cx.update(|cx| crate::ops::set_rating(&id, Some(4), cx));
    settle();
    assert_eq!(
        b.userdata.snapshot().ratings.get(&id.key()).copied(),
        Some(4)
    );
    cx.update(|cx| crate::ops::set_rating(&id, None, cx));
}

#[gpui_kit::test]
fn focus_install_setup_updates_after_sideload_executable_directory_change(cx: &mut TestAppContext) {
    use irori_sideload::{SideloadApp, SideloadPlatform, SideloadStore};
    use irori_ui::hooks::GamePanel;

    cx.executor().allow_parking();
    let _ = test_root();

    let tmp = tempfile::tempdir().expect("temp dir");
    let old_dir = tmp.path().join("old-game-dir");
    let new_dir = tmp.path().join("new-game-dir");
    std::fs::create_dir_all(&old_dir).expect("old dir");
    std::fs::create_dir_all(&new_dir).expect("new dir");
    let old_exe = old_dir.join("game.exe");
    let new_exe = new_dir.join("game.exe");
    std::fs::write(&old_exe, vec![0u8; 1024]).expect("write old exe");
    std::fs::write(&new_exe, vec![0u8; 8192]).expect("write new exe");

    let cfg_dir = tmp.path().join("sideload-cfg");
    let store_slot: Arc<OnceLock<Arc<SideloadStore>>> = Arc::new(OnceLock::new());
    let slot_for_init = store_slot.clone();
    let b = Backend::start_for_tests(move |bus, settings| {
        let store = SideloadStore::with_config_dir(bus, settings, cfg_dir.clone());
        let _ = slot_for_init.set(store.clone());
        vec![store as DynStore]
    })
    .expect("backend");
    let store = store_slot.get().expect("sideload store").clone();

    let id = b
        .runtime()
        .block_on(store.add_app(SideloadApp {
            title: "Focus Moved Game".into(),
            executable: Some(old_exe),
            platform: SideloadPlatform::Windows,
            install_folder: Some(old_dir.clone()),
            ..Default::default()
        }))
        .expect("add sideload app");

    for _ in 0..100 {
        if b.library().get(&id).is_some() {
            break;
        }
        settle();
    }

    let shared = b.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(shared, cx);
        crate::init(cx);
        crate::install_hooks(
            crate::GameHooks::new().with_compatibility(Arc::new(move |_, _| {
                irori_ui::BackendTask::ready(Ok(crate::CompatibilityInfo::default()))
            })),
            cx,
        );
    });

    let focus_id = id.clone();
    let (handle, page) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| GamePage::embedded(focus_id, GamePanel::Focus, window, cx))
        })
        .expect("open window")
    });
    let pump = |cx: &mut TestAppContext| {
        settle();
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("draw");
    };
    for _ in 0..20 {
        pump(cx);
        if cx.read(|cx| page.read(cx).measured_size_for_test().is_some()) {
            break;
        }
    }
    assert_eq!(
        cx.read(|cx| page.read(cx).install_path_for_test()),
        Some(old_dir)
    );
    let initial_size = cx
        .read(|cx| page.read(cx).measured_size_for_test())
        .expect("initial measured size");
    assert!(
        (1024..8192).contains(&initial_size),
        "expected initial size near 1024 bytes, got {initial_size}"
    );

    // Edit only `executable` to point at `new_dir/game.exe` (as in issue #773).
    let mut edited = store.app(&id.app_name).expect("stored app");
    edited.executable = Some(new_exe);
    b.runtime()
        .block_on(store.edit_app(&id.app_name, edited))
        .expect("edit app");

    for _ in 0..40 {
        pump(cx);
        let path_ok = cx.read(|cx| page.read(cx).install_path_for_test()) == Some(new_dir.clone());
        let size_ok = cx
            .read(|cx| page.read(cx).measured_size_for_test())
            .is_some_and(|s| s >= 8192);
        if path_ok && size_ok {
            break;
        }
    }

    assert_eq!(
        cx.read(|cx| page.read(cx).install_path_for_test()),
        Some(new_dir),
        "Focus layout GamePage must register the new install directory"
    );
    let updated_size = cx
        .read(|cx| page.read(cx).measured_size_for_test())
        .expect("recomputed measured size");
    assert!(
        updated_size >= 8192,
        "Installation & setup size badge must re-measure the new folder (got {updated_size})"
    );
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("game-install-setup").is_some());
    assert!(vcx.debug_bounds("game-setup-paths").is_some());
}

#[gpui_kit::test]
fn predownload_hero_shows_anticheat_and_pc_check_badges_and_jumps_to_tabs(cx: &mut TestAppContext) {
    let mut ac = crate::AnticheatReport::new(crate::AnticheatStatus::Supported);
    ac.anticheats = vec!["Easy Anti-Cheat".into()];
    let compat = crate::CompatibilityInfo {
        protondb_tier: Some("Gold".into()),
        steam_deck: Some(crate::SteamDeckStatus::Verified),
        anticheat: Some(ac),
        ..Default::default()
    };
    let (_b, handle, page) = open_page_with_compat(cx, test_game().id(), compat);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    for _ in 0..20 {
        settle();
        vcx.run_until_parked();
        if vcx.debug_bounds("hero-badge-pc-check").is_some()
            && vcx.debug_bounds("hero-badge-anticheat").is_some()
        {
            break;
        }
    }

    for sel in [
        "hero-compat-badges",
        "hero-badge-protondb",
        "hero-badge-anticheat",
        "hero-badge-deck",
        "hero-badge-pc-check",
    ] {
        assert!(vcx.debug_bounds(sel).is_some(), "missing {sel}");
    }

    // Clicking the pre-download PC-check badge jumps straight to Requirements.
    let pc_btn = vcx
        .debug_bounds("hero-badge-pc-check")
        .expect("hero-badge-pc-check");
    vcx.simulate_click(pc_btn.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(
        vcx.update(|_, cx| page.read(cx).active_tab()),
        crate::InfoTab::Requirements
    );

    // Clicking the anti-cheat badge jumps straight to Compatibility.
    let ac_btn = vcx
        .debug_bounds("hero-badge-anticheat")
        .expect("hero-badge-anticheat");
    vcx.simulate_click(ac_btn.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(
        vcx.update(|_, cx| page.read(cx).active_tab()),
        crate::InfoTab::Compatibility
    );
}

#[gpui_kit::test]
fn install_modal_shows_anticheat_badge_and_collapsible_requirements(cx: &mut TestAppContext) {
    let mut ac = crate::AnticheatReport::new(crate::AnticheatStatus::Supported);
    ac.anticheats = vec!["Easy Anti-Cheat".into()];
    let compat = crate::CompatibilityInfo {
        protondb_tier: Some("Gold".into()),
        steam_deck: Some(crate::SteamDeckStatus::Verified),
        anticheat: Some(ac),
        ..Default::default()
    };
    let id = test_game().id();
    let (_b, handle, _page) = open_page_with_compat(cx, id.clone(), compat);

    cx.update_window(handle, |_, window, cx| {
        crate::open_install_sheet(id.clone(), window, cx);
    })
    .expect("window");

    let mut vcx = VisualTestContext::from_window(handle, cx);
    for _ in 0..20 {
        settle();
        vcx.run_until_parked();
        if vcx.debug_bounds("install-requirements-toggle").is_some() {
            break;
        }
    }

    if cfg!(target_os = "linux") {
        assert!(
            vcx.debug_bounds("install-protondb-badge").is_some(),
            "missing install-protondb-badge"
        );
        assert!(
            vcx.debug_bounds("install-anticheat-badge").is_some(),
            "missing install-anticheat-badge"
        );
        assert!(
            vcx.debug_bounds("install-deck-badge").is_some(),
            "missing install-deck-badge"
        );
    }

    let toggle = vcx
        .debug_bounds("install-requirements-toggle")
        .expect("install-requirements-toggle");
    assert!(
        vcx.debug_bounds("install-requirements-body").is_none(),
        "requirements table must stay collapsed by default inside install modal"
    );

    vcx.simulate_click(toggle.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("install-requirements-body").is_some(),
        "clicking install-requirements-toggle must expand the requirements table"
    );
    assert!(
        vcx.debug_bounds("install-requirements-pc-strip").is_some(),
        "expanded install requirements must show the compact hardware comparison strip"
    );

    let toggle = vcx
        .debug_bounds("install-requirements-toggle")
        .expect("install-requirements-toggle after expand");
    vcx.simulate_click(toggle.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("install-requirements-body").is_none(),
        "clicking install-requirements-toggle again must collapse the table"
    );
}

struct MultiCopyStore {
    runner: Runner,
    games: Vec<Arc<GameInfo>>,
    multi_owner: bool,
}

#[async_trait]
impl Store for MultiCopyStore {
    fn runner(&self) -> Runner {
        self.runner
    }
    async fn init(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        None
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    fn accounts(&self) -> Vec<StoreAccount> {
        if !self.multi_owner {
            return Vec::new();
        }
        ["Alice", "Bob"]
            .into_iter()
            .map(|name| StoreAccount {
                slot: name.to_lowercase(),
                account_id: name.to_lowercase(),
                display_name: name.into(),
                signed_in: true,
                games: self.games.len(),
                ..Default::default()
            })
            .collect()
    }
    fn game_owners(&self) -> std::collections::HashMap<String, Vec<String>> {
        if !self.multi_owner {
            return std::collections::HashMap::new();
        }
        self.games
            .iter()
            .map(|g| {
                (
                    g.app_name.clone(),
                    vec!["alice".to_string(), "bob".to_string()],
                )
            })
            .collect()
    }
    async fn login(&self, _: &str) -> anyhow::Result<UserInfo> {
        anyhow::bail!("not supported")
    }
    async fn logout(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> anyhow::Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.games.clone()
    }
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.games.iter().find(|g| g.app_name == app_name).cloned()
    }
    async fn extra_info(&self, _: &str) -> anyhow::Result<ExtraInfo> {
        Ok(ExtraInfo::default())
    }
    async fn achievements(&self, _: &str, _: &str) -> anyhow::Result<Vec<irori_core::Achievement>> {
        Ok(Vec::new())
    }
    async fn install_info(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        _: &InstallInfoQuery,
    ) -> anyhow::Result<InstallInfo> {
        Ok(InstallInfo {
            app_name: app_name.into(),
            platform,
            download_size: 1 << 30,
            disk_size: 2 << 30,
            ..Default::default()
        })
    }
    async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> anyhow::Result<Outcome> {
        Ok(Outcome::Done)
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> anyhow::Result<Outcome> {
        Ok(Outcome::Done)
    }
    async fn repair(&self, _: &str, _: OpContext) -> anyhow::Result<Outcome> {
        Ok(Outcome::Done)
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> anyhow::Result<()> {
        Ok(())
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> anyhow::Result<()> {
        Ok(())
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> anyhow::Result<()> {
        Ok(())
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> anyhow::Result<LaunchPlan> {
        anyhow::bail!("not supported")
    }
}

fn multi_copy_backend(
    gog_games: Vec<Arc<GameInfo>>,
    epic_games: Vec<Arc<GameInfo>>,
    psn_games: Vec<Arc<GameInfo>>,
    wait_for: &GameId,
) -> Backend {
    let _ = test_root();
    let b = Backend::start_for_tests(move |_, _| {
        vec![
            Arc::new(MultiCopyStore {
                runner: Runner::Gog,
                games: gog_games,
                multi_owner: true,
            }) as DynStore,
            Arc::new(MultiCopyStore {
                runner: Runner::Legendary,
                games: epic_games,
                multi_owner: false,
            }) as DynStore,
            Arc::new(MultiCopyStore {
                runner: Runner::Psn,
                games: psn_games,
                multi_owner: false,
            }) as DynStore,
        ]
    })
    .expect("backend");
    for _ in 0..400 {
        if b.library().get(wait_for).is_some() {
            break;
        }
        settle();
    }
    settle();
    b
}

#[gpui_kit::test]
fn drawer_store_switcher_renders_for_multiple_copies_and_emits_in_place_switch(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{Bounds, Modifiers, px, size};
    use irori_ui::hooks::GamePanel;

    cx.executor().allow_parking();
    let gog_single = Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: "solo-1".into(),
            title: "Solo Adventure".into(),
            installable: true,
            ..Default::default()
        }
        .finalize(),
    );
    let gog_copy = Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: "hades-gog".into(),
            title: "Hades".into(),
            installable: true,
            ..Default::default()
        }
        .finalize(),
    );
    let epic_copy = Arc::new(
        GameInfo {
            runner: Some(Runner::Legendary),
            app_name: "hades-epic".into(),
            title: "Hades".into(),
            installable: true,
            ..Default::default()
        }
        .finalize(),
    );
    let solo_id = gog_single.id();
    let gog_id = gog_copy.id();
    let epic_id = epic_copy.id();
    let b = multi_copy_backend(
        vec![gog_single, gog_copy],
        vec![epic_copy],
        Vec::new(),
        &gog_id,
    );
    assert_eq!(b.library().copies_of(&gog_id).len(), 2);

    let shared = b.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(shared, cx);
        crate::init(cx);
        crate::install_hooks(
            crate::GameHooks::new().with_compatibility(Arc::new(|_, _| {
                irori_ui::BackendTask::ready(Ok(crate::CompatibilityInfo::default()))
            })),
            cx,
        );
    });

    let opts = || WindowOptions {
        window_bounds: Some(gpui_kit::WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(460.), px(820.)),
        ))),
        ..Default::default()
    };

    // Single-copy game stays a static pill (no switcher).
    let (solo_win, _solo_page) = cx.update(|cx| {
        gpui_kit::open_window(opts(), cx, |window, cx| {
            cx.new(|cx| GamePage::embedded(solo_id.clone(), GamePanel::Drawer, window, cx))
        })
        .expect("solo drawer window")
    });
    settle();
    cx.run_until_parked();
    {
        let mut vcx = VisualTestContext::from_window(solo_win, cx);
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("drawer-hero-store").is_some());
        assert!(vcx.debug_bounds("drawer-hero-store-switcher").is_none());
    }

    // Multi-copy game upgrades the pill into an interactive store switcher.
    let emitted = std::rc::Rc::new(std::cell::RefCell::new(Vec::<crate::GamePageEvent>::new()));
    let emitted_sub = emitted.clone();
    let gog_for_drawer = gog_id.clone();
    let (drawer_win, _drawer_page) = cx.update(|cx| {
        gpui_kit::open_window(opts(), cx, |window, cx| {
            let page =
                cx.new(|cx| GamePage::embedded(gog_for_drawer, GamePanel::Drawer, window, cx));
            window
                .subscribe(&page, cx, move |_, event, _, _| {
                    emitted_sub.borrow_mut().push(event.clone());
                })
                .detach();
            page
        })
        .expect("multi-copy drawer window")
    });
    settle();
    cx.run_until_parked();

    let switcher_bounds = {
        let mut vcx = VisualTestContext::from_window(drawer_win, cx);
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("drawer-hero-store").is_none());
        vcx.debug_bounds("drawer-hero-store-switcher")
            .expect("drawer-hero-store-switcher should render for 2+ copies")
    };

    // Clicking the switcher opens the popup menu with both copies.
    let epic_bounds = {
        let mut vcx = VisualTestContext::from_window(drawer_win, cx);
        vcx.simulate_click(switcher_bounds.center(), Modifiers::default());
        vcx.run_until_parked();
        assert!(
            vcx.debug_bounds("drawer-store-copy-gog:hades-gog")
                .is_some(),
            "current copy should be listed in drawer switcher menu"
        );
        vcx.debug_bounds("drawer-store-copy-legendary:hades-epic")
            .expect("other copy should be listed in drawer switcher menu")
    };

    // Clicking the Epic copy switches the drawer in place via SelectInFocus
    // without navigating away to Route::Game, and updates the default copy.
    {
        let mut vcx = VisualTestContext::from_window(drawer_win, cx);
        vcx.simulate_click(epic_bounds.center(), Modifiers::default());
        vcx.run_until_parked();
    }
    assert!(
        emitted
            .borrow()
            .contains(&crate::GamePageEvent::SelectInFocus(epic_id.clone())),
        "expected SelectInFocus({epic_id:?}), got {:?}",
        emitted.borrow()
    );
    assert_eq!(
        cx.read(|cx| irori_ui::nav::navigator(cx).read(cx).current().clone()),
        irori_ui::Route::Library,
        "switching copy in drawer must not navigate away from the library"
    );

    // Backend default copy updates asynchronously to Epic.
    for _ in 0..40 {
        if b.library().copies_of(&gog_id).first() == Some(&epic_id) {
            break;
        }
        settle();
    }
    assert_eq!(
        b.library().copies_of(&gog_id).first(),
        Some(&epic_id),
        "default copy should update to the selected store"
    );
}

#[gpui_kit::test]
fn install_header_store_switcher_switches_store_and_stays_static_in_modify(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{Bounds, Modifiers, px, size};

    cx.executor().allow_parking();
    let install_dir = tempfile::tempdir().expect("temp install dir");
    let gog_solo = Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: "solo-install".into(),
            title: "Solo Game".into(),
            installable: true,
            ..Default::default()
        }
        .finalize(),
    );
    let psn_solo = Arc::new(
        GameInfo {
            runner: Some(Runner::Psn),
            app_name: "solo-psn".into(),
            title: "Solo Game".into(),
            ..Default::default()
        }
        .finalize(),
    );
    let gog_multi = Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: "hades-gog-inst".into(),
            title: "Hades".into(),
            installable: true,
            ..Default::default()
        }
        .finalize(),
    );
    let epic_multi = Arc::new(
        GameInfo {
            runner: Some(Runner::Legendary),
            app_name: "hades-epic-inst".into(),
            title: "Hades".into(),
            installable: true,
            is_installed: true,
            install: Some(irori_core::InstalledInfo {
                install_path: install_dir.path().to_string_lossy().into_owned(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let psn_multi = Arc::new(
        GameInfo {
            runner: Some(Runner::Psn),
            app_name: "hades-psn-inst".into(),
            title: "Hades".into(),
            ..Default::default()
        }
        .finalize(),
    );

    let solo_id = gog_solo.id();
    let gog_id = gog_multi.id();
    let epic_id = epic_multi.id();
    let b = multi_copy_backend(
        vec![gog_solo, gog_multi],
        vec![epic_multi],
        vec![psn_solo, psn_multi],
        &gog_id,
    );
    assert_eq!(b.library().copies_of(&solo_id).len(), 2);
    assert_eq!(b.library().copies_of(&gog_id).len(), 3);

    let shared = b.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(shared, cx);
        crate::init(cx);
        crate::install_hooks(
            crate::GameHooks::new().with_compatibility(Arc::new(|_, _| {
                irori_ui::BackendTask::ready(Ok(crate::CompatibilityInfo::default()))
            })),
            cx,
        );
    });

    let page_id = gog_id.clone();
    let (handle, _page) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(gpui_kit::WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(1280.), px(960.)),
                ))),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| GamePage::new(page_id, window, cx)),
        )
        .expect("window")
    });
    settle();
    cx.run_until_parked();

    // 1. A game whose only sibling copy is read-only PSN stays a plain badge.
    cx.update_window(handle, |_, window, cx| {
        crate::open_install_sheet(solo_id.clone(), window, cx);
    })
    .expect("open solo install sheet");
    settle();
    cx.run_until_parked();
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("install-store-badge").is_some());
        assert!(vcx.debug_bounds("install-store-switcher").is_none());
    }
    cx.update_window(handle, |_, window, cx| window.close_dialog(cx))
        .expect("close solo dialog");
    cx.run_until_parked();

    // 2. InstallMode::Install with 2+ installable copies upgrades to a switcher
    //    (excluding read-only PSN) and resets cleanly to the chosen store.
    cx.update_window(handle, |_, window, cx| {
        crate::open_install_sheet(gog_id.clone(), window, cx);
    })
    .expect("open multi install sheet");
    settle();
    cx.run_until_parked();

    let switcher_bounds = {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.run_until_parked();
        assert!(
            vcx.debug_bounds("install-account").is_some(),
            "GOG store has 2 owners so install-account should render initially"
        );
        assert!(vcx.debug_bounds("install-store-badge").is_none());
        vcx.debug_bounds("install-store-switcher")
            .expect("install-store-switcher should render for 2+ installable copies")
    };

    let epic_bounds = {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.simulate_click(switcher_bounds.center(), Modifiers::default());
        vcx.run_until_parked();
        assert!(
            vcx.debug_bounds("install-store-copy-psn:hades-psn-inst")
                .is_none(),
            "read-only PSN copy must be excluded from install store switcher"
        );
        vcx.debug_bounds("install-store-copy-legendary:hades-epic-inst")
            .expect("Epic copy should be listed in install store switcher")
    };

    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.simulate_click(epic_bounds.center(), Modifiers::default());
        vcx.run_until_parked();
    }
    settle();
    cx.run_until_parked();

    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("dialog active"),
        "switching store in InstallHeader must reopen the install dialog for the target copy"
    );
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("install-store-switcher").is_some());
        assert!(
            vcx.debug_bounds("install-account").is_none(),
            "Epic store has no multi-owner account list, proving the sheet reset cleanly"
        );
    }
    cx.update_window(handle, |_, window, cx| window.close_dialog(cx))
        .expect("close switched dialog");
    cx.run_until_parked();

    // 3. InstallMode::Modify stays static even when 2+ copies exist.
    cx.update_window(handle, |_, window, cx| {
        crate::open_modify_sheet(epic_id.clone(), window, cx);
    })
    .expect("open modify sheet");
    settle();
    cx.run_until_parked();
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.run_until_parked();
        assert!(
            vcx.debug_bounds("install-store-badge").is_some(),
            "Modify mode must keep the static store badge"
        );
        assert!(
            vcx.debug_bounds("install-store-switcher").is_none(),
            "Modify mode must not show the store switcher"
        );
    }
}
