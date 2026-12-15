mod games_capture;
mod wizard_test;

use std::sync::OnceLock;

use gpui_kit::{
    AnyWindowHandle, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext,
    Window, WindowOptions, div, px,
};
use irori_core::Paths;
use irori_services::Backend;
use irori_ui::Route;
use irori_ui::focus_zones::{NextTab, PrevTab};
use irori_ui::nav;

use super::*;

pub(super) fn test_backend() -> Backend {
    static ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&root));
        root
    });
    Backend::start_for_tests(|_, _| Vec::new()).expect("backend")
}

pub(super) struct PanelHost {
    pub(super) panel: Entity<ButtonMapPanel>,
    pub(super) outside: FocusHandle,
    pub(super) back_count: usize,
    pub(super) confirm_count: usize,
    pub(super) page_count: usize,
    pub(super) tab_nav_count: usize,
    pub(super) escape_count: usize,
}

impl PanelHost {
    fn new(mode: PanelMode, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let panel = cx.new(|cx| match mode {
            PanelMode::Overview => ButtonMapPanel::new_overview(window, cx),
            PanelMode::Games => ButtonMapPanel::new_games(window, cx),
            PanelMode::Test => ButtonMapPanel::new_test(window, cx),
        });
        let outside = cx.focus_handle().tab_stop(true);
        Self {
            panel,
            outside,
            back_count: 0,
            confirm_count: 0,
            page_count: 0,
            tab_nav_count: 0,
            escape_count: 0,
        }
    }
}

impl Render for PanelHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(960.0))
            .h(px(720.0))
            .on_action(cx.listener(|this, _: &gamepad::Back, _, _| {
                this.back_count += 1;
            }))
            .on_action(cx.listener(|this, _: &gamepad::Confirm, _, _| {
                this.confirm_count += 1;
            }))
            .on_action(cx.listener(|this, _: &gamepad::PrevPage, _, _| {
                this.page_count += 1;
            }))
            .on_action(cx.listener(|this, _: &gamepad::NextPage, _, _| {
                this.page_count += 1;
            }))
            .on_action(cx.listener(|this, _: &PrevTab, _, _| {
                this.tab_nav_count += 1;
            }))
            .on_action(cx.listener(|this, _: &NextTab, _, _| {
                this.tab_nav_count += 1;
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, _| {
                if event.keystroke.key.eq_ignore_ascii_case("escape") {
                    this.escape_count += 1;
                }
            }))
            .child(
                div()
                    .id("outside-focus-target")
                    .track_focus(&self.outside)
                    .child("Outside"),
            )
            .child(self.panel.clone())
    }
}

pub(super) fn open_host_in(
    mode: PanelMode,
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<PanelHost>) {
    cx.executor().allow_parking();
    let backend = test_backend();
    backend.settings.update_app(|s| {
        s.disable_controller = false;
        s.controller = Default::default();
        s.overlay = Default::default();
    });
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::init(cx);
        nav::navigate(Route::Settings("controller".into()), cx);
    });
    let (handle, host) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| PanelHost::new(mode, window, cx))
        })
        .expect("open window")
    });
    cx.update_window(handle, |_, window, cx| {
        window.activate_window();
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.run_until_parked();
    (handle, host)
}

pub(super) fn open_host(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<PanelHost>) {
    open_host_in(PanelMode::Overview, cx)
}

#[test]
fn games_and_test_light_all_17_calibration_buttons() {
    let parts = game_and_test_lit_parts();
    assert_eq!(parts.len(), CALIBRATION_ORDER.len());
    for btn in CALIBRATION_ORDER {
        assert!(parts.contains(&Part::Button(btn)));
    }
}

#[test]
fn every_live_controller_and_overlay_key_is_translated() {
    crate::i18n::register();
    for key in [
        "settings.controller_map.scope_games",
        "settings.controller_map.scope_calibrate",
        "settings.controller_map.games.active_remaps",
        "settings.controller_map.games.no_remaps_hint",
        "settings.controller_map.games.steam_title",
        "settings.controller_map.games.steam_copy",
        "settings.controller_map.games.steam_copied",
        "settings.controller_map.games.reset",
        "settings.controller_map.games.enable",
        "settings.controller_map.games.disabled_note",
        "settings.controller_map.games.per_game_hint",
        "settings.controller_map.games.profile_label",
        "settings.controller_map.games.profile_default",
        "settings.controller_map.games.profile_new",
        "settings.controller_map.games.profile_delete_confirm",
        "settings.controller_map.games.profile_delete_in_use_one",
        "settings.controller_map.games.profile_delete_in_use_other",
        "settings.controller_map.cal.left_trigger",
        "settings.controller_map.cal.right_trigger",
        "settings.controller_map.cal.rumble_title",
        "settings.controller_map.cal.rumble_heavy",
        "settings.controller_map.cal.rumble_light",
        "settings.controller_map.cal.rumble_both",
        "settings.controller_map.cal.polling_idle",
        "settings.controller_map.cal.reset_test",
        "settings.controller_map.cal.buttons_tested",
        "settings.field.controller_profile.label",
        "settings.field.controller_profile.help",
        "settings.field.controller_profile.follow_global",
        "settings.field.controller_profile.off",
        "settings.subtab.controller.overview",
        "settings.subtab.controller.in_game_remaps",
        "settings.subtab.controller.test",
        "settings.subtab.controller.overlay",
        "settings.controller_map.overview.no_controller_title",
        "settings.controller_map.overview.icons_short",
        "settings.controller_map.overview.custom_confirm",
        "settings.controller_map.overview.fixed_tag",
        "settings.controller_map.overview.test_rumble",
        "settings.controller_map.overview.remapping_short",
        "settings.controller_map.overview.connected_hint",
        "settings.controller_map.overview.click_to_remap_hint",
        "settings.controller_map.job.confirm_tip",
        "settings.controller_map.job.prev_collection",
        "settings.controller_map.job.next_collection",
        "settings.controller_map.overview.action_screenshot",
        "settings.controller_map.overview.action_replay",
        "settings.controller_map.overview.action_moment",
        "settings.controller_map.overview.action_volume",
        "settings.controller_map.overview.in_steps_of",
        "settings.overlay.shortcuts_title",
        "settings.field.overlay_level_notice.label",
    ] {
        assert_ne!(t(key).as_ref(), key, "{key}");
    }
    assert_eq!(
        t("settings.controller_map.confirm.auto").as_ref(),
        "Automatic"
    );
    assert_eq!(
        t("settings.field.overlay_level_notice.label").as_ref(),
        "Volume indicator"
    );
    assert_eq!(
        t("settings.controller_map.overview.in_steps_of").as_ref(),
        "Step"
    );
    assert!(
        !t("settings.field.panel_controllers.tip")
            .to_ascii_lowercase()
            .contains("refresh"),
        "panel_controllers.tip should not mention outdated manual refresh"
    );
    assert!(
        !t("settings.controller_map.overview.click_to_remap_hint").contains("Hover"),
        "overview footer hint should not carry hover-instruction prose"
    );
    assert!(
        !t("settings.controller_map.remapping_prompt").contains("on the right"),
        "remapping_prompt should point to the dock below"
    );
    assert!(
        !t("settings.field.overlay_level_notice.help").contains("Guide + Up or Down"),
        "level notice tooltip should not hardcode Guide + Up or Down"
    );
    let linux_hint = super::games::games_enable_hint(true, false);
    let win_hint = super::games::games_enable_hint(true, true);
    assert!(
        !linux_hint.contains("XInput"),
        "Linux hint must not carry Windows XInput caveat: {linux_hint}"
    );
    assert!(
        win_hint.contains("SDL_GAMECONTROLLERCONFIG") && win_hint.contains("XInput"),
        "Windows hint must explain SDL_GAMECONTROLLERCONFIG / XInput limitation: {win_hint}"
    );
}

#[gpui_kit::test]
fn overview_renders_nav_contexts_without_hijacking_prev_next_tab(cx: &mut TestAppContext) {
    let (handle, host) = open_host(cx);
    let panel = cx.read(|cx| host.read(cx).panel.clone());

    // Starts in Overview without hijacking button capture.
    cx.read(|cx| {
        let p = panel.read(cx);
        assert_eq!(p.mode, PanelMode::Overview);
        assert!(!gamepad::is_capturing(cx));
    });

    // Verify top card status text lays out horizontally without vertical 1-char collapse.
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    let status_bounds = vcx
        .debug_bounds("overview-status-text")
        .expect("overview status text bounds");
    assert!(
        status_bounds.size.width >= px(160.0),
        "overview status text collapsed horizontally: {status_bounds:?}"
    );
    assert!(
        status_bounds.size.height <= px(72.0),
        "overview status text wrapped vertically: {status_bounds:?}"
    );
    // Overview renders the single direct-manipulation stage with clickable cards
    // (including fixed LT/RT collection triggers) and no redundant bottom table.
    assert!(vcx.debug_bounds("overview-stage-card").is_some());
    assert!(vcx.debug_bounds("overview-stage-footer").is_some());
    assert!(
        vcx.debug_bounds("overview-nav-card-prev-collection")
            .is_some()
    );
    assert!(
        vcx.debug_bounds("overview-nav-card-next-collection")
            .is_some()
    );
    assert!(vcx.debug_bounds("overview-nav-card-confirm").is_some());
    assert!(vcx.debug_bounds("overview-nav-card-menu").is_some());
    assert!(vcx.debug_bounds("overview-nav-row-0").is_none());

    // Entering inline remap mode shows the picker dock; assigning a button saves
    // the override, closes the dock, and surfaces the conditional Reset button.
    vcx.update(|window, cx| {
        panel.update(cx, |p, cx| {
            p.start_editing_nav(GamepadInput::Alt, window, cx)
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(vcx.debug_bounds("overview-remap-dock").is_some());
    assert!(vcx.debug_bounds("overview-nav-pick-west").is_some());
    assert!(vcx.debug_bounds("overview-nav-reset").is_none());
    vcx.update(|window, cx| {
        panel.update(cx, |p, cx| {
            p.assign_nav_and_stop(
                GamepadInput::Alt,
                PadButton::North,
                ControllerKind::Xbox,
                window,
                cx,
            )
        });
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(vcx.debug_bounds("overview-remap-dock").is_none());
    assert!(vcx.debug_bounds("overview-nav-reset").is_some());
    vcx.update(|_, cx| {
        let next = ButtonMap::reset(&ButtonMapPanel::prefs(cx));
        ButtonMapPanel::save(next, cx);
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(vcx.debug_bounds("overview-nav-reset").is_none());

    // Focus the panel and dispatch PrevTab / NextTab: Overview MUST NOT swallow
    // them (they bubble to the host's sub-tab bar cleanly).
    vcx.update(|window, cx| {
        let focus = panel.read(cx).focus_handle(cx);
        focus.focus(window, cx);
        window.dispatch_action(Box::new(NextTab), cx);
        window.dispatch_action(Box::new(PrevTab), cx);
    });
    vcx.run_until_parked();
    vcx.read(|cx| {
        assert_eq!(
            host.read(cx).tab_nav_count,
            2,
            "PrevTab/NextTab must reach the enclosing sub-tab bar"
        );
    });
}

#[gpui_kit::test]
fn overlay_panel_renders_shortcuts_table_and_updates_chords(cx: &mut TestAppContext) {
    use irori_core::settings::{OverlayChordAction, VolumeChordMode};

    cx.executor().allow_parking();
    let b = test_backend();
    b.settings.update_app(|s| s.overlay = Default::default());
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(b, cx);
        crate::init(cx);
    });
    let (handle, panel) = cx.update(|cx| {
        let opts = WindowOptions {
            window_bounds: Some(gpui_kit::WindowBounds::Windowed(
                gpui_kit::Bounds::centered(None, gpui_kit::size(px(1440.0), px(900.0)), cx),
            )),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(opts, cx, |_, cx| cx.new(crate::overlay::OverlayPanel::new))
            .expect("open overlay window")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| {
        window.activate_window();
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(vcx.debug_bounds("overlay-big-picture-card").is_some());
    assert!(vcx.debug_bounds("overlay-open-with").is_some());
    assert!(vcx.debug_bounds("overlay-row-switch").is_some());
    assert!(vcx.debug_bounds("overlay-chord-screenshot").is_some());
    assert!(vcx.debug_bounds("overlay-chord-moment").is_some());
    assert!(vcx.debug_bounds("overlay-chord-volume").is_some());
    assert!(vcx.debug_bounds("overlay-vol-step-5").is_some());
    assert!(vcx.debug_bounds("overlay-vol-indicator").is_some());
    let row_shot = vcx
        .debug_bounds("overlay-row-screenshot")
        .expect("screenshot row");
    let row_moment = vcx.debug_bounds("overlay-row-moment").expect("moment row");
    let row_volume = vcx.debug_bounds("overlay-row-volume").expect("volume row");
    assert!(
        row_shot.top() < row_moment.top() && row_moment.top() < row_volume.top(),
        "In-game shortcuts order: {row_shot:?}, {row_moment:?}, {row_volume:?}"
    );
    if cfg!(target_os = "linux") {
        assert!(vcx.debug_bounds("overlay-chord-clip").is_some());
        let row_replay = vcx.debug_bounds("overlay-row-replay").expect("replay row");
        assert!(
            row_volume.top() < row_replay.top(),
            "Save replay must be the last row in In-game shortcuts: {row_volume:?}, {row_replay:?}"
        );
    } else {
        assert!(vcx.debug_bounds("overlay-row-replay").is_none());
    }

    // Moving smoothly across adjacent rows and over child chord buttons must
    // highlight the active shortcut on the controller preview without race-clearing.
    let chord_vol = vcx
        .debug_bounds("overlay-chord-volume")
        .expect("volume chord button");
    for (pt, expected) in [
        (row_shot.center(), Some("screenshot")),
        (row_moment.center(), Some("moment")),
        (chord_vol.center(), Some("volume")),
    ] {
        vcx.update(|window, cx| {
            window.simulate_mouse_move(pt, cx);
        });
        vcx.read(|cx| {
            assert_eq!(
                panel.read(cx).hovered_row_id(),
                expected,
                "hovering {expected:?} at {pt:?} should highlight that row on the controller preview"
            );
        });
    }

    vcx.update(|_, cx| {
        backend(cx).settings.update_app(|s| {
            s.overlay.enabled = true;
            s.overlay.volume_step = 10;
            s.overlay
                .set_chord_button(OverlayChordAction::Screenshot, Some("left_shoulder"));
            s.overlay
                .set_volume_chord_mode(Some(VolumeChordMode::DPadHorizontal));
        });
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.read(|cx| {
        let overlay = &models(cx).settings.read(cx).app.overlay;
        assert!(overlay.enabled);
        assert_eq!(overlay.volume_step, 10);
        assert_eq!(
            overlay.chord_button(OverlayChordAction::Screenshot),
            Some("left_shoulder")
        );
        assert_eq!(
            overlay.volume_chord_mode(),
            Some(VolumeChordMode::DPadHorizontal)
        );
    });
}

#[gpui_kit::test]
fn overlay_panel_narrow_viewport_fits_without_overflow(cx: &mut TestAppContext) {
    use gpui_kit::{WindowBounds, size};

    cx.executor().allow_parking();
    let b = test_backend();
    b.settings.update_app(|s| s.overlay = Default::default());
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(b, cx);
        crate::init(cx);
    });
    let (handle, _panel) = cx.update(|cx| {
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds::centered(
                None,
                size(px(800.0), px(540.0)),
                cx,
            ))),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(opts, cx, |_, cx| {
            let overlay = cx.new(crate::overlay::OverlayPanel::new);
            cx.new(|_| NarrowOverlayHost(overlay))
        })
        .expect("open narrow overlay window")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| {
        window.activate_window();
        window.refresh();
        let _ = window.draw(cx);
    });

    let table = vcx
        .debug_bounds("overlay-shortcuts-table")
        .expect("overlay shortcuts table bounds");
    let mut selectors = vec![
        "overlay-open-with",
        "overlay-chord-screenshot",
        "overlay-chord-moment",
        "overlay-chord-volume",
        "overlay-vol-step-10",
        "overlay-vol-indicator",
    ];
    if cfg!(target_os = "linux") {
        selectors.push("overlay-chord-clip");
    }
    for selector in selectors {
        let bounds = vcx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing bounds for {selector}"));
        assert!(
            bounds.right() <= table.right() + px(1.0),
            "{selector} ({bounds:?}) overflowed narrow shortcuts table ({table:?})"
        );
    }
    if let Some(setup) = vcx.debug_bounds("overlay-linux-kb-setup") {
        assert!(
            setup.right() <= table.right() + px(1.0),
            "linux setup button ({setup:?}) overflowed narrow shortcuts table ({table:?})"
        );
    }
}

struct NarrowOverlayHost(Entity<crate::overlay::OverlayPanel>);

impl Render for NarrowOverlayHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(720.0)).p_4().child(self.0.clone())
    }
}

#[gpui_kit::test]
fn test_subtab_stacks_controller_strip_full_width_on_wide_viewport(cx: &mut TestAppContext) {
    use gpui_kit::{WindowBounds, size};

    cx.executor().allow_parking();
    let b = test_backend();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(b, cx);
        crate::init(cx);
    });
    let (handle, view) = cx.update(|cx| {
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds::centered(
                None,
                size(px(1600.0), px(900.0)),
                cx,
            ))),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(opts, cx, |window, cx| {
            cx.new(|cx| crate::view::SettingsView::new("gamepad".into(), window, cx))
        })
        .expect("open wide controller window")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| v.set_subtab_for_test("test", window, cx));
        window.activate_window();
        window.refresh();
        let _ = window.draw(cx);
    });
    let strip = vcx
        .debug_bounds("row-panel.controllers")
        .expect("connected controllers strip bounds on Test");
    let tester = vcx
        .debug_bounds("row-panel.controller-test")
        .expect("live tester bounds on Test");
    assert!(
        strip.bottom() <= tester.top() + px(1.0),
        "connected controllers strip ({strip:?}) must sit above live tester ({tester:?}), not on a side rail"
    );
    assert!(
        (strip.size.width - tester.size.width).abs() <= px(4.0),
        "connected controllers strip ({strip:?}) must match full tester width ({tester:?})"
    );
}

#[test]
fn arrange_pill_tops_never_overlaps_even_with_seven_pills() {
    for (avail_w, vis_h) in [(54.0, 48.0), (88.0, 67.5), (120.0, 90.0)] {
        let metrics = overview::StageMetrics::compute(avail_w, vis_h);
        for count in [5usize, 6, 7] {
            let stage_h = overview::stage_height_for_pills(metrics, count);
            let min_y = metrics.svg_y + 0.15;
            let max_y = stage_h - 0.15;
            let desired = vec![min_y + 1.0; count];
            let tops = overview::arrange_pill_tops(&desired, metrics.pill_h, min_y, max_y);
            assert_eq!(tops.len(), count);
            for (ix, &top) in tops.iter().enumerate() {
                assert!(
                    top >= min_y - 1e-4,
                    "pill {ix} escaped top bound ({top} < {min_y})"
                );
                assert!(
                    top + metrics.pill_h <= max_y + 1e-4,
                    "pill {ix} escaped bottom bound ({} > {max_y})",
                    top + metrics.pill_h
                );
            }
            for pair in tops.windows(2) {
                assert!(
                    pair[1] - pair[0] >= metrics.pill_h - 1e-3,
                    "pills overlapped for count={count}: {tops:?}"
                );
            }
        }
    }
}

#[test]
fn confirm_picker_syncs_with_custom_diagram_remaps() {
    use irori_core::controller_prefs::{ConfirmButton, ControllerPrefs};

    let base = ControllerPrefs::default();
    let base_map = ButtonMap::from_prefs(&base);
    assert!(!overview::is_custom_confirm(
        &base,
        &base_map,
        ControllerKind::Xbox
    ));

    // Remapping Confirm to West diverges from the Auto (South/East) preset.
    let custom = ButtonMap::assigning(
        &base,
        GamepadInput::Confirm,
        PadButton::West,
        ControllerKind::Xbox,
    )
    .expect("rebind Confirm to West");
    let custom_map = ButtonMap::from_prefs(&custom);
    assert!(overview::is_custom_confirm(
        &custom,
        &custom_map,
        ControllerKind::Xbox
    ));

    // Choosing South in the top Confirm picker restores South/East and prunes stale overrides.
    let restored =
        overview::apply_confirm_choice(&custom, ConfirmButton::South, ControllerKind::Xbox);
    let restored_map = ButtonMap::from_prefs(&restored);
    assert_eq!(restored.confirm_button, ConfirmButton::South);
    assert_eq!(
        restored_map.button_for(GamepadInput::Confirm, ControllerKind::Xbox),
        Some(PadButton::South)
    );
    assert_eq!(
        restored_map.button_for(GamepadInput::Back, ControllerKind::Xbox),
        Some(PadButton::East)
    );
    assert!(restored.buttons.is_empty());
    assert!(!overview::is_custom_confirm(
        &restored,
        &restored_map,
        ControllerKind::Xbox
    ));

    // Swapping Confirm to East via diagram while ConfirmButton::Auto is active also
    // marks the top picker as Custom, and selecting ConfirmButton::East reconciles cleanly.
    let swapped = ButtonMap::assigning(
        &base,
        GamepadInput::Confirm,
        PadButton::East,
        ControllerKind::Xbox,
    )
    .expect("swap Confirm to East");
    let swapped_map = ButtonMap::from_prefs(&swapped);
    assert!(overview::is_custom_confirm(
        &swapped,
        &swapped_map,
        ControllerKind::Xbox
    ));
    let east_preset =
        overview::apply_confirm_choice(&swapped, ConfirmButton::East, ControllerKind::Xbox);
    let east_map = ButtonMap::from_prefs(&east_preset);
    assert_eq!(east_preset.confirm_button, ConfirmButton::East);
    assert_eq!(
        east_map.button_for(GamepadInput::Confirm, ControllerKind::Xbox),
        Some(PadButton::East)
    );
    assert_eq!(
        east_map.button_for(GamepadInput::Back, ControllerKind::Xbox),
        Some(PadButton::South)
    );
    assert!(
        east_preset.buttons.is_empty()
            && !overview::is_custom_confirm(&east_preset, &east_map, ControllerKind::Xbox)
    );
}

#[gpui_kit::test]
fn overview_stage_fits_within_card_on_small_and_medium_viewports(cx: &mut TestAppContext) {
    use gpui_kit::{WindowBounds, size};

    cx.executor().allow_parking();
    for (win_w, win_h) in [(960.0_f32, 680.0_f32), (1280.0_f32, 800.0_f32)] {
        let b = test_backend();
        cx.update(|cx| {
            gpui_kit::init(cx);
            irori_ui::init(b, cx);
            crate::init(cx);
        });
        let (handle, _view) = cx.update(|cx| {
            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds::centered(
                    None,
                    size(px(win_w), px(win_h)),
                    cx,
                ))),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(opts, cx, |window, cx| {
                cx.new(|cx| crate::view::SettingsView::new("gamepad".into(), window, cx))
            })
            .expect("open controller window")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|window, cx| {
            window.activate_window();
            window.refresh();
            let _ = window.draw(cx);
        });
        let card = vcx
            .debug_bounds("overview-stage-card")
            .expect("overview stage card bounds");
        for id in [
            "overview-nav-card-prev-collection",
            "overview-nav-card-next-collection",
            "overview-nav-card-confirm",
            "overview-nav-card-menu",
        ] {
            let b = vcx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("{id} missing at {win_w}x{win_h}"));
            assert!(
                b.left() >= card.left() - px(1.0) && b.right() <= card.right() + px(1.0),
                "{id} ({b:?}) clipped outside stage card ({card:?}) at {win_w}x{win_h}"
            );
        }
    }
}
