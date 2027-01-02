use gpui_kit::{AppContext as _, Entity, TestAppContext, WindowOptions};
use irori_core::{GameId, Paths, Runner};
use irori_services::Backend;
use irori_settings_schema::{
    FpsLimitMethod, GameHudMode, GlobalHudMode, HudBackend, HudColorPalette, HudPreset,
    MetalHudAlignment,
};

use super::{HudPanel, HudPanelScope};

fn test_backend() -> Backend {
    static ROOT: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        let root = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&root));
        root
    });
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend");
    backend
        .settings
        .update_app(|a| *a = irori_settings_schema::AppSettings::default());
    backend
}

fn open_hud(
    cx: &mut TestAppContext,
    scope: HudPanelScope,
    backend_override: Option<HudBackend>,
) -> (gpui_kit::AnyWindowHandle, Entity<HudPanel>) {
    cx.executor().allow_parking();
    let backend = test_backend();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::init(cx);
    });
    let opened = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| HudPanel::new(scope, backend_override, window, cx))
        })
        .expect("open hud window")
    });
    cx.run_until_parked();
    opened
}

#[gpui_kit::test]
fn mangohud_global_and_metal_panels_render_without_panicking(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, panel) = open_hud(cx, HudPanelScope::Global, Some(HudBackend::MangoHud));
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.set_global_mode(GlobalHudMode::IroriProfile, window, cx);
            p.edit_mangohud(window, cx, |m| {
                m.palette = HudColorPalette::Custom;
                m.apply_preset(HudPreset::FullDiagnostics);
            });
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();

    let (m_handle, m_panel) = open_hud(cx, HudPanelScope::Global, Some(HudBackend::MetalHud));
    cx.update_window(m_handle, |_, window, cx| {
        m_panel.update(cx, |p, cx| {
            p.set_global_mode(GlobalHudMode::IroriProfile, window, cx);
            p.edit_metal(cx, |m| m.alignment = MetalHudAlignment::BottomLeft);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn legacy_toggle_shows_on_and_off_clears_it(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, panel) = open_hud(cx, HudPanelScope::Global, Some(HudBackend::MangoHud));
    cx.update_window(handle, |_, window, cx| {
        irori_ui::backend(cx).settings.update_app(|a| {
            a.hud.mode = GlobalHudMode::Off;
            a.game.show_mangohud = true;
        });
        panel.update(cx, |p, cx| {
            p.reload_from_settings(window, cx);
            assert!(p.global_on(), "legacy showMangohud counts as On");
            assert!(p.is_editing_profile());
            p.set_global_mode(GlobalHudMode::Off, window, cx);
            assert!(!p.global_on());
        });
        assert!(!irori_ui::backend(cx).settings.app().game.show_mangohud);
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn per_game_custom_clones_global_and_shows_opengl_compat_for_native_and_wine_only(
    cx: &mut TestAppContext,
) {
    let _guard = crate::lock_test_settings();
    let native_id = GameId::new(Runner::Sideload, "hud-native-test");
    let (handle, panel) = open_hud(
        cx,
        HudPanelScope::PerGame {
            id: native_id.clone(),
            is_native_linux: true,
            is_steam: false,
        },
        Some(HudBackend::MangoHud),
    );
    cx.update_window(handle, |_, window, cx| {
        irori_ui::backend(cx).settings.update_app(|a| {
            a.hud.mode = GlobalHudMode::IroriProfile;
            a.hud.mangohud.fps_limit = Some(90);
        });
        panel.update(cx, |p, cx| {
            p.reload_from_settings(window, cx);
            assert!(p.show_opengl_compat());
            p.set_game_mode(GameHudMode::Custom, window, cx);
            assert_eq!(p.active_mangohud().fps_limit, Some(90));
            assert!(p.active_mangohud().uses_opengl_wrapper());
        });
        let _ = window.draw(cx);
    })
    .unwrap();

    let wine_id = GameId::new(Runner::Sideload, "hud-wine-test");
    let (w_handle, w_panel) = open_hud(
        cx,
        HudPanelScope::PerGame {
            id: wine_id,
            is_native_linux: false,
            is_steam: false,
        },
        Some(HudBackend::MangoHud),
    );
    cx.update_window(w_handle, |_, window, cx| {
        w_panel.update(cx, |p, _| {
            assert!(
                p.show_opengl_compat(),
                "Wine/Proton games show OpenGL compatibility controls for Windows OpenGL titles"
            );
        });
        let _ = window.draw(cx);
    })
    .unwrap();

    let steam_id = GameId::new(Runner::Steam, "620");
    let (s_handle, s_panel) = open_hud(
        cx,
        HudPanelScope::PerGame {
            id: steam_id,
            is_native_linux: true,
            is_steam: true,
        },
        Some(HudBackend::MangoHud),
    );
    cx.update_window(s_handle, |_, window, cx| {
        s_panel.update(cx, |p, _| {
            assert!(
                !p.show_opengl_compat(),
                "Steam games must never show LD_PRELOAD wrapper controls"
            );
        });
        let _ = window.draw(cx);
    })
    .unwrap();

    let launcher_id = GameId::new(Runner::Launchers, "battlenet:fenris");
    let (l_handle, l_panel) = open_hud(
        cx,
        HudPanelScope::PerGame {
            id: launcher_id,
            is_native_linux: false,
            is_steam: false,
        },
        Some(HudBackend::MangoHud),
    );
    cx.update_window(l_handle, |_, window, cx| {
        l_panel.update(cx, |p, _| {
            assert!(
                !p.show_opengl_compat(),
                "Third-party launchers use env-only HUD injection without LD_PRELOAD wrapping"
            );
        });
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn scope_notice_only_shows_for_third_party_launchers(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (g_handle, g_panel) = open_hud(cx, HudPanelScope::Global, Some(HudBackend::MangoHud));
    cx.update_window(g_handle, |_, window, cx| {
        g_panel.update(cx, |p, _| {
            assert!(
                p.scope_notice().is_none(),
                "Global scope must not duplicate Steam guidance with an extra alert banner"
            );
        });
        let _ = window.draw(cx);
    })
    .unwrap();

    let (l_handle, l_panel) = open_hud(
        cx,
        HudPanelScope::PerGame {
            id: GameId::new(Runner::Launchers, "battlenet:fenris"),
            is_native_linux: false,
            is_steam: false,
        },
        Some(HudBackend::MangoHud),
    );
    cx.update_window(l_handle, |_, window, cx| {
        l_panel.update(cx, |p, _| {
            assert_eq!(
                p.scope_notice().map(|(id, _)| id),
                Some("hud-launcher-restart-notice")
            );
        });
        let _ = window.draw(cx);
    })
    .unwrap();

    for (id, is_steam) in [
        (GameId::new(Runner::Gog, "1207658924"), false),
        (GameId::new(Runner::Steam, "620"), true),
    ] {
        let (h, p) = open_hud(
            cx,
            HudPanelScope::PerGame {
                id,
                is_native_linux: false,
                is_steam,
            },
            Some(HudBackend::MangoHud),
        );
        cx.update_window(h, |_, window, cx| {
            p.update(cx, |panel, _| {
                assert!(panel.scope_notice().is_none());
            });
            let _ = window.draw(cx);
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn global_steam_snippet_tracks_global_mode(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, panel) = open_hud(cx, HudPanelScope::Global, Some(HudBackend::MangoHud));
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.set_global_mode(GlobalHudMode::Off, window, cx);
            assert!(p.display.steam_snippet.is_none());

            p.set_global_mode(GlobalHudMode::IroriProfile, window, cx);
            p.env.mangohud_bin_path = Some(std::path::PathBuf::from("/usr/bin/mangohud"));
            p.rebuild_display(cx);
            let snippet = p
                .display
                .steam_snippet
                .as_deref()
                .expect("global MangoHud On provides a Steam launch options snippet");
            assert!(snippet.contains("MANGOHUD_CONFIGFILE="));
            assert!(snippet.contains("global.conf"));
            assert!(snippet.contains("MANGOHUD_PRESETSFILE="));
            assert!(snippet.contains("global_presets.conf"));
            assert!(snippet.ends_with("mangohud --dlsym %command%"));

            p.env.mangohud_bin_path = None;
            p.rebuild_display(cx);
            let fallback = p
                .display
                .steam_snippet
                .as_deref()
                .expect("global MangoHud On falls back to MANGOHUD=1 without wrapper binary");
            assert!(fallback.contains("MANGOHUD=1 MANGOHUD_CONFIGFILE="));
            assert!(fallback.contains("global.conf"));
            assert!(fallback.contains("MANGOHUD_PRESETSFILE="));
            assert!(fallback.contains("global_presets.conf"));
            assert!(fallback.ends_with("%command%"));
        });
        let _ = window.draw(cx);
    })
    .unwrap();

    let (m_handle, m_panel) = open_hud(cx, HudPanelScope::Global, Some(HudBackend::MetalHud));
    cx.update_window(m_handle, |_, window, cx| {
        m_panel.update(cx, |p, cx| {
            p.set_global_mode(GlobalHudMode::Off, window, cx);
            assert!(p.display.steam_snippet.is_none());

            p.set_global_mode(GlobalHudMode::IroriProfile, window, cx);
            let snippet = p
                .display
                .steam_snippet
                .as_deref()
                .expect("global Metal HUD On provides a Steam launch options snippet");
            assert!(snippet.contains("MTL_HUD_ENABLED=1 MTL_HUD_ALIGNMENT="));
            assert!(snippet.ends_with("%command%"));
        });
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn steam_hud_bar_renders_for_global_and_opens_guide_dialog(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let steam_id = GameId::new(Runner::Steam, "620");
    let (handle, panel) = open_hud(
        cx,
        HudPanelScope::PerGame {
            id: steam_id,
            is_native_linux: false,
            is_steam: true,
        },
        Some(HudBackend::MangoHud),
    );
    cx.update_window(handle, |_, window, cx| {
        irori_ui::backend(cx).settings.update_app(|a| {
            a.hud.mode = GlobalHudMode::IroriProfile;
        });
        panel.update(cx, |p, cx| {
            p.reload_from_settings(window, cx);
            assert!(p.display.steam_snippet.is_some());
            assert!(
                p.render_steam_launch_bar(cx).is_none(),
                "Per-game Steam options live in the Game Settings header and Launch panel"
            );
        });
        window.refresh();
        let _ = window.draw(cx);

        let snippet = panel
            .read(cx)
            .display
            .steam_snippet
            .clone()
            .expect("Steam snippet present");
        let weak = panel.downgrade();
        let on_copy = std::rc::Rc::new(move |cx: &mut gpui_kit::App| {
            let _ = weak.update(cx, |this, cx| this.sync_live_mangohud_config(cx));
        });
        irori_ui_dialogs::perf::open_steam_launch_guide_dialog(
            Some(on_copy),
            snippet,
            Some("Portal 2".into()),
            "Copy launch options".into(),
            "Copied".into(),
            window,
            cx,
        );
        window.refresh();
        let _ = window.draw(cx);

        panel.update(cx, |p, cx| {
            p.set_game_mode(GameHudMode::Disabled, window, cx);
            assert_eq!(
                p.display.steam_snippet.as_deref(),
                Some("DISABLE_MANGOHUD=1 MANGOHUD=0 %command%")
            );
        });
        window.refresh();
        let _ = window.draw(cx);

        irori_ui::backend(cx).settings.update_app(|a| {
            a.hud.mode = GlobalHudMode::Off;
            a.game.show_mangohud = false;
        });
        panel.update(cx, |p, cx| {
            p.set_game_mode(GameHudMode::InheritGlobal, window, cx);
            p.reload_from_settings(window, cx);
            assert!(p.display.steam_snippet.is_none());
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn layout_tab_renders_both_shortcuts_and_persists_toggle_preset(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, panel) = open_hud(cx, HudPanelScope::Global, Some(HudBackend::MangoHud));
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.set_global_mode(GlobalHudMode::IroriProfile, window, cx);
            p.active_tab = super::HudTab::Layout;
            assert_eq!(
                p.shortcut.read(cx).combo().as_ref(),
                irori_settings_schema::hud::DEFAULT_TOGGLE_HUD
            );
            assert_eq!(
                p.preset_shortcut.read(cx).combo().as_ref(),
                irori_settings_schema::hud::DEFAULT_TOGGLE_PRESET
            );
            p.edit_mangohud(window, cx, |m| {
                m.toggle_preset = "Shift_L+F9".into();
            });
            assert_eq!(p.preset_shortcut.read(cx).combo().as_ref(), "Shift_L+F9");
        });
        assert_eq!(
            irori_ui::backend(cx)
                .settings
                .app()
                .hud
                .mangohud
                .toggle_preset,
            "Shift_L+F9"
        );
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn per_game_custom_horizontal_saves_globally_and_orientation_preserves_both_slots(
    cx: &mut TestAppContext,
) {
    let _guard = crate::lock_test_settings();
    let game_a = GameId::new(Runner::Gog, "hud-global-custom-a");
    let (a_handle, a_panel) = open_hud(
        cx,
        HudPanelScope::PerGame {
            id: game_a,
            is_native_linux: false,
            is_steam: false,
        },
        Some(HudBackend::MangoHud),
    );
    cx.update_window(a_handle, |_, window, cx| {
        a_panel.update(cx, |p, cx| {
            p.set_game_mode(GameHudMode::Custom, window, cx);
            // Customize vertical Custom slot first.
            p.edit_mangohud(window, cx, |m| {
                m.apply_preset(HudPreset::BalancedGaming);
                m.gpu_fan = true;
                m.mark_custom();
            });
            assert_eq!(p.active_mangohud().preset, HudPreset::Custom);

            // Switch to HorizontalCompact and customize it -> CustomHorizontal.
            p.edit_mangohud(window, cx, |m| {
                m.apply_preset(HudPreset::HorizontalCompact);
                m.cpu_power = true;
                m.mark_custom();
            });
            assert_eq!(p.active_mangohud().preset, HudPreset::CustomHorizontal);

            // Toggling orientation via Layout switches slots without clobbering either.
            p.edit_mangohud(window, cx, |m| {
                m.set_orientation(irori_settings_schema::HudOrientation::Vertical);
            });
            assert_eq!(p.active_mangohud().preset, HudPreset::Custom);
            assert!(p.active_mangohud().gpu_fan);
            assert!(!p.active_mangohud().cpu_power);

            p.edit_mangohud(window, cx, |m| {
                m.set_orientation(irori_settings_schema::HudOrientation::Horizontal);
            });
            assert_eq!(p.active_mangohud().preset, HudPreset::CustomHorizontal);
            assert!(p.active_mangohud().cpu_power);
        });
        let saved_app = irori_ui::backend(cx).settings.app().hud.clone();
        assert!(saved_app.custom_preset.as_ref().is_some_and(
            |s| s.gpu_fan && s.orientation == irori_settings_schema::HudOrientation::Vertical
        ));
        assert!(
            saved_app
                .custom_horizontal_preset
                .as_ref()
                .is_some_and(|s| {
                    s.cpu_power
                        && s.orientation == irori_settings_schema::HudOrientation::Horizontal
                })
        );
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();

    // Opening the Global panel in the same session immediately sees both
    // globally saved custom slots.
    let (g_handle, g_panel) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                HudPanel::new(
                    HudPanelScope::Global,
                    Some(HudBackend::MangoHud),
                    window,
                    cx,
                )
            })
        })
        .expect("open global hud window")
    });
    cx.run_until_parked();
    cx.update_window(g_handle, |_, window, cx| {
        g_panel.update(cx, |p, cx| {
            p.set_global_mode(GlobalHudMode::IroriProfile, window, cx);
            p.edit_mangohud(window, cx, |m| m.apply_preset(HudPreset::CustomHorizontal));
            assert!(p.active_mangohud().cpu_power);
            assert_eq!(
                p.active_mangohud().orientation,
                irori_settings_schema::HudOrientation::Horizontal
            );
            p.edit_mangohud(window, cx, |m| m.apply_preset(HudPreset::Custom));
            assert!(p.active_mangohud().gpu_fan);
            assert_eq!(
                p.active_mangohud().orientation,
                irori_settings_schema::HudOrientation::Vertical
            );
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();

    // Another game with its own custom mode also inherits both shared custom slots.
    let game_b = GameId::new(Runner::Gog, "hud-global-custom-b");
    let (b_handle, b_panel) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                HudPanel::new(
                    HudPanelScope::PerGame {
                        id: game_b,
                        is_native_linux: false,
                        is_steam: false,
                    },
                    Some(HudBackend::MangoHud),
                    window,
                    cx,
                )
            })
        })
        .expect("open second game hud window")
    });
    cx.run_until_parked();
    cx.update_window(b_handle, |_, window, cx| {
        b_panel.update(cx, |p, cx| {
            p.set_game_mode(GameHudMode::Custom, window, cx);
            p.edit_mangohud(window, cx, |m| m.apply_preset(HudPreset::CustomHorizontal));
            assert!(p.active_mangohud().cpu_power);
            assert!(p.active_mangohud().has_custom_preset());
            assert!(p.active_mangohud().has_custom_horizontal_preset());
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn appearance_custom_palette_opens_color_wheel_and_updates_slot(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, panel) = open_hud(cx, HudPanelScope::Global, Some(HudBackend::MangoHud));
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.set_global_mode(GlobalHudMode::IroriProfile, window, cx);
            p.active_tab = super::HudTab::Appearance;
            p.edit_mangohud(window, cx, |m| {
                m.palette = HudColorPalette::Custom;
            });
            p.on_color_popover_change(super::ColorSlot::Gpu, true, window, cx);
            assert_eq!(p.open_color_slot, Some(super::ColorSlot::Gpu));
            p.edit_mangohud_color(super::ColorSlot::Gpu, "FF3366".into(), true, window, cx);
            assert_eq!(p.active_mangohud().custom_colors.gpu_color, "FF3366");
            assert_eq!(
                p.color_inputs[super::ColorSlot::Gpu as usize]
                    .read(cx)
                    .value()
                    .as_ref(),
                "FF3366"
            );
        });
        window.refresh();
        let _ = window.draw(cx);

        assert_eq!(
            irori_ui::backend(cx)
                .settings
                .app()
                .hud
                .mangohud
                .custom_colors
                .gpu_color,
            "FF3366"
        );

        panel.update(cx, |p, cx| {
            p.reset_custom_colors(window, cx);
            assert_eq!(
                p.active_mangohud().custom_colors,
                irori_settings_schema::ThemeHudColors::default()
            );
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn pinned_preview_scenes_cycle_stepper_and_shortcut_conflict_render_cleanly(
    cx: &mut TestAppContext,
) {
    let _guard = crate::lock_test_settings();
    cx.executor().allow_parking();
    let backend = test_backend();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::init(cx);
    });
    let (handle, panel) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                HudPanel::new(
                    HudPanelScope::Global,
                    Some(HudBackend::MangoHud),
                    window,
                    cx,
                )
                .with_pinned_preview(true)
            })
        })
        .expect("open pinned hud window")
    });
    cx.run_until_parked();

    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.set_global_mode(GlobalHudMode::IroriProfile, window, cx);
            p.preview.update(cx, |prev, cx| {
                prev.set_scene(crate::hud::preview::PreviewScene::Bright, cx);
                prev.step_cycle(1, cx);
                prev.set_scene(crate::hud::preview::PreviewScene::Mixed, cx);
            });
            // Trigger shortcut conflict detection and low-contrast detection.
            p.active_tab = super::HudTab::Layout;
            assert!(!p.has_shortcut_conflict());
            p.edit_mangohud(window, cx, |m| {
                m.position = irori_settings_schema::HudPosition::BottomRight;
                m.fps_limit = Some(120);
                m.toggle_preset = m.toggle_hud.clone();
            });
            assert!(p.has_shortcut_conflict());
        });
        window.refresh();
        let _ = window.draw(cx);

        panel.update(cx, |p, cx| {
            p.active_tab = super::HudTab::Appearance;
            p.edit_mangohud(window, cx, |m| {
                m.palette = HudColorPalette::Custom;
                m.custom_colors.background_color = "111111".into();
                m.custom_colors.text_color = "222222".into();
            });
            assert!(p.display.low_contrast_notice.is_some());
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn frame_pacing_can_be_changed_and_persisted_while_fps_limit_is_off(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, panel) = open_hud(cx, HudPanelScope::Global, Some(HudBackend::MangoHud));
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.set_global_mode(GlobalHudMode::IroriProfile, window, cx);
            p.edit_mangohud(window, cx, |m| {
                m.fps_limit = None;
                m.fps_limit_method = FpsLimitMethod::Early;
            });
            assert_eq!(p.active_mangohud().fps_limit, None);
            assert_eq!(p.active_mangohud().fps_limit_method, FpsLimitMethod::Early);
        });
        let saved = irori_ui::backend(cx).settings.app().hud.mangohud.clone();
        assert_eq!(saved.fps_limit, None);
        assert_eq!(saved.fps_limit_method, FpsLimitMethod::Early);
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn fps_color_thresholds_and_layout_reset_render_and_isolate_per_game(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, panel) = open_hud(cx, HudPanelScope::Global, Some(HudBackend::MangoHud));
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.set_global_mode(GlobalHudMode::IroriProfile, window, cx);
            p.active_tab = super::HudTab::Appearance;
            p.edit_mangohud(window, cx, |m| {
                m.fps_color_change = true;
                m.set_fps_color_thresholds(60, 120);
            });
            assert_eq!(p.fps_threshold_low_input.read(cx).value().as_ref(), "60");
            assert_eq!(p.fps_threshold_high_input.read(cx).value().as_ref(), "120");
            assert!(p.display.fps_threshold_summary.contains("61-120"));

            // Layout tab reset restores sliders and spacing toggles.
            p.active_tab = super::HudTab::Layout;
            p.edit_mangohud(window, cx, |m| {
                m.font_scale = 1.4;
                m.round_corners = 16;
                m.background_alpha = 0.8;
                m.alpha = 0.7;
                m.hud_compact = true;
                m.hud_no_margin = true;
            });
            p.reset_layout_defaults(window, cx);
            let m = p.active_mangohud();
            assert!((m.font_scale - 1.0).abs() < 0.01);
            assert_eq!(m.round_corners, 8);
            assert!((m.background_alpha - 0.5).abs() < 0.01);
            assert!((m.alpha - 1.0).abs() < 0.01);
            assert!(!m.hud_compact);
            assert!(!m.hud_no_margin);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();

    // Per-game Custom starts from global 60/120 and isolates edits.
    let game_id = GameId::new(Runner::Gog, "hud-fps-threshold-game");
    let (g_handle, g_panel) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                HudPanel::new(
                    HudPanelScope::PerGame {
                        id: game_id,
                        is_native_linux: false,
                        is_steam: false,
                    },
                    Some(HudBackend::MangoHud),
                    window,
                    cx,
                )
            })
        })
        .expect("open per-game hud window")
    });
    cx.run_until_parked();
    cx.update_window(g_handle, |_, window, cx| {
        g_panel.update(cx, |p, cx| {
            p.set_game_mode(GameHudMode::Custom, window, cx);
            assert_eq!(
                p.active_mangohud().effective_fps_color_thresholds(),
                (60, 120)
            );
            p.edit_mangohud(window, cx, |m| {
                m.set_fps_color_thresholds(45, 90);
            });
            assert_eq!(
                p.active_mangohud().effective_fps_color_thresholds(),
                (45, 90)
            );
        });
        assert_eq!(
            irori_ui::backend(cx)
                .settings
                .app()
                .hud
                .mangohud
                .effective_fps_color_thresholds(),
            (60, 120)
        );
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn per_game_inherit_global_renders_expanded_and_auto_switches_to_custom_on_edit(
    cx: &mut TestAppContext,
) {
    let _guard = crate::lock_test_settings();
    let game_id = GameId::new(Runner::Gog, "hud-inherit-expand-test");
    let (handle, panel) = open_hud(
        cx,
        HudPanelScope::PerGame {
            id: game_id.clone(),
            is_native_linux: false,
            is_steam: false,
        },
        Some(HudBackend::MangoHud),
    );
    cx.update_window(handle, |_, window, cx| {
        irori_ui::backend(cx).settings.update_app(|a| {
            a.hud.mode = GlobalHudMode::IroriProfile;
            a.hud.mangohud.fps_limit = Some(90);
            a.hud.mangohud.gpu_temp = true;
        });
        panel.update(cx, |p, cx| {
            p.reload_from_settings(window, cx);
            assert_eq!(p.game.mode, GameHudMode::InheritGlobal);
            assert!(
                p.is_editing_profile(),
                "Per-game InheritGlobal renders the full Split Studio instead of collapsing"
            );
            assert_eq!(p.active_mangohud().fps_limit, Some(90));

            // Programmatic sync_controls must never promote InheritGlobal to Custom.
            p.sync_controls(window, cx);
            assert_eq!(p.game.mode, GameHudMode::InheritGlobal);

            // Even if an earlier Custom profile existed, InheritGlobal reads live global values.
            let mut stale = p.global.mangohud.clone();
            stale.fps_limit = Some(30);
            p.game.custom_mangohud = Some(stale);
            assert_eq!(p.active_mangohud().fps_limit, Some(90));
        });
        window.refresh();
        let _ = window.draw(cx);

        // First intentional edit promotes InheritGlobal -> Custom cloning fresh global defaults.
        panel.update(cx, |p, cx| {
            p.edit_mangohud(window, cx, |m| {
                m.fps_limit = Some(120);
            });
            assert_eq!(p.game.mode, GameHudMode::Custom);
            assert_eq!(p.active_mangohud().fps_limit, Some(120));
            assert!(p.active_mangohud().gpu_temp);
        });
        assert_eq!(
            irori_ui::backend(cx).settings.game(&game_id).game_hud.mode,
            GameHudMode::Custom
        );

        // Explicit Disabled collapses the studio.
        panel.update(cx, |p, cx| {
            p.set_game_mode(GameHudMode::Disabled, window, cx);
            assert!(!p.is_editing_profile());
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn mangohud_user_config_hides_editor_and_renders_global_and_per_game(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, panel) = open_hud(cx, HudPanelScope::Global, Some(HudBackend::MangoHud));
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.set_global_mode(GlobalHudMode::MangoHudUserConfig, window, cx);
            assert_eq!(p.effective_global_mode(), GlobalHudMode::MangoHudUserConfig);
            assert!(p.global_on());
            assert!(
                !p.is_editing_profile(),
                "MangoHudUserConfig hides the Irori layout editor"
            );
            assert!(
                p.display.user_config_note.contains("MangoHud"),
                "expected config path note, got: {}",
                p.display.user_config_note
            );
            let snippet = p
                .display
                .steam_snippet
                .as_deref()
                .expect("expected Steam launch snippet for MangoHudUserConfig");
            assert!(
                !snippet.contains("MANGOHUD_CONFIGFILE"),
                "unexpected MANGOHUD_CONFIGFILE in snippet: {snippet}"
            );
            assert!(
                !snippet.contains("MANGOHUD_PRESETSFILE"),
                "unexpected MANGOHUD_PRESETSFILE in snippet: {snippet}"
            );
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();

    // Per-game InheritGlobal under MangoHudUserConfig collapses the editor until Custom is chosen.
    let game_id = GameId::new(Runner::Steam, "559");
    let (g_handle, g_panel) = open_hud(
        cx,
        HudPanelScope::PerGame {
            id: game_id,
            is_native_linux: true,
            is_steam: true,
        },
        Some(HudBackend::MangoHud),
    );
    cx.update_window(g_handle, |_, window, cx| {
        irori_ui::backend(cx).settings.update_app(|a| {
            a.hud.mode = GlobalHudMode::MangoHudUserConfig;
        });
        g_panel.update(cx, |p, cx| {
            p.reload_from_settings(window, cx);
            assert_eq!(p.game.mode, GameHudMode::InheritGlobal);
            assert!(!p.is_editing_profile());
            assert!(
                p.display.inherit_summary.contains("Your system"),
                "inherit summary: {}",
                p.display.inherit_summary
            );

            p.set_game_mode(GameHudMode::Custom, window, cx);
            assert!(p.is_editing_profile());
            assert!(!p.using_user_config());

            p.set_game_mode(GameHudMode::Disabled, window, cx);
            assert!(!p.is_editing_profile());
            assert!(!p.using_user_config());
        });
        // Per-game MangoHudUserConfig works independently even when global is IroriProfile.
        irori_ui::backend(cx).settings.update_app(|a| {
            a.hud.mode = GlobalHudMode::IroriProfile;
        });
        g_panel.update(cx, |p, cx| {
            p.reload_from_settings(window, cx);
            p.set_game_mode(GameHudMode::MangoHudUserConfig, window, cx);
            assert_eq!(p.game.mode, GameHudMode::MangoHudUserConfig);
            assert!(!p.is_editing_profile());
            assert!(p.using_user_config());
            let snippet = p
                .display
                .steam_snippet
                .as_deref()
                .expect("expected Steam snippet for per-game MangoHudUserConfig");
            assert!(
                !snippet.contains("MANGOHUD_CONFIGFILE"),
                "unexpected MANGOHUD_CONFIGFILE in per-game snippet: {snippet}"
            );
            p.set_game_mode(GameHudMode::Disabled, window, cx);
            assert_eq!(p.game.last_mode, GameHudMode::MangoHudUserConfig);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();

    // MetalHud treats MangoHudUserConfig as Off and renders cleanly.
    let (m_handle, m_panel) = open_hud(cx, HudPanelScope::Global, Some(HudBackend::MetalHud));
    cx.update_window(m_handle, |_, window, cx| {
        irori_ui::backend(cx).settings.update_app(|a| {
            a.hud.mode = GlobalHudMode::MangoHudUserConfig;
        });
        m_panel.update(cx, |p, cx| {
            p.reload_from_settings(window, cx);
            assert_eq!(p.effective_global_mode(), GlobalHudMode::Off);
            assert!(!p.is_editing_profile());
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn three_shortcut_conflict_checks_csv_logging_when_enabled(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, panel) = open_hud(cx, HudPanelScope::Global, Some(HudBackend::MangoHud));
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.set_global_mode(GlobalHudMode::IroriProfile, window, cx);
            p.active_tab = super::HudTab::Layout;
            assert!(!p.has_shortcut_conflict());

            // Colliding logging shortcut does not warn while CSV logging is disabled.
            p.edit_mangohud(window, cx, |m| {
                m.benchmark_logging = false;
                m.toggle_logging = m.toggle_hud.clone();
            });
            assert!(!p.has_shortcut_conflict());

            // Enabling CSV logging detects collision against toggle_hud and toggle_preset.
            p.edit_mangohud(window, cx, |m| {
                m.benchmark_logging = true;
            });
            assert!(p.has_shortcut_conflict());

            p.edit_mangohud(window, cx, |m| {
                m.toggle_logging = m.toggle_preset.clone();
            });
            assert!(p.has_shortcut_conflict());

            p.edit_mangohud(window, cx, |m| {
                m.toggle_logging = "Shift_L+F2".into();
            });
            assert!(!p.has_shortcut_conflict());
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn rtss_panel_renders_unified_status_card_across_all_states(cx: &mut TestAppContext) {
    use irori_services_media_tuning::rtss::shared_memory::RtssAccessState;
    use irori_services_media_tuning::rtss::{RtssState, RtssStatusSnapshot};
    use std::path::PathBuf;

    let _guard = crate::lock_test_settings();
    let (handle, panel) = open_hud(cx, HudPanelScope::Global, Some(HudBackend::Rtss));
    let ext_dir = PathBuf::from(r"C:\Program Files (x86)\RivaTuner Statistics Server");

    let states = [
        RtssStatusSnapshot::from_probes(
            None,
            String::new(),
            RtssAccessState::NotRunning,
            None,
            false,
            false,
            false,
        ),
        RtssStatusSnapshot::from_probes(
            Some(ext_dir.clone()),
            String::new(),
            RtssAccessState::NotRunning,
            None,
            false,
            false,
            false,
        ),
        RtssStatusSnapshot::from_probes(
            Some(ext_dir.clone()),
            String::new(),
            RtssAccessState::Connected,
            Some(false),
            false,
            false,
            false,
        ),
        RtssStatusSnapshot::from_probes(
            Some(ext_dir.clone()),
            String::new(),
            RtssAccessState::ElevationBlocked,
            Some(true),
            false,
            false,
            false,
        ),
        RtssStatusSnapshot::from_probes(
            Some(ext_dir.clone()),
            String::new(),
            RtssAccessState::Connected,
            Some(true),
            true,
            false,
            false,
        ),
        RtssStatusSnapshot::from_probes(
            Some(ext_dir),
            String::new(),
            RtssAccessState::Connected,
            Some(false),
            true,
            false,
            false,
        ),
    ];

    cx.update_window(handle, |_, window, cx| {
        for snap in &states {
            let desc = super::rtss_card::describe_rtss_card(snap);
            assert!(!desc.title.is_empty());
            assert!(!desc.desc.is_empty());
            assert!(!desc.badge.is_empty());
            match snap.state {
                RtssState::NotInstalled => {
                    assert!(desc.show_install_rtss);
                    assert!(!desc.show_open_rtss);
                }
                RtssState::InstalledNotRunning => {
                    assert!(!desc.show_install_rtss);
                    assert!(desc.show_open_rtss);
                    assert!(desc.open_is_primary);
                }
                RtssState::RunningStandard => {
                    assert!(!desc.show_install_rtss);
                    assert!(desc.show_open_rtss);
                    assert!(!desc.open_is_primary);
                }
                RtssState::RunningElevated | RtssState::ElevationMismatchForGame => {
                    assert!(!desc.show_install_rtss);
                    assert!(desc.show_open_rtss);
                }
            }
            panel.update(cx, |p, cx| {
                p.set_rtss_status_for_test(snap.clone(), cx);
                p.set_global_mode(GlobalHudMode::Off, window, cx);
                assert!(!p.is_editing_profile());
                assert!(p.display.steam_snippet.is_none());
            });
            window.refresh();
            let _ = window.draw(cx);

            panel.update(cx, |p, cx| {
                p.set_global_mode(GlobalHudMode::MangoHudUserConfig, window, cx);
                assert!(!p.is_editing_profile());
                assert!(p.using_user_config());
                assert!(p.display.user_config_note.contains("RTSS"));
            });
            window.refresh();
            let _ = window.draw(cx);

            panel.update(cx, |p, cx| {
                p.set_global_mode(GlobalHudMode::IroriProfile, window, cx);
                assert!(p.is_editing_profile());
                assert!(!p.using_user_config());
                // Legacy "rtss" tab id falls back cleanly to Metrics (no managed RTSS tab).
                p.set_tab_by_id("rtss", cx);
                assert_eq!(p.active_tab, super::HudTab::Metrics);
            });
            window.refresh();
            let _ = window.draw(cx);
        }
    })
    .unwrap();

    // Per-game scope also renders the unified status card cleanly.
    let (g_handle, g_panel) = open_hud(
        cx,
        HudPanelScope::PerGame {
            id: irori_core::GameId::new(irori_core::Runner::Steam, "rtss-game"),
            is_native_linux: false,
            is_steam: true,
        },
        Some(HudBackend::Rtss),
    );
    cx.update_window(g_handle, |_, window, cx| {
        g_panel.update(cx, |p, cx| {
            p.set_rtss_status_for_test(states[5].clone(), cx);
            p.set_game_mode(GameHudMode::MangoHudUserConfig, window, cx);
            assert!(p.using_user_config());
            assert!(!p.is_editing_profile());
            assert!(p.display.user_config_note.contains("RTSS"));
            p.set_game_mode(GameHudMode::Custom, window, cx);
            assert!(!p.using_user_config());
            assert!(p.is_editing_profile());
            p.set_tab_by_id("rtss", cx);
            assert_eq!(p.active_tab, super::HudTab::Metrics);
            assert!(p.display.steam_snippet.is_none());
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}
#[cfg(target_os = "linux")]
mod legacy_dxvk {
    use super::*;
    use gpui_kit::{AnyElement, App, IntoElement as _, Subscription, Window, div};
    use irori_ui::hooks::tuning::{AppCallback, FrameRateHost};
    struct TestHost;
    impl FrameRateHost for TestHost {
        fn gamescope(&self, _: &App) -> bool {
            false
        }
        fn cap(&self, _: &App) -> Option<u32> {
            None
        }
        fn render(&self, _: &mut Window, _: &mut App) -> AnyElement {
            div().into_any_element()
        }
        fn open_gamescope(&self, _: &mut App) {}
        fn observe(&self, _: AppCallback, _: &mut App) -> Option<Subscription> {
            None
        }
    }
    fn check(scope: HudPanelScope, show: bool, cx: &mut TestAppContext) {
        let _guard = crate::lock_test_settings();
        let (w, panel) = open_hud(cx, scope, Some(HudBackend::MangoHud));
        cx.update(|cx| {
            panel.update(cx, |p, cx| {
                p.studio_options = true;
                p.bind_frame_rate(std::rc::Rc::new(TestHost), cx);
            })
        });
        let mut v = gpui_kit::VisualTestContext::from_window(w, cx);
        v.run_until_parked();
        assert!(v.debug_bounds("hud-studio-stage").is_some());
        assert_eq!(v.debug_bounds("hud-dxvk-fps").is_some(), show);
    }
    #[gpui_kit::test]
    fn global_counter(cx: &mut TestAppContext) {
        check(HudPanelScope::Global, true, cx)
    }
    #[gpui_kit::test]
    fn wine_counter(cx: &mut TestAppContext) {
        check(
            HudPanelScope::PerGame {
                id: GameId::new(Runner::Sideload, "win"),
                is_native_linux: false,
                is_steam: false,
            },
            true,
            cx,
        )
    }
    #[gpui_kit::test]
    fn native_hidden(cx: &mut TestAppContext) {
        check(
            HudPanelScope::PerGame {
                id: GameId::new(Runner::Sideload, "native"),
                is_native_linux: true,
                is_steam: false,
            },
            false,
            cx,
        )
    }
    #[gpui_kit::test]
    fn steam_hidden(cx: &mut TestAppContext) {
        check(
            HudPanelScope::PerGame {
                id: GameId::new(Runner::Steam, "200"),
                is_native_linux: false,
                is_steam: true,
            },
            false,
            cx,
        )
    }
}

#[gpui_kit::test]
fn dxvk_counter_can_override_inherited_on_and_restore_without_changing_mangohud(
    cx: &mut TestAppContext,
) {
    let _guard = crate::lock_test_settings();
    let id = GameId::new(Runner::Sideload, "counter");
    let (_, panel) = open_hud(
        cx,
        HudPanelScope::PerGame {
            id: id.clone(),
            is_native_linux: false,
            is_steam: false,
        },
        Some(HudBackend::MangoHud),
    );
    cx.update(|cx| {
        panel.update(cx, |p, cx| {
            let b = irori_ui::backend(cx);
            b.settings.update_app(|app| app.game.show_fps = true);
            p.write_dxvk_counter(Some(false), cx);
            assert!(!b.settings.game(&id).show_fps);
            assert!(b.settings.app().game.show_fps);
            assert_eq!(b.settings.overrides(&id).0.len(), 1);
            p.write_dxvk_counter(None, cx);
            assert!(b.settings.game(&id).show_fps);
            assert!(!b.settings.overrides(&id).is_overridden("showFps"));
            assert!(!b.settings.app().game.show_mangohud);
        })
    });
}

#[gpui_kit::test]
fn inactive_inherited_overlay_does_not_offer_live_edits(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (_, panel) = open_hud(
        cx,
        HudPanelScope::PerGame {
            id: GameId::new(Runner::Sideload, "disabled"),
            is_native_linux: false,
            is_steam: false,
        },
        Some(HudBackend::MangoHud),
    );
    cx.update(|cx| {
        let p = panel.read(cx);
        assert_eq!(p.effective_global_mode(), GlobalHudMode::Off);
        assert_eq!(p.game.mode, GameHudMode::InheritGlobal);
        assert!(!p.is_editing_profile());
    });
}
#[gpui_kit::test]
fn hidden_legacy_global_shows_and_can_be_cleared(cx: &mut TestAppContext) {
    check_hidden_legacy(cx, None);
}

#[gpui_kit::test]
fn hidden_legacy_game_shows_and_can_be_cleared(cx: &mut TestAppContext) {
    check_hidden_legacy(cx, Some(GameId::new(Runner::Sideload, "legacyhidden")));
}

fn check_hidden_legacy(cx: &mut TestAppContext, id: Option<GameId>) {
    let _guard = crate::lock_test_settings();
    let scope = match &id {
        None => HudPanelScope::Global,
        Some(id) => HudPanelScope::PerGame {
            id: id.clone(),
            is_native_linux: false,
            is_steam: false,
        },
    };
    let (handle, panel) = open_hud(cx, scope, Some(HudBackend::MangoHud));
    cx.update_window(handle, |_, window, cx| {
        let b = irori_ui::backend(cx);
        b.settings.update_app(|a| {
            a.hud.mode = GlobalHudMode::IroriProfile;
            a.hud.mangohud.no_display = false;
            a.game.mangohud_hidden = id.is_none();
        });
        if let Some(id) = &id {
            b.settings
                .set_game_value(id, "iroriMangohudHidden", Some(serde_json::json!(true)));
        }
        panel.update(cx, |p, cx| {
            p.reload_from_settings(window, cx);
            assert!(
                p.active_mangohud().no_display,
                "legacy must be visible on opening"
            );
            p.edit_mangohud(window, cx, |m| m.no_display = false);
            p.reload_from_settings(window, cx);
            assert!(!p.active_mangohud().no_display);
        });
        assert!(!b.settings.app().game.mangohud_hidden);
        if let Some(id) = &id {
            assert!(!b.settings.game(id).mangohud_hidden);
            assert!(!b.settings.app().hud.mangohud.no_display);
        }
    })
    .unwrap();
}

struct DummyFrameRateHost;

impl irori_ui::hooks::tuning::FrameRateHost for DummyFrameRateHost {
    fn gamescope(&self, _: &gpui_kit::App) -> bool {
        false
    }
    fn cap(&self, _: &gpui_kit::App) -> Option<u32> {
        None
    }
    fn render(&self, _: &mut gpui_kit::Window, _: &mut gpui_kit::App) -> gpui_kit::AnyElement {
        gpui_kit::IntoElement::into_any_element(gpui_kit::div())
    }
    fn open_gamescope(&self, _: &mut gpui_kit::App) {}
    fn observe(
        &self,
        _: irori_ui::hooks::tuning::AppCallback,
        _: &mut gpui_kit::App,
    ) -> Option<gpui_kit::Subscription> {
        None
    }
}

struct HudContentColumn(gpui_kit::Entity<HudPanel>);

impl gpui_kit::Render for HudContentColumn {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{ParentElement as _, Styled as _};
        gpui_kit::div()
            .w(gpui_kit::px(1020.))
            .h_full()
            .child(self.0.clone())
    }
}

struct RestoreLang;
impl Drop for RestoreLang {
    fn drop(&mut self) {
        irori_ui::i18n::set_language("en");
    }
}

#[gpui_kit::test]
fn hud_studio_custom_preset_card_fits_on_one_row_without_truncating_at_1440x900(
    cx: &mut TestAppContext,
) {
    let _guard = crate::lock_test_settings();
    let _lang = RestoreLang;
    cx.executor().allow_parking();
    let backend = test_backend();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::init(cx);
        irori_ui::i18n::set_language("pt_BR");
    });
    // Full 1440x900 window with the HUD panel constrained to the ~1020 px
    // content column beside the collapsed main rail + 17.5 rem Settings sidebar.
    let options = WindowOptions {
        window_bounds: Some(gpui_kit::WindowBounds::Windowed(gpui_kit::Bounds::new(
            Default::default(),
            gpui_kit::size(gpui_kit::px(1440.), gpui_kit::px(900.)),
        ))),
        ..Default::default()
    };
    let (handle, panel) = cx.update(|cx| {
        let mut created_panel = None;
        let (handle, _) = gpui_kit::open_window(options, cx, |window, cx| {
            let panel = cx.new(|cx| {
                let mut p = HudPanel::new(
                    HudPanelScope::Global,
                    Some(HudBackend::MangoHud),
                    window,
                    cx,
                );
                p.bind_frame_rate(std::rc::Rc::new(DummyFrameRateHost), cx);
                p
            });
            created_panel = Some(panel.clone());
            cx.new(|_| HudContentColumn(panel))
        })
        .expect("open 1440x900 hud studio window");
        (handle, created_panel.expect("hud panel created"))
    });
    cx.run_until_parked();

    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| {
        panel.update(cx, |p, cx| {
            p.set_global_mode(GlobalHudMode::IroriProfile, window, cx);
        });
    });
    vcx.run_until_parked();
    for _ in 0..2 {
        vcx.update(|window, cx| {
            window.activate_window();
            window.refresh();
            let _ = window.draw(cx);
        });
    }

    let fps = vcx
        .debug_bounds("hud-preset-minimal")
        .expect("FPS preset card rendered");
    let custom = vcx
        .debug_bounds("hud-preset-custom")
        .expect("Personalizado preset card rendered");

    assert!(
        (f32::from(custom.top()) - f32::from(fps.top())).abs() < 2.0,
        "all 5 presets must remain on a single row at 1440x900: fps={fps:?} custom={custom:?}"
    );
    assert!(
        custom.size.width > fps.size.width,
        "Personalizado card {custom:?} should expand past short FPS card {fps:?} via flex_grow"
    );
    assert!(
        custom.size.width >= gpui_kit::px(82.),
        "Personalizado card {custom:?} too narrow and risks truncating label"
    );
}
