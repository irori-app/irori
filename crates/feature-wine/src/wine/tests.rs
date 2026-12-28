//! Headless GPUI UI and regression tests for [`WineManagerView`]:
//! 3-tab switching, `PrevTab`/`NextTab` + `ZoneSlot::Content` focus,
//! Settings tab controls, progressive disclosure in Installed, narrow `More`
//! popover bounds, Prefixes `+N` overflow & Trash modal, and Remove/Rollback
//! confirmation dialogs.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AppContext as _, Bounds, Focusable as _, Modifiers, TestAppContext, VisualTestContext,
    WindowBounds, WindowOptions, px, rems, size,
};
use irori_core::{GameId, Runner, WineKind};
use irori_runtime::manager::{Release, ReleaseKind};
use irori_services_prefixes::ManagedPrefixSummary;
use irori_settings_schema::{ProtonCpuLevel, WineInstallation};
use irori_ui::focus_zones::{NextTab, PrevTab};
use irori_ui::{Route, models};

use super::installed::WineOrigin;
use super::prefixes::PrefixState;
use super::sources::source_maintainer;
use super::{SystemState, WineManagerView, WineTab, pinned_games_for_release};
use crate::ui_tests::{setup, write_settings_lock};

fn click(vcx: &mut VisualTestContext, selector: &'static str) {
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is rendered"));
    vcx.simulate_click(bounds.center(), Modifiers::none());
    vcx.run_until_parked();
}

fn click_settled(vcx: &mut VisualTestContext, selector: &'static str) {
    let mut last = None;
    for _ in 0..8 {
        draw(vcx);
        let bounds = vcx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is rendered"));
        if last == Some(bounds) {
            vcx.simulate_click(bounds.center(), Modifiers::none());
            vcx.run_until_parked();
            return;
        }
        last = Some(bounds);
        std::thread::sleep(std::time::Duration::from_millis(35));
    }
    click(vcx, selector);
}

fn draw(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
}

fn wait_for_setting(
    vcx: &mut VisualTestContext,
    check: impl Fn(&irori_settings_schema::AppSettings) -> bool,
) {
    for _ in 0..300 {
        vcx.run_until_parked();
        if vcx.read(|cx| check(&models(cx).settings.read(cx).app)) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        vcx.read(|cx| check(&models(cx).settings.read(cx).app)),
        "setting did not update before timeout"
    );
}

fn fake_managed(version: &str) -> Release {
    Release {
        version: version.into(),
        kind: "GE-Proton".into(),
        install_dir: Some(format!("/tmp/irori-test/{version}")),
        is_installed: Some(true),
        disksize: 900 * 1024 * 1024,
        ..Default::default()
    }
}

fn fake_detected(name: &str, bin: &str) -> WineInstallation {
    WineInstallation {
        name: name.into(),
        bin: bin.into(),
        kind: WineKind::Wine,
        ..Default::default()
    }
}

#[test]
fn wine_tabs_step_forward_and_backward_with_wraparound() {
    assert_eq!(WineTab::Builds.stepped(1), WineTab::Prefixes);
    assert_eq!(WineTab::Prefixes.stepped(1), WineTab::Settings);
    assert_eq!(WineTab::Settings.stepped(1), WineTab::Builds);
    assert_eq!(WineTab::Builds.stepped(-1), WineTab::Settings);
    assert_eq!(WineTab::Settings.stepped(-1), WineTab::Prefixes);
    assert_eq!(WineTab::Prefixes.stepped(-1), WineTab::Builds);
}

#[test]
fn pinned_games_match_release_install_dir_and_all_sources_have_maintainers() {
    for &kind in &ReleaseKind::ALL {
        assert!(
            !source_maintainer(kind).is_empty(),
            "{kind:?} missing maintainer"
        );
    }
    let rel = fake_managed("GE-Proton-latest");
    let mut pinned = HashMap::new();
    pinned.insert(
        "/tmp/irori-test/GE-Proton-latest/proton".to_string(),
        vec![
            (GameId::new(Runner::Gog, "2"), "Elden Ring".into()),
            (GameId::new(Runner::Gog, "1"), "Cyberpunk 2077".into()),
        ],
    );
    pinned.insert(
        "/usr/bin/wine".to_string(),
        vec![(GameId::new(Runner::Gog, "3"), "Hades II".into())],
    );
    let matched = pinned_games_for_release(&rel, &pinned);
    let titles: Vec<&str> = matched.iter().map(|(_, t)| t.as_str()).collect();
    assert_eq!(titles, ["Cyberpunk 2077", "Elden Ring"]);
}

#[gpui_kit::test]
fn narrow_more_sources_popover_folds_secondary_and_stays_in_bounds(cx: &mut TestAppContext) {
    let available = ReleaseKind::available();
    if available.len() <= 5 {
        return;
    }
    setup(cx);
    let options = cx.update(|_| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(820.), px(900.)),
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| WineManagerView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw(&mut vcx);

    // Narrow mode renders a single adaptive CapsuleTabs bar (Installed | Download | Prefixes | Options)
    // and hides the Default strip while viewing Download.
    assert!(vcx.debug_bounds("wine-tab-builds").is_none());
    assert!(vcx.debug_bounds("wine-pane-installed").is_some());
    assert!(vcx.debug_bounds("wine-controls").is_some());

    // NextTab / PrevTab step through all 4 slots cleanly in narrow mode.
    vcx.update(|window, cx| window.focus(&_view.focus_handle(cx), cx));
    draw(&mut vcx);
    vcx.update(|window, cx| window.dispatch_action(Box::new(NextTab), cx));
    draw(&mut vcx);
    assert!(vcx.debug_bounds("wine-catalog-pane").is_some());
    assert!(
        vcx.debug_bounds("wine-controls").is_none(),
        "narrow Download tab hides the Default build bar"
    );
    vcx.update(|window, cx| window.dispatch_action(Box::new(NextTab), cx));
    draw(&mut vcx);
    assert!(vcx.debug_bounds("wine-prefixes-content").is_some());
    vcx.update(|window, cx| window.dispatch_action(Box::new(PrevTab), cx));
    draw(&mut vcx);
    assert!(vcx.debug_bounds("wine-catalog-pane").is_some());

    click(&mut vcx, "wine-more-builds");
    draw(&mut vcx);

    let viewport = vcx
        .debug_bounds("wine-more-builds-viewport")
        .expect("narrow More popover viewport renders");
    let list = vcx
        .debug_bounds("wine-more-builds-list")
        .expect("narrow More popover opens");
    assert!(
        list.left() >= px(0.) && list.right() <= px(820.),
        "narrow More popover must stay inside window bounds: list={list:?}"
    );
    assert!(
        vcx.debug_bounds("more-src-desc-UMU-Proton").is_some(),
        "narrow More popover must fold secondary Proton sources such as UMU-Proton"
    );
    // Every Wine & Legacy source must fit cleanly inside the 900px window without
    // inner max_h clipping off Wine-Kron4ek or Wine-GE below Proton-Sarek.
    for selector in [
        "more-src-desc-Proton-Sarek",
        "more-src-desc-Wine-Kron4ek",
        "more-src-desc-Wine-GE",
    ] {
        let item = vcx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} must render in More popover"));
        assert!(
            item.bottom() <= viewport.bottom() + px(1.),
            "{selector} was clipped below viewport: item={item:?} viewport={viewport:?}"
        );
    }
}

#[gpui_kit::test]
fn wine_settings_tab_persists_controls_and_routes_to_downloads(cx: &mut TestAppContext) {
    setup(cx);
    let _lock = write_settings_lock();
    let options = cx.update(|_| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1280.), px(800.)),
        ))),
        ..Default::default()
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| WineManagerView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw(&mut vcx);

    // WineManagerView registers ZoneSlot::Content so gamepad D-pad Right lands inside it,
    // and PrevTab / NextTab cycle through Installed, Discover, Prefixes and Settings.
    assert!(vcx.update(|w, cx| irori_ui::focus_zones::has_zones(w, cx)));
    vcx.update(|window, cx| window.focus(&view.focus_handle(cx), cx));
    draw(&mut vcx);
    vcx.update(|window, cx| {
        assert!(window.is_action_available(&NextTab, cx));
        window.dispatch_action(Box::new(NextTab), cx);
    });
    draw(&mut vcx);
    if irori_runtime::manager::ReleaseKind::available().is_empty() {
        assert!(vcx.debug_bounds("wine-catalog-pane").is_none());
    } else {
        assert!(vcx.debug_bounds("wine-catalog-pane").is_some());
        vcx.update(|window, cx| window.dispatch_action(Box::new(NextTab), cx));
        draw(&mut vcx);
    }
    assert!(vcx.debug_bounds("wine-prefixes-content").is_some());

    vcx.update(|window, cx| window.dispatch_action(Box::new(NextTab), cx));
    draw(&mut vcx);
    assert!(vcx.debug_bounds("wine-settings-content").is_some());

    vcx.update(|window, cx| {
        view.update(cx, |v, cx| v.set_tab_by_id("settings", window, cx));
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("wine-settings-content").is_some());

    vcx.update(|window, cx| window.dispatch_action(Box::new(PrevTab), cx));
    draw(&mut vcx);
    assert!(vcx.debug_bounds("wine-prefixes-content").is_some());

    // Switch to Settings via CapsuleTabs click.
    click(&mut vcx, "wine-tab-settings");
    draw(&mut vcx);
    assert!(vcx.debug_bounds("wine-settings-content").is_some());

    if cfg!(target_os = "linux") {
        let initial_share =
            vcx.read(|cx| models(cx).settings.read(cx).app.download_proton_to_steam);
        click(&mut vcx, "wine-share-steam");
        wait_for_setting(&mut vcx, |a| a.download_proton_to_steam != initial_share);
        assert_ne!(
            vcx.read(|cx| models(cx).settings.read(cx).app.download_proton_to_steam),
            initial_share
        );

        let initial_valve = vcx.read(|cx| models(cx).settings.read(cx).app.show_valve_proton);
        click(&mut vcx, "wine-show-valve-proton");
        wait_for_setting(&mut vcx, |a| a.show_valve_proton != initial_valve);
        assert_ne!(
            vcx.read(|cx| models(cx).settings.read(cx).app.show_valve_proton),
            initial_valve
        );
    }

    // Typing a folder path and switching tabs without blurring must persist it,
    // and returning to Settings shows the Reset button which clears it.
    assert!(vcx.debug_bounds("wine-folder-compat-reset").is_none());
    vcx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.compat_tools_input.update(cx, |s, cx| {
                s.set_value("/tmp/irori-compat-test", window, cx)
            });
        });
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("wine-folder-compat-reset").is_some());

    click(&mut vcx, "wine-tab-prefixes");
    wait_for_setting(&mut vcx, |a| {
        a.compat_tools_path == "/tmp/irori-compat-test"
    });
    assert_eq!(
        vcx.read(|cx| models(cx).settings.read(cx).app.compat_tools_path.clone()),
        "/tmp/irori-compat-test",
        "typing a folder path and switching tabs must commit the edit"
    );

    click(&mut vcx, "wine-tab-settings");
    draw(&mut vcx);
    click(&mut vcx, "wine-folder-compat-reset");
    wait_for_setting(&mut vcx, |a| a.compat_tools_path.is_empty());
    draw(&mut vcx);
    assert!(vcx.debug_bounds("wine-folder-compat-reset").is_none());

    // Tool updates link navigates to General -> Downloads.
    click(&mut vcx, "wine-open-downloads-settings");
    assert_eq!(
        vcx.read(|cx| irori_ui::nav::navigator(cx).read(cx).current().clone()),
        Route::Settings("general/downloads".into())
    );

    // Restore clean settings for other tests.
    vcx.update(|_, cx| {
        crate::common::backend_op(cx, |b| {
            b.settings.update_app(|s| {
                s.compat_tools_path.clear();
                s.download_proton_to_steam = false;
                s.show_valve_proton = false;
                s.proton_cpu_level = ProtonCpuLevel::Auto;
            });
        });
    });
    wait_for_setting(&mut vcx, |a| {
        a.compat_tools_path.is_empty() && !a.download_proton_to_steam && !a.show_valve_proton
    });
}

#[gpui_kit::test]
fn compact_installed_pane_progressive_disclosure_for_origins_and_search(cx: &mut TestAppContext) {
    setup(cx);
    let options = cx.update(|_| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(620.), px(800.)),
        ))),
        ..Default::default()
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| WineManagerView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw(&mut vcx);

    // 1 bucket (Irori only) + 2 builds (< 6): no origin pills, search icon shown, search box hidden.
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.list_tasks.clear();
            this.system_task = None;
            this.system = Some(SystemState::Loaded {
                managed: vec![fake_managed("GE-Proton10-4"), fake_managed("GE-Proton10-3")],
                detected: Vec::new(),
                all_installs: Vec::new(),
                pinned_games: HashMap::from([(
                    "/tmp/irori-test/GE-Proton10-4/proton".into(),
                    vec![(GameId::new(Runner::Gog, "1"), "Cyberpunk 2077".into())],
                )]),
            });
            cx.notify();
        });
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("wine-pinned-GE-Proton10-4").is_some());
    assert!(vcx.debug_bounds("wine-pinned-GE-Proton10-3").is_none());
    assert!(vcx.debug_bounds("wine-origin-all").is_none());
    assert!(vcx.debug_bounds("toggle-installed-search").is_some());
    assert!(vcx.debug_bounds("wine-installed-search-box").is_none());

    // Clicking search toggle opens and focuses the search box; typing then clicking again closes & clears.
    click(&mut vcx, "toggle-installed-search");
    draw(&mut vcx);
    assert!(vcx.debug_bounds("wine-installed-search-box").is_some());
    assert!(
        vcx.update(|w, cx| view
            .read(cx)
            .installed_search
            .focus_handle(cx)
            .is_focused(w)),
        "opening installed search must focus the input immediately"
    );
    vcx.update(|w, cx| {
        view.update(cx, |this, cx| {
            this.installed_search
                .update(cx, |s, cx| s.set_value("10-4", w, cx));
            // Simulate transitioning from >=6 auto-shown search to <6 while query is active.
            this.installed_search_open = false;
            cx.notify();
        });
    });
    draw(&mut vcx);
    click(&mut vcx, "toggle-installed-search");
    draw(&mut vcx);
    assert!(
        vcx.debug_bounds("wine-installed-search-box").is_none(),
        "clicking search toggle while query is active must close and clear on first click"
    );
    assert!(vcx.read(|cx| view.read(cx).installed_search.read(cx).value().is_empty()));

    // 2 buckets + 6 builds: origin pills appear, search box auto-shows, toggle icon hides.
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.list_tasks.clear();
            this.system_task = None;
            this.system = Some(SystemState::Loaded {
                managed: (1..=5)
                    .map(|i| fake_managed(&format!("GE-Proton10-{i}")))
                    .collect(),
                detected: vec![(
                    WineOrigin::System,
                    vec![fake_detected("System Wine", "/usr/bin/wine")],
                )],
                all_installs: Vec::new(),
                pinned_games: HashMap::new(),
            });
            cx.notify();
        });
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("wine-origin-all").is_some());
    assert!(vcx.debug_bounds("wine-origin-irori").is_some());
    assert!(vcx.debug_bounds("wine-origin-other").is_some());
    assert!(vcx.debug_bounds("toggle-installed-search").is_none());
    assert!(vcx.debug_bounds("wine-installed-search-box").is_some());
}

#[gpui_kit::test]
fn prefixes_overflow_chip_stays_visible_and_modals_open_cleanly(cx: &mut TestAppContext) {
    setup(cx);
    let options = cx.update(|_| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(900.), px(700.)),
        ))),
        ..Default::default()
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| WineManagerView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw(&mut vcx);

    click(&mut vcx, "wine-tab-prefixes");
    draw(&mut vcx);

    vcx.update(|window, cx| {
        let row_height = window.rem_size() * 5.75;
        let list = vec![
            ManagedPrefixSummary {
                id: Some("shared".into()),
                name: "Shared".into(),
                path: PathBuf::from("/tmp/prefixes/shared"),
                is_managed: true,
                is_default: false,
                is_launcher: false,
                wine_name: None,
                arch: Some("win64".into()),
                games: vec![
                    (
                        GameId::new(Runner::Gog, "1"),
                        "The Legend of Heroes: Trails into Reverie - Deluxe Edition".into(),
                    ),
                    (
                        GameId::new(Runner::Gog, "2"),
                        "Another Extremely Long Game Title With Many Words Included".into(),
                    ),
                    (GameId::new(Runner::Gog, "3"), "Hades II".into()),
                    (GameId::new(Runner::Gog, "4"), "Celeste".into()),
                ],
                tools: Vec::new(),
                former: Vec::new(),
                settings_count: 0,
            },
            ManagedPrefixSummary {
                id: None,
                name: "unused-old".into(),
                path: PathBuf::from("/tmp/prefixes/unused-old"),
                is_managed: false,
                is_default: false,
                is_launcher: false,
                wine_name: None,
                arch: None,
                games: Vec::new(),
                tools: Vec::new(),
                former: vec!["Cyberpunk 2077".into()],
                settings_count: 0,
            },
        ];
        view.update(cx, |this, cx| {
            this.prefixes_task = None;
            this.prefixes = Some(PrefixState::Loaded {
                list: Rc::new(list),
                visible: Rc::new(vec![0, 1]),
                sizes: Rc::new(vec![size(px(0.), row_height); 2]),
                row_height,
            });
            cx.notify();
        });
    });
    draw(&mut vcx);

    let overflow_btn = vcx
        .debug_bounds("prefix-games-more-0")
        .expect("+N overflow button must render");
    assert!(
        overflow_btn.right() <= px(900.) && overflow_btn.size.width >= rems(1.5).to_pixels(px(16.)),
        "+N overflow button must remain visible with long game titles: {overflow_btn:?}"
    );

    click(&mut vcx, "prefix-details-0");
    draw(&mut vcx);
    assert_eq!(
        vcx.read(|cx| irori_ui::nav::navigator(cx).read(cx).current().clone()),
        Route::WinePrefix(PathBuf::from("/tmp/prefixes/shared"))
    );
    assert!(vcx.debug_bounds("prefix-trash-0").is_none());

    // Clicking Trash on the unused prefix opens the confirmation dialog.
    click(&mut vcx, "prefix-trash-1");
    draw(&mut vcx);
    assert!(vcx.update(|w, cx| w.has_active_dialog(cx)));
    assert!(vcx.debug_bounds("wine-prefix-trash-confirm").is_some());
    click_settled(&mut vcx, "wine-prefix-trash-cancel");
    draw(&mut vcx);
    assert!(!vcx.update(|w, cx| w.has_active_dialog(cx)));

    // Remove and Rollback modals also open and cancel cleanly.
    vcx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.confirm_remove(fake_managed("GE-Proton10-9"), window, cx);
        });
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("wine-remove-confirm").is_some());
    click_settled(&mut vcx, "wine-remove-cancel");
    draw(&mut vcx);
    assert!(!vcx.update(|w, cx| w.has_active_dialog(cx)));

    vcx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.confirm_rollback(
                "GE-Proton-latest".into(),
                Some("/tmp/irori-test/GE-Proton-latest".into()),
                window,
                cx,
            );
        });
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("wine-rollback-confirm").is_some());
    click_settled(&mut vcx, "wine-rollback-cancel");
    draw(&mut vcx);
    assert!(!vcx.update(|w, cx| w.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn wine_prefixes_and_options_switch_prefix_mode_between_per_game_and_shared(
    cx: &mut TestAppContext,
) {
    setup(cx);
    let _lock = write_settings_lock();
    let options = cx.update(|_| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1280.), px(800.)),
        ))),
        ..Default::default()
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| WineManagerView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|_, cx| {
        crate::common::backend_op(cx, |b| {
            b.settings.update_app(|s| s.game.wine_prefix.clear());
        });
    });
    wait_for_setting(&mut vcx, |a| a.game.wine_prefix.is_empty());
    draw(&mut vcx);

    // Prefixes tab renders full-width Prefix mode bar and wide inline actions.
    click(&mut vcx, "wine-tab-prefixes");
    draw(&mut vcx);
    assert!(vcx.debug_bounds("wine-prefixes-mode-strip").is_some());
    assert!(vcx.debug_bounds("prefixes-mode-per-game").is_some());
    assert!(vcx.debug_bounds("prefixes-mode-shared").is_some());

    vcx.update(|window, cx| {
        let row_height = window.rem_size() * 5.75;
        let list = vec![
            ManagedPrefixSummary {
                id: Some("active".into()),
                name: "active-game".into(),
                path: PathBuf::from("/tmp/prefixes/active-game"),
                is_managed: true,
                is_default: false,
                is_launcher: false,
                wine_name: None,
                arch: Some("win64".into()),
                games: vec![(GameId::new(Runner::Gog, "1"), "Diablo IV".into())],
                tools: Vec::new(),
                former: Vec::new(),
                settings_count: 0,
            },
            ManagedPrefixSummary {
                id: None,
                name: "unused-old".into(),
                path: PathBuf::from("/tmp/prefixes/unused-old"),
                is_managed: false,
                is_default: false,
                is_launcher: false,
                wine_name: None,
                arch: None,
                games: Vec::new(),
                tools: Vec::new(),
                former: vec!["Cyberpunk 2077".into()],
                settings_count: 0,
            },
        ];
        view.update(cx, |this, cx| {
            this.prefixes_task = None;
            this.prefixes = Some(PrefixState::Loaded {
                list: Rc::new(list),
                visible: Rc::new(vec![0, 1]),
                sizes: Rc::new(vec![size(px(0.), row_height); 2]),
                row_height,
            });
            cx.notify();
        });
    });
    draw(&mut vcx);
    assert!(
        vcx.debug_bounds("prefix-default-0").is_some(),
        "active prefix row promotes Set default inline"
    );
    assert!(
        vcx.debug_bounds("prefix-snapshots-0").is_some(),
        "desktop width promotes Snapshots inline on active prefix rows"
    );
    assert!(
        vcx.debug_bounds("prefix-default-1").is_none(),
        "unused prefix row keeps Set default inside overflow menu"
    );
    assert!(vcx.debug_bounds("prefix-trash-1").is_some());

    // Switch to Shared mode from the Prefixes top bar.
    click(&mut vcx, "prefixes-mode-shared");
    wait_for_setting(&mut vcx, |a| !a.game.wine_prefix.trim().is_empty());
    // Clear the top-right confirmation toast and advance the test clock so its close
    // transition finishes before clicking the top-right Options tab.
    vcx.update(|window, cx| window.clear_notifications(cx));
    for _ in 0..4 {
        vcx.executor()
            .advance_clock(std::time::Duration::from_millis(500));
        draw(&mut vcx);
        if vcx.update(|window, cx| window.notifications(cx).is_empty()) {
            break;
        }
    }
    assert!(
        vcx.update(|window, cx| window.notifications(cx).is_empty()),
        "confirmation toast dismissed before clicking Options tab"
    );

    // Options tab shows the Prefixes card with Shared prefix input visible.
    click_settled(&mut vcx, "wine-tab-settings");
    draw(&mut vcx);
    assert!(vcx.debug_bounds("wine-settings-content").is_some());
    assert!(vcx.debug_bounds("wine-options-prefix-mode").is_some());
    assert!(vcx.debug_bounds("wine-options-shared-prefix").is_some());

    // Switching back to Per game hides the Shared prefix input.
    click(&mut vcx, "wine-opt-mode-per-game");
    wait_for_setting(&mut vcx, |a| a.game.wine_prefix.trim().is_empty());
    draw(&mut vcx);
    assert!(vcx.debug_bounds("wine-options-shared-prefix").is_none());
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn wine_manager_highlight_changed_marks_settings_tab_and_resets_rows(cx: &mut TestAppContext) {
    setup(cx);
    let options = cx.update(|_| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1400.), px(800.)),
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| WineManagerView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw(&mut vcx);

    vcx.update(|_, cx| {
        crate::common::backend_op(cx, |b| {
            b.settings.update_app(|s| {
                s.ui.highlight_changed_settings = true;
                s.show_valve_proton = true;
                s.proton_cpu_level = ProtonCpuLevel::V3;
            });
        });
    });
    wait_for_setting(&mut vcx, |a| {
        a.ui.highlight_changed_settings
            && a.show_valve_proton
            && a.proton_cpu_level == ProtonCpuLevel::V3
    });
    draw(&mut vcx);

    assert!(
        vcx.debug_bounds("wine-tab-changed-dot-settings").is_some(),
        "Settings tab must display amber dot when highlight_changed_settings is on"
    );

    click(&mut vcx, "wine-tab-settings");
    draw(&mut vcx);
    assert!(vcx.debug_bounds("reset-wine-show-valve-proton").is_some());
    assert!(vcx.debug_bounds("reset-wine-cpu-level").is_some());

    click(&mut vcx, "reset-wine-show-valve-proton");
    wait_for_setting(&mut vcx, |a| !a.show_valve_proton);
    click(&mut vcx, "reset-wine-cpu-level");
    wait_for_setting(&mut vcx, |a| a.proton_cpu_level == ProtonCpuLevel::Auto);
    draw(&mut vcx);

    assert!(vcx.debug_bounds("reset-wine-show-valve-proton").is_none());
    assert!(vcx.debug_bounds("reset-wine-cpu-level").is_none());
    assert!(vcx.debug_bounds("wine-tab-changed-dot-settings").is_none());

    vcx.update(|_, cx| {
        crate::common::backend_op(cx, |b| {
            b.settings
                .update_app(|s| s.ui.highlight_changed_settings = false);
        });
    });
    wait_for_setting(&mut vcx, |a| !a.ui.highlight_changed_settings);
}

#[gpui_kit::test]
fn desktop_installed_search_and_refresh_are_visible_with_one_build(cx: &mut TestAppContext) {
    setup(cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1100.), px(760.)),
        ))),
        ..Default::default()
    };
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(opts, cx, |w, cx| cx.new(|cx| WineManagerView::new(w, cx)))
            .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.list_tasks.clear();
            this.system_task = None;
            this.split_view = false;
            this.system = Some(SystemState::Loaded {
                managed: Vec::new(),
                detected: vec![(
                    WineOrigin::System,
                    vec![fake_detected("System Wine", "/usr/bin/wine")],
                )],
                all_installs: Vec::new(),
                pinned_games: HashMap::new(),
            });
            cx.notify();
        });
    });
    draw(&mut vcx);
    let search = vcx
        .debug_bounds("wine-installed-search-box")
        .expect("search remains visible");
    let hero = vcx.debug_bounds("wine-controls").expect("version selector");
    let refresh = vcx.debug_bounds("refresh-wine").expect("refresh action");
    assert!(search.top() >= hero.bottom());
    assert!(refresh.top() >= hero.top() && refresh.bottom() <= hero.bottom());
}

#[gpui_kit::test]
fn prefix_detail_view_and_prefix_modals_render_cleanly(cx: &mut TestAppContext) {
    use super::clone_prefix_modal::open_clone_prefix_modal;
    use super::move_prefix_modal::open_move_to_prefix_modal;
    use super::new_prefix_modal::open_new_prefix_modal;
    use super::prefix_detail::PrefixDetailView;
    use gpui_kit::component::Root;
    use irori_services_prefixes::PrefixServiceExt as _;

    setup(cx);
    let tmp = tempfile::tempdir().expect("tempdir");
    let pfx = tmp.path().join("RPGs");
    std::fs::create_dir_all(pfx.join("drive_c")).expect("drive_c");
    std::fs::write(
        pfx.join("system.reg"),
        "WINE REGISTRY Version 2\n#arch=win64\n",
    )
    .expect("system.reg");

    // Register managed prefix metadata and an override via PrefixServiceExt.
    cx.update(|cx| {
        let b = irori_ui::backend(cx);
        let rt = b.runtime();
        b.rename_prefix(&pfx, "RPG Suite").expect("rename prefix");
        rt.block_on(b.update_prefix_settings(&pfx, "useGameMode", Some(serde_json::json!(true))))
            .expect("set prefix setting");
    });

    let options = cx.update(|_| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1280.), px(820.)),
        ))),
        ..Default::default()
    });
    let pfx_for_view = pfx.clone();
    let (handle, detail_view) = cx.update(|cx| {
        let mut inner_out = None;
        let (win, _) = gpui_kit::open_window(options, cx, |window, cx| {
            let view = cx.new(|cx| PrefixDetailView::new(pfx_for_view.clone(), window, cx));
            inner_out = Some(view.clone());
            cx.new(|cx| Root::new(view, window, cx))
        })
        .expect("window opens");
        (win, inner_out.expect("detail view"))
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    for _ in 0..200 {
        draw(&mut vcx);
        if vcx.read(|cx| detail_view.read(cx).detail.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    vcx.read(|cx| {
        let detail = detail_view
            .read(cx)
            .detail
            .as_ref()
            .expect("PrefixDetailView loaded detail");
        assert_eq!(detail.name, "RPG Suite");
        assert!(detail.is_managed);
        assert_eq!(detail.arch.as_deref(), Some("win64"));
        assert!(detail.effective_settings.use_game_mode);
    });

    // Verify New Prefix, Clone Prefix, and Move-to-Prefix modals each open & close cleanly.
    vcx.update(open_new_prefix_modal);
    draw(&mut vcx);
    assert!(vcx.update(|w, cx| w.has_active_dialog(cx)));
    vcx.update(|w, cx| w.close_dialog(cx));
    draw(&mut vcx);

    vcx.update(|window, cx| open_clone_prefix_modal(pfx.clone(), "RPG Suite".into(), window, cx));
    draw(&mut vcx);
    assert!(vcx.update(|w, cx| w.has_active_dialog(cx)));
    vcx.update(|w, cx| w.close_dialog(cx));
    draw(&mut vcx);

    vcx.update(|window, cx| {
        open_move_to_prefix_modal(GameId::new(Runner::Sideload, "skyrim"), window, cx);
    });
    draw(&mut vcx);
    assert!(vcx.update(|w, cx| w.has_active_dialog(cx)));
    vcx.update(|w, cx| w.close_dialog(cx));
    draw(&mut vcx);
}
