use super::super::perf_quick::QuickSetting::*;
use super::*;

#[gpui_kit::test]
fn frame_preview_is_local_and_only_launch_edits_offer_restart(cx: &mut TestAppContext) {
    let TestDrawerHarness { handle, closed, .. } = open_drawer_test(cx);
    let mut visual = gpui_kit::VisualTestContext::from_window(handle.into(), cx);
    handle
        .update(&mut visual, |v, _, cx| {
            v.stack.set_root_tab(DrawerTab::Performance);
            v.stack.push(DrawerPane::FrameGen);
            let settings = v.game_settings.lsfg.clone();
            let cap = v.perf_snapshot(cx).hud_profile.fps_limit;
            assert!(!v.simulate_off);
            v.step_perf_row(&DrawerRow::Quick(Simulate), 1, cx);
            assert!(v.simulate_off);
            assert!(
                v.current_items(cx)
                    .iter()
                    .any(|i| i.row == DrawerRow::Quick(Sample))
            );
            v.step_perf_row(&DrawerRow::Quick(Sample), 1, cx);
            assert_eq!(v.sample_fps, 45);
            v.step_perf_row(&DrawerRow::Quick(Simulate), 1, cx);
            assert_eq!(v.game_settings.lsfg, settings);
            assert_eq!(v.perf_snapshot(cx).hud_profile.fps_limit, cap);
            assert!(!v.restart_needed());
            assert!(
                !v.current_items(cx)
                    .iter()
                    .any(|i| i.row == DrawerRow::FgLsfgMultiplier)
            );

            v.step_perf_row(&DrawerRow::FgMethod, 1, cx);
            assert!(v.game_settings.lsfg.enabled);
            assert!(v.restart_needed());
            v.layers = Some(Default::default());
            assert!(!v.can_restart(), "install before offering restart");
            v.layers = Some(irori_services::frame_gen::FrameGenToolStatus {
                lsfg_vk_installed: true,
                lsfg_dll_found: true,
                ..Default::default()
            });
            let ix = v
                .current_items(cx)
                .iter()
                .position(|i| i.row == DrawerRow::Quick(Sample))
                .unwrap();
            v.stack.set_focused_row(ix);
            assert!(v.navigate_by_key(&gpui_kit::Keystroke::parse("right").unwrap(), cx));
            assert_eq!(v.sample_fps, 60);
            assert_eq!(v.perf_snapshot(cx).hud_profile.fps_limit, cap);
            assert!(
                v.current_items(cx)
                    .iter()
                    .any(|i| i.row == DrawerRow::FgLsfgMultiplier)
            );
            v.step_perf_row(&DrawerRow::Quick(Model), 1, cx);
            assert_eq!(
                v.game_settings.lsfg.normalized_lsfg_model(),
                irori_settings_schema::LSFG_MODEL_4_0
            );
            assert!(
                !v.current_items(cx)
                    .iter()
                    .any(|i| i.row == DrawerRow::Quick(Performance))
            );
            v.step_perf_row(&DrawerRow::Quick(Flow), -1, cx);
            assert_eq!(v.game_settings.lsfg.flow_scale, 95);
            assert!(
                v.current_items(cx)
                    .iter()
                    .any(|i| matches!(i.row, DrawerRow::SaveAndRestart(_)))
            );
            assert!(!closed.get());
            cx.notify();
        })
        .unwrap();
    visual.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(visual.debug_bounds("bp-frame-sample").is_some());
    handle
        .update(&mut visual, |v, _, cx| {
            v.game_settings.lsfg.layer = irori_settings_schema::LAYER_MAKO.into();
            v.step_perf_row(&DrawerRow::Quick(Adaptive), 1, cx);
            assert!(v.game_settings.lsfg.adaptive_mode);
            let rows = v.current_items(cx);
            assert!(rows.iter().any(|i| i.row == DrawerRow::Quick(Target)));
            assert!(!rows.iter().any(|i| i.row == DrawerRow::FgLsfgMultiplier));
            v.game_settings.lsfg.adaptive_target_refresh_rate = true;
            assert!(
                !v.current_items(cx)
                    .iter()
                    .any(|i| i.row == DrawerRow::Quick(Target))
            );
        })
        .unwrap();
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn hud_appearance_edits_keep_the_games_cap_and_do_not_restart(cx: &mut TestAppContext) {
    let TestDrawerHarness { handle, .. } = open_drawer_test(cx);
    let mut visual = gpui_kit::VisualTestContext::from_window(handle.into(), cx);
    handle
        .update(&mut visual, |v, _, cx| {
            v.stack.set_root_tab(DrawerTab::Performance);
            v.stack.push(DrawerPane::HudFps);
            v.game_settings.show_mangohud = true;
            v.mutate_drawer_hud(
                Some(false),
                true,
                |p| {
                    p.background_alpha = 0.5;
                    p.fps_limit = Some(60);
                },
                cx,
            );
            assert!(
                v.current_items(cx)
                    .iter()
                    .any(|i| i.row == DrawerRow::Quick(TextColor))
            );
            let before = v.perf_snapshot(cx).hud_profile;
            v.step_perf_row(&DrawerRow::Quick(Opacity), 1, cx);
            v.step_perf_row(&DrawerRow::Quick(TextColor), 1, cx);
            v.step_perf_row(&DrawerRow::Quick(Graph), 1, cx);
            let after = v.perf_snapshot(cx).hud_profile;
            assert_ne!(after.frame_timing, before.frame_timing);
            assert!((after.background_alpha - 0.6).abs() < 0.001);
            assert_eq!(after.fps_limit, before.fps_limit);
            assert_eq!(after.position, before.position);
            assert_eq!(
                after.palette,
                irori_settings_schema::HudColorPalette::Custom
            );
            assert!(!v.restart_needed());
            cx.notify();
        })
        .unwrap();
    visual.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(visual.debug_bounds("bp-hud-sample").is_some());
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn restart_tracks_effective_settings_and_quick_paths(cx: &mut TestAppContext) {
    let TestDrawerHarness { handle, .. } = open_drawer_test(cx);
    handle
        .update(cx, |v, _, cx| {
            v.stack.set_root_tab(DrawerTab::Performance);
            v.stack.push(DrawerPane::FrameGen);
            v.step_perf_row(&DrawerRow::FgMethod, 1, cx);
            v.step_perf_row(&DrawerRow::FgLsfgMultiplier, 1, cx);
            v.step_perf_row(&DrawerRow::FgMethod, -1, cx);
            assert!(!v.game_settings.lsfg.enabled);
            assert!(
                !v.restart_needed(),
                "disabled generator must clear its pending restart"
            );
            v.step_perf_row(&DrawerRow::FgMethod, 1, cx);
            let saved = v.game_settings.clone();
            v.layers = Some(Default::default());
            assert!(!v.can_restart());
            v.step_perf_row(&DrawerRow::VkBasaltToggle, 1, cx);
            assert!(v.can_restart(), "other pending resources are independent");
            assert_eq!(
                v.restart_reasons(),
                irori_ui::i18n::t("bigpicture.perf.tab.postfx").to_string()
            );
            assert!(
                !v.current_items(cx)
                    .iter()
                    .any(|i| matches!(i.row, DrawerRow::SaveAndRestart(_)))
            );
            v.game_settings = saved;
            assert!(v.restart_needed());
            assert!(!v.can_restart());
            v.launch = std::sync::Arc::new(
                irori_services_media_tuning::performance::LaunchPerformance::from(&v.game_settings),
            );
            assert!(!v.restart_needed());
            let rows = v.perf_root_items();
            assert_eq!(rows.first().map(|r| &r.row), Some(&DrawerRow::OpenHudFps));
            assert_eq!(rows.get(1).map(|r| &r.row), Some(&DrawerRow::OpenFrameGen));
        })
        .unwrap();
}

#[gpui_kit::test]
fn live_hud_can_hide_or_expand_the_example_without_editing_the_session(cx: &mut TestAppContext) {
    let TestDrawerHarness { handle, .. } = open_drawer_test(cx);
    handle
        .update(cx, |v, _, cx| {
            v.live.hud = Some(irori_services::mangohud::MangoState {
                visible: true,
                limits: true,
                fps_limit: Some(45),
            });
            assert!(!v.show_hud_preview());
            v.step_perf_row(&DrawerRow::Quick(Preview), 1, cx);
            assert!(v.show_hud_preview());
            assert!(
                v.live
                    .hud
                    .is_some_and(|s| s.visible && s.fps_limit == Some(45))
            );
            assert!(!v.restart_needed());
        })
        .unwrap();
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn nested_metrics_filter_next_keep_cap_and_restore_parent_focus(cx: &mut TestAppContext) {
    use super::super::studio::{Control as C, Page};
    use irori_ui_dialogs::perf::hud_metrics::Metric;
    let TestDrawerHarness { handle, .. } = open_drawer_test(cx);
    let result = handle.update(cx, |v, _, cx| {
        v.stack.push(DrawerPane::HudFps);
        v.game_settings.show_mangohud = true;
        v.mutate_drawer_hud(
            Some(false),
            true,
            |p| {
                p.fps_limit = Some(60);
                p.apply_preset(irori_settings_schema::HudPreset::BalancedGaming);
                p.cpu_temp = true;
            },
            cx,
        );
        v.game_settings.game_hud.use_next = Some(true);
        let metrics = DrawerRow::Studio(C::Open(Page::Metrics));
        let index = v.current_items(cx).iter().position(|i| i.row == metrics);
        assert!(index.is_some());
        v.stack.set_focused_row(index.unwrap_or_default());
        v.activate_row(metrics, cx);
        assert_eq!(v.stack.current(), DrawerPane::Studio(Page::Metrics));
        v.activate_row(DrawerRow::Studio(C::Open(Page::Band(1))), cx);
        let rows = v.current_items(cx);
        let item = |m| DrawerRow::Studio(C::Sensor(m));
        assert!(rows.iter().any(|i| i.row == item(Metric::CpuTemp)));
        assert!(!rows.iter().any(|i| i.row == item(Metric::CoreLoad)));
        let before = v.perf_snapshot(cx).hud_profile;
        v.activate_row(item(Metric::CpuStats), cx);
        assert_eq!(v.perf_snapshot(cx).hud_profile.cpu_stats, before.cpu_stats);
        v.activate_row(item(Metric::CpuTemp), cx);
        assert!(!v.perf_snapshot(cx).hud_profile.cpu_temp);
        v.activate_row(item(Metric::CpuPower), cx);
        let edited = v.perf_snapshot(cx).hud_profile;
        assert!(!edited.cpu_temp);
        assert_ne!(edited.cpu_power, before.cpu_power);
        v.go_back(cx);
        v.go_back(cx);
        assert_eq!(v.stack.current(), DrawerPane::HudFps);
        assert_eq!(Some(v.stack.focused_row()), index);
        v.step_perf_row(&DrawerRow::Studio(C::Size), 1, cx);
        let after = v.perf_snapshot(cx).hud_profile;
        assert!(after.font_scale > before.font_scale);
        assert_eq!(after.fps_limit, Some(60));
        assert!(!v.restart_needed());
    });
    assert!(result.is_ok());
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn engines_expose_only_applicable_controls_and_preserve_unrelated_values(cx: &mut TestAppContext) {
    use super::super::studio::{Control, Engine as E, Page, quality};
    let TestDrawerHarness { handle, .. } = open_drawer_test(cx);
    let result = handle.update(cx, |v, _, cx| {
        v.stack.push(DrawerPane::FrameGen);
        v.step_perf_row(&DrawerRow::FgMethod, 1, cx);
        v.game_settings.lsfg.flow_scale = 100;
        v.game_settings.lsfg.performance_mode = false;
        v.game_settings.lsfg.multiplier = 4;
        let setting = |e| DrawerRow::Studio(Control::Generation(e));
        v.step_perf_row(&setting(E::Quality), 1, cx);
        assert_eq!(quality(v), Some(1));
        assert_eq!(v.game_settings.lsfg.flow_scale, 75);
        assert_eq!(v.game_settings.lsfg.multiplier, 4);
        v.step_perf_row(&DrawerRow::Quick(Flow), -1, cx);
        assert_eq!(quality(v), None);
        v.activate_row(DrawerRow::Studio(Control::Open(Page::Advanced)), cx);
        assert!(
            v.current_items(cx)
                .iter()
                .any(|i| i.row == setting(E::Space))
        );
        v.step_perf_row(&setting(E::Space), 2, cx);
        assert_eq!(v.game_settings.lsfg.normalized_color_space(), "hdr10");
        assert_eq!(v.game_settings.lsfg.normalized_transfer_function(), "pq");
        v.step_perf_row(&setting(E::Transfer), 1, cx);
        assert_eq!(v.game_settings.lsfg.normalized_transfer_function(), "hlg");
        v.game_settings.lsfg.layer = irori_settings_schema::LAYER_MAKO.into();
        v.game_settings.lsfg.adaptive_mode = true;
        v.game_settings.lsfg.scaling_method.clear();
        let items = v.current_items(cx);
        assert!(items.iter().any(|i| i.row == setting(E::Max)));
        assert!(
            !items
                .iter()
                .any(|i| i.row == setting(E::Factor) || i.row == setting(E::Gpu))
        );
        v.step_perf_row(&setting(E::Scale), 1, cx);
        v.sample.adapters = vec![
            ("pci-1".into(), "GPU A".into()),
            ("pci-2".into(), "GPU B".into()),
        ];
        assert!(
            v.current_items(cx)
                .iter()
                .any(|i| i.row == setting(E::Factor))
        );
        assert!(v.current_items(cx).iter().any(|i| i.row == setting(E::Gpu)));
        v.step_perf_row(&setting(E::Gpu), 1, cx);
        assert_eq!(v.game_settings.lsfg.target_gpu, "pci-1");
        let saved = v.game_settings.lsfg.clone();
        v.game_settings.lsfg.enabled = false;
        v.game_settings.afmf.enabled = true;
        let items = v.current_items(cx);
        assert!(items.iter().any(|i| i.row == setting(E::MinFps)));
        assert!(!items.iter().any(|i| i.row == setting(E::Max)));
        let detect = v.game_settings.afmf.hud_detect;
        v.step_perf_row(&setting(E::Protect), 1, cx);
        assert_ne!(v.game_settings.afmf.hud_detect, detect);
        assert_eq!(v.game_settings.lsfg.target_gpu, saved.target_gpu);
        assert_eq!(v.game_settings.lsfg.multiplier, 4);
    });
    assert!(result.is_ok());
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn saved_editor_pins_reopen_and_go_back_to_menu(cx: &mut TestAppContext) {
    use super::super::favorites::Favorite;
    let TestDrawerHarness { handle, .. } = open_drawer_test(cx);
    let result = handle.update(cx, |v, _, cx| {
        v.favorites = Favorite::from_saved(Some(&["hud-settings".into(), "frame-gen".into()]));
        assert_eq!(v.visible_pins().len(), 2);
        v.on_gamepad_input(GamepadInput::Down, cx);
        for pane in [DrawerPane::HudFps, DrawerPane::FrameGen] {
            if pane == DrawerPane::FrameGen {
                v.on_gamepad_input(GamepadInput::Right, cx);
            }
            v.on_gamepad_input(GamepadInput::Confirm, cx);
            assert_eq!(v.stack.current(), pane);
            v.go_back(cx);
            assert_eq!(v.stack.current(), DrawerPane::Root(DrawerTab::Menu));
        }
    });
    assert!(result.is_ok());
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn thresholds_are_ordered_and_color_reset_keeps_the_games_cap(cx: &mut TestAppContext) {
    use super::super::studio::Control as C;
    let TestDrawerHarness { handle, .. } = open_drawer_test(cx);
    let result = handle.update(cx, |v, _, cx| {
        v.mutate_drawer_hud(
            Some(false),
            true,
            |p| {
                p.fps_limit = Some(90);
                p.fps_color_change = true;
                p.set_fps_color_thresholds(997, 998);
            },
            cx,
        );
        for key in [C::Low, C::High] {
            v.step_perf_row(&DrawerRow::Studio(key), 1, cx);
        }
        let profile = v.perf_snapshot(cx).hud_profile;
        assert_eq!((profile.fps_color_low, profile.fps_color_high), (997, 999));
        v.activate_row(DrawerRow::Studio(C::Defaults), cx);
        let reset = v.perf_snapshot(cx).hud_profile;
        assert_eq!(reset.fps_limit, Some(90));
        assert_eq!(
            reset.effective_fps_color_thresholds(),
            irori_settings_schema::MangoHudProfile::default().effective_fps_color_thresholds()
        );
    });
    assert!(result.is_ok());
}
