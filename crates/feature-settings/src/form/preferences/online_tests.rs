use crate::{ui_tests::open, view::SettingsView};
use gpui_kit::{TestAppContext, VisualTestContext, px, size};

fn resize(vcx: &mut VisualTestContext, width: f32) {
    vcx.simulate_resize(size(px(width), px(1900.)));
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

#[gpui_kit::test]
fn downloads_speed_files_and_updates_are_separate_from_connection(cx: &mut TestAppContext) {
    let (h, _) = open(cx, |w, cx| {
        SettingsView::new("general/downloads".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(h, cx);
    for width in [1440., 960., 1920.] {
        resize(&mut vcx, width);
        assert!(vcx.debug_bounds("network-mode-offline").is_none());
        let speed = vcx.debug_bounds("row-maxDownloadSpeed").unwrap();
        let web = vcx
            .debug_bounds("row-iroriWebDownloads.defaultFolder")
            .unwrap();
        let updates = vcx.debug_bounds("row-checkForUpdatesOnStartup").unwrap();
        assert!(speed.bottom() < updates.top());
        for n in [
            "speed-preset-0",
            "speed-preset-5120",
            "speed-preset-15360",
            "speed-preset-30720",
            "speed-preset-51200",
        ] {
            let choice = vcx.debug_bounds(n).unwrap();
            assert!(choice.left() >= speed.left() && choice.right() <= speed.right());
        }
        if width > 1000. {
            assert!(speed.right() < web.left());
        } else {
            assert!(updates.bottom() < web.top());
        }
        assert!(vcx.debug_bounds("row-downloadNoHttps").is_none());
    }
}

#[gpui_kit::test]
fn general_notifications_and_integrations_reflow(cx: &mut TestAppContext) {
    let (h, view) = open(cx, |w, cx| SettingsView::new("general/app".into(), w, cx));
    let mut vcx = VisualTestContext::from_window(h, cx);
    for width in [1440., 960., 1920.] {
        vcx.update(|w, cx| view.update(cx, |v, cx| v.set_section("general/app", w, cx)));
        resize(&mut vcx, width);
        let mode = vcx.debug_bounds("network-mode-offline").unwrap();
        assert!(mode.right() <= px(width));
        let notifications = vcx.debug_bounds("row-iroriNotificationEmoji").unwrap();
        let notices = vcx.debug_bounds("row-iroriAchievementNotices").unwrap();
        assert!(notifications.bottom() <= notices.top() && notices.right() <= px(width));
        assert!(vcx.debug_bounds("row-discordRPC").is_none());
        vcx.update(|w, cx| view.update(cx, |v, cx| v.set_section("general/integrations", w, cx)));
        resize(&mut vcx, width);
        assert!(vcx.debug_bounds("row-iroriNotificationEmoji").is_none());
        let sun = vcx.debug_bounds("row-iroriSunshine.enabled").unwrap();
        let discord = vcx.debug_bounds("row-discordRPC").unwrap();
        let github = vcx.debug_bounds("field-githubApiToken").unwrap();
        assert!(github.right() <= px(width) && github.top() > sun.bottom());
        if width > 1000. {
            assert!(discord.right() < sun.left());
        } else {
            assert!(discord.bottom() < sun.top());
        }
    }
}

#[gpui_kit::test]
fn invalid_sunshine_address_does_not_overwrite_a_valid_host(cx: &mut TestAppContext) {
    const ADDRESS: &str = "iroriSunshine.address";
    let (h, view) = open(cx, |w, cx| {
        SettingsView::new("general/integrations".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(h, cx);
    resize(&mut vcx, 1440.);
    for (text, valid) in [
        ("host.local:47990", true),
        ("http://host.local", false),
        ("https://host.local/path", false),
        ("https://user@host.local", false),
    ] {
        vcx.update(|w, cx| {
            view.read(cx).app_form().clone().update(cx, |f, cx| {
                f.texts[ADDRESS].update(cx, |s, cx| s.set_value(text, w, cx));
            })
        });
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            view.read(cx)
                .app_form()
                .clone()
                .update(cx, |f, cx| f.commit_text(ADDRESS, w, cx))
        });
        vcx.run_until_parked();
        vcx.read(|cx| {
            let f = view.read(cx).app_form().read(cx);
            assert_eq!(
                f.value(ADDRESS).and_then(|v| v.as_str()),
                Some("host.local:47990")
            );
            assert_eq!(f.errors.contains_key(ADDRESS), !valid);
        });
    }
}

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    let bounds = vcx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("{id} missing"));
    vcx.simulate_click(bounds.center(), Default::default());
    vcx.run_until_parked();
}

#[gpui_kit::test]
fn downloads_search_reveals_http_and_requires_explicit_confirmation(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;
    let (h, view) = open(cx, |w, cx| {
        SettingsView::new("general/downloads".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(h, cx);
    resize(&mut vcx, 1440.);
    vcx.update(|w, cx| {
        cx.set_reduce_motion(true);
        view.read(cx).app_form().clone().update(cx, |f, cx| {
            assert!(f.reveal_field(crate::registry::find("downloadNoHttps").unwrap(), w, cx));
        })
    });
    vcx.run_until_parked();
    for choice in ["downloads-http-cancel", "downloads-http-confirm"] {
        let row = vcx.debug_bounds("row-downloadNoHttps").unwrap();
        vcx.simulate_click(
            gpui_kit::point(row.right() - px(32.), row.center().y),
            Default::default(),
        );
        vcx.run_until_parked();
        assert!(vcx.update(|w, cx| w.has_active_dialog(cx)));
        assert!(!vcx.read(|cx| irori_ui::backend(cx).settings.app().download_no_https));
        click(&mut vcx, choice);
        assert!(!vcx.update(|w, cx| w.has_active_dialog(cx)), "{choice}");
        assert_eq!(
            vcx.read(|cx| irori_ui::backend(cx).settings.app().download_no_https),
            choice.ends_with("confirm")
        );
    }
}

#[gpui_kit::test]
fn downloads_presets_custom_limits_and_offline_summary(cx: &mut TestAppContext) {
    const SPEED: &str = "maxDownloadSpeed";
    let (h, view) = open(cx, |w, cx| {
        SettingsView::new("general/downloads".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(h, cx);
    resize(&mut vcx, 1440.);
    click(&mut vcx, "speed-preset-15360");
    assert_eq!(
        vcx.read(|cx| irori_ui::backend(cx).settings.app().max_download_speed),
        15360
    );
    vcx.update(|w, cx| view.update(cx, |v, cx| v.set_section("general/app", w, cx)));
    resize(&mut vcx, 1440.);
    click(&mut vcx, "network-mode-offline");
    assert_eq!(
        vcx.read(|cx| view.read(cx).app_form().read(cx).speed_summary()),
        super::t("settings.pref.paused")
    );
    click(&mut vcx, "network-mode-auto");
    assert_eq!(
        vcx.read(|cx| view.read(cx).app_form().read(cx).speed_summary()),
        "15 MB/s"
    );
    vcx.update(|w, cx| view.update(cx, |v, cx| v.set_section("general/downloads", w, cx)));
    resize(&mut vcx, 1440.);
    click(&mut vcx, "download-custom");
    for (text, valid) in [("10000000", true), ("10000001", false)] {
        vcx.update(|w, cx| {
            view.read(cx).app_form().clone().update(cx, |f, cx| {
                f.texts[SPEED].update(cx, |s, cx| s.set_value(text, w, cx));
            })
        });
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            view.read(cx)
                .app_form()
                .clone()
                .update(cx, |f, cx| f.commit_text(SPEED, w, cx))
        });
        vcx.run_until_parked();
        vcx.read(|cx| {
            assert_eq!(
                irori_ui::backend(cx).settings.app().max_download_speed,
                10_000_000
            );
            assert_eq!(
                view.read(cx).app_form().read(cx).errors.contains_key(SPEED),
                !valid
            );
        });
    }
    click(&mut vcx, "speed-preset-0");
    vcx.read(|cx| {
        let form = view.read(cx).app_form().read(cx);
        assert_eq!(irori_ui::backend(cx).settings.app().max_download_speed, 0);
        assert_eq!(form.texts[SPEED].read(cx).value(), "0");
        assert!(!form.errors.contains_key(SPEED));
    });
}

#[gpui_kit::test]
fn downloads_update_hours_survive_midnight_and_resize(cx: &mut TestAppContext) {
    let (h, view) = open(cx, |w, cx| {
        SettingsView::new("general/downloads".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(h, cx);
    resize(&mut vcx, 1440.);
    vcx.update(|w, cx| {
        view.read(cx).app_form().clone().update(cx, |f, cx| {
            f.write_for_test("autoUpdateGames", true.into(), w, cx);
            f.write_for_test("iroriAutoUpdateFrom", "23".into(), w, cx);
            f.write_for_test("iroriAutoUpdateUntil", "4".into(), w, cx);
        })
    });
    for width in [1440., 960.] {
        resize(&mut vcx, width);
        assert!(
            vcx.debug_bounds("pair-iroriAutoUpdateFrom")
                .unwrap()
                .right()
                <= px(width)
        );
        vcx.read(|cx| {
            let form = view.read(cx).app_form().read(cx);
            for (path, expected) in [("iroriAutoUpdateFrom", "23"), ("iroriAutoUpdateUntil", "4")] {
                assert_eq!(form.value(path).and_then(|v| v.as_str()), Some(expected));
            }
        });
    }
}

#[gpui_kit::test]
fn integrations_preview_tracks_notices_but_retro_link_is_always_available(cx: &mut TestAppContext) {
    let (h, view) = open(cx, |w, cx| SettingsView::new("general/app".into(), w, cx));
    let mut vcx = VisualTestContext::from_window(h, cx);
    for notices in [true, false, true] {
        vcx.update(|w, cx| {
            view.read(cx).app_form().clone().update(cx, |f, cx| {
                f.write_for_test("iroriAchievementNotices", notices.into(), w, cx);
                f.write_for_test("discordRPC", notices.into(), w, cx);
            })
        });
        resize(&mut vcx, 960.);
        assert_eq!(vcx.debug_bounds("achievement-sample").is_some(), notices);

        assert!(
            vcx.debug_bounds("achievement-retroachievements-link")
                .unwrap()
                .right()
                <= px(960.)
        );
        vcx.update(|w, cx| view.update(cx, |v, cx| v.set_section("general/integrations", w, cx)));
        resize(&mut vcx, 960.);
        assert_eq!(vcx.debug_bounds("row-discordClientId").is_some(), notices);
        vcx.update(|w, cx| view.update(cx, |v, cx| v.set_section("general/app", w, cx)));
    }
}

#[gpui_kit::test]
fn downloads_provider_reset_is_independent_of_limit_and_disabling_hides_cleanup(
    cx: &mut TestAppContext,
) {
    use irori_settings_schema::{AppSettings, DebridProvider};
    let (h, view) = open(cx, |w, cx| {
        irori_ui::backend(cx).settings.update_app(|app| {
            app.ui.highlight_changed_settings = true;
            app.web_downloads.debrid_provider = DebridProvider::RealDebrid;
            app.web_downloads.debrid_clean_remote = false;
            app.max_download_speed = 30720;
        });
        SettingsView::new("general/downloads".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(h, cx);
    resize(&mut vcx, 1440.);
    vcx.read(|cx| {
        let f = view.read(cx).app_form().read(cx);
        assert!(f.highlight_changed, "highlight is disabled");
        assert!(
            f.changed_app_fields.contains("panel.web-debrid"),
            "{:?}",
            f.changed_app_fields
        );
    });
    assert!(
        vcx.debug_bounds("row-panel.web-debrid").is_some(),
        "panel row missing"
    );
    click(&mut vcx, "reset-panel.web-debrid");
    resize(&mut vcx, 1440.);
    assert!(vcx.debug_bounds("reset-panel.web-debrid").is_none());
    vcx.read(|cx| {
        let app = irori_ui::backend(cx).settings.app();
        assert_eq!(app.web_downloads.debrid_provider, DebridProvider::Off);
        assert_eq!(
            app.web_downloads.debrid_clean_remote,
            AppSettings::default().web_downloads.debrid_clean_remote
        );
        assert_eq!(app.max_download_speed, 30720);
    });
    activate_next(&mut vcx);
    resize(&mut vcx, 1440.);
    vcx.read(|cx| {
        assert_ne!(
            irori_ui::backend(cx)
                .settings
                .app()
                .web_downloads
                .debrid_provider,
            DebridProvider::Off
        )
    });
    click(&mut vcx, "reset-panel.web-debrid");
    resize(&mut vcx, 1440.);
    click(&mut vcx, "reset-maxDownloadSpeed");
    vcx.update(|w, cx| {
        let store = irori_ui::backend(cx);
        assert_eq!(store.settings.app().max_download_speed, 0);
        store
            .settings
            .update_app(|app| app.web_downloads.debrid_clean_remote = false);
        view.read(cx)
            .app_form()
            .clone()
            .update(cx, |f, cx| f.reload(w, cx));
    });
    resize(&mut vcx, 1440.);
    assert!(vcx.debug_bounds("reset-panel.web-debrid").is_none());
}

#[gpui_kit::test]
fn integration_resets_restore_five_details_and_keep_other_changes(cx: &mut TestAppContext) {
    use irori_settings_schema::AppSettings;
    let (h, view) = open(cx, |w, cx| {
        irori_ui::backend(cx).settings.update_app(|app| {
            app.ui.highlight_changed_settings = true;
            app.achievement_notices = true;
            app.notification_emoji = !app.notification_emoji;
            app.discord_rpc = true;
            app.discord_client_id = "123456789012345678".into();
            app.sunshine.enabled = true;
            app.sunshine.address = "host.local:47990".into();
            let t = &mut app.achievement_toast;
            t.show_game = !t.show_game;
            t.show_description = !t.show_description;
            t.show_points = !t.show_points;
            t.show_rarity = !t.show_rarity;
            t.show_progress = !t.show_progress;
        });
        SettingsView::new("general/app".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(h, cx);
    resize(&mut vcx, 1440.);
    let app = |cx: &VisualTestContext| cx.read(|cx| irori_ui::backend(cx).settings.app());
    let default = AppSettings::default();
    vcx.read(|cx| {
        let f = view.read(cx).app_form().read(cx);
        assert!(f.highlight_changed, "highlight is disabled");
        assert!(
            f.changed_app_fields.contains("panel.achievement-details"),
            "{:?}",
            f.changed_app_fields
        );
    });
    assert!(
        vcx.debug_bounds("row-panel.achievement-details").is_some(),
        "panel row missing"
    );
    click(&mut vcx, "reset-panel.achievement-details");
    resize(&mut vcx, 1440.);
    assert_eq!(app(&vcx).achievement_toast, default.achievement_toast);
    assert!(app(&vcx).discord_rpc);
    assert_ne!(app(&vcx).notification_emoji, default.notification_emoji);
    for id in [
        "reset-iroriNotificationEmoji",
        "reset-discordClientId",
        "reset-iroriSunshine.address",
        "reset-iroriSunshine.enabled",
    ] {
        if id == "reset-discordClientId" {
            vcx.update(|w, cx| {
                view.update(cx, |v, cx| v.set_section("general/integrations", w, cx))
            });
            resize(&mut vcx, 1440.);
        }
        click(&mut vcx, id);
        resize(&mut vcx, 1440.);
        assert!(vcx.debug_bounds(id).is_none(), "{id} remained changed");
        let path = id.trim_start_matches("reset-");
        if matches!(path, "iroriSunshine.address" | "discordClientId") {
            vcx.update(|w, cx| {
                use gpui_kit::Focusable as _;
                let f = view.read(cx).app_form().read(cx);
                let value = f.texts[path].read(cx).value();
                assert_eq!(
                    value.as_ref(),
                    f.value(path).and_then(|v| v.as_str()).unwrap_or_default(),
                    "stale {path}"
                );
                assert!(
                    f.texts[path].read(cx).focus_handle(cx).is_focused(w),
                    "{id}"
                );
            });
        } else {
            press_space(&mut vcx);
            resize(&mut vcx, 1440.);
            let settings = app(&vcx);
            match path {
                "iroriNotificationEmoji" => {
                    assert_ne!(settings.notification_emoji, default.notification_emoji)
                }
                "iroriSunshine.enabled" => {
                    assert_ne!(settings.sunshine.enabled, default.sunshine.enabled)
                }
                _ => unreachable!(),
            }
            assert!(settings.discord_rpc);
            click(&mut vcx, id);
            resize(&mut vcx, 1440.);
        }
    }
    assert_eq!(app(&vcx).notification_emoji, default.notification_emoji);
    assert_eq!(app(&vcx).discord_client_id, default.discord_client_id);
    assert_eq!(app(&vcx).sunshine, default.sunshine);
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| v.set_section("general/app", w, cx));
        view.read(cx).app_form().clone().update(cx, |f, cx| {
            f.write_for_test("iroriAchievementNotices", false.into(), w, cx)
        })
    });
    resize(&mut vcx, 1440.);
    assert!(
        vcx.debug_bounds("reset-panel.achievement-details")
            .is_none()
    );
    assert!(vcx.debug_bounds("achievement-sample").is_none());
    assert!(
        vcx.debug_bounds("achievement-retroachievements-link")
            .is_some()
    );
    assert!(app(&vcx).discord_rpc);
}

#[gpui_kit::test]
fn search_reveals_the_provider_above_fold_on_short_windows(cx: &mut TestAppContext) {
    let (h, v) = open(cx, |w, c| SettingsView::new("general".into(), w, c));
    let mut vcx = VisualTestContext::from_window(h, cx);
    vcx.simulate_resize(size(px(960.), px(600.)));
    vcx.run_until_parked();
    vcx.update(|w, c| v.update(c, |v, c| v.set_section("field:panel.web-debrid", w, c)));
    for _ in 0..4 {
        vcx.run_until_parked();
        vcx.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
    }
    let bounds = vcx.debug_bounds("row-panel.web-debrid").expect("provider");
    assert!(
        bounds.top() >= px(30.) && bounds.top() < px(510.),
        "{bounds:?}"
    );
}

#[gpui_kit::test]
fn reset_connection_then_use_keyboard_without_losing_the_speed_limit(cx: &mut TestAppContext) {
    use irori_core::NetworkMode;
    let (h, _view) = open(cx, |w, cx| {
        irori_ui::backend(cx).settings.update_app(|app| {
            app.ui.highlight_changed_settings = true;
            app.network_mode = NetworkMode::Offline;
            app.max_download_speed = 30720;
        });
        SettingsView::new("general/app".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(h, cx);
    resize(&mut vcx, 1440.);
    click(&mut vcx, "reset-iroriNetworkMode");
    resize(&mut vcx, 1440.);
    let read = |v: &VisualTestContext| v.read(|cx| irori_ui::backend(cx).settings.app());
    assert_eq!(read(&vcx).network_mode, NetworkMode::Auto);
    assert_eq!(read(&vcx).max_download_speed, 30720);
    activate_next(&mut vcx);
    assert_ne!(read(&vcx).network_mode, NetworkMode::Auto);
    assert_eq!(read(&vcx).max_download_speed, 30720);
}

fn activate_next(vcx: &mut VisualTestContext) {
    vcx.update(|w, cx| w.focus_next(cx));
    press_space(vcx);
}

fn press_space(vcx: &mut VisualTestContext) {
    let keystroke = gpui_kit::Keystroke::parse("space").unwrap();
    vcx.simulate_event(gpui_kit::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    vcx.simulate_event(gpui_kit::KeyUpEvent { keystroke });
    vcx.run_until_parked();
}

#[gpui_kit::test]
fn direct_replay_quality_opens_recorder_even_when_disabled(cx: &mut TestAppContext) {
    let (h, v) = open(cx, |w, c| {
        SettingsView::new("general/downloads".into(), w, c)
    });
    let mut vcx = VisualTestContext::from_window(h, cx);
    resize(&mut vcx, 960.);
    vcx.update(|w, c| v.update(c, |v, c| v.set_section("field:iroriReplay.quality", w, c)));
    resize(&mut vcx, 960.);
    vcx.read(|c| {
        let view = v.read(c);
        assert!(
            view.query().is_empty(),
            "unexpected fallback: {}",
            view.query()
        );
        if cfg!(target_os = "linux") {
            assert_eq!(view.defaults_tab, "replay");
        } else {
            assert!(
                !crate::registry::find("iroriReplay.quality")
                    .expect("replay quality spec")
                    .supported_on_host()
            );
            let expected_default = crate::registry::layout::supported_defaults_tabs()
                .first()
                .expect("at least one defaults tab")
                .id;
            assert_eq!(view.defaults_tab, expected_default);
        }
    });
}

#[gpui_kit::test]
fn local_jump_replaces_the_previous_palette_route(cx: &mut TestAppContext) {
    use irori_ui::nav;
    let quality = "field:iroriReplay.quality";
    let (h, view) = open(cx, move |w, cx| SettingsView::new(quality.into(), w, cx));
    let mut vcx = VisualTestContext::from_window(h, cx);
    resize(&mut vcx, 1280.);
    vcx.update(|_, cx| {
        nav::navigator(cx).update(cx, |n, cx| {
            n.replace(nav::Route::Settings(quality.into()), cx)
        });
        let target = crate::registry::find("panel.web-debrid").unwrap();
        view.read(cx).app_form().clone().update(cx, |_, cx| {
            cx.emit(crate::form::JumpToField(target));
        });
    });
    vcx.run_until_parked();
    vcx.read(|cx| {
        assert_eq!(
            nav::navigator(cx).read(cx).current(),
            &nav::Route::Settings("field:panel.web-debrid".into())
        );
    });
}

#[gpui_kit::test]
fn palette_switches_and_provider_are_keyboard_ready(cx: &mut TestAppContext) {
    let (h, v) = open(cx, |w, c| SettingsView::new("general".into(), w, c));
    let mut vcx = VisualTestContext::from_window(h, cx);
    let read = |v: &VisualTestContext| v.read(|cx| irori_ui::backend(cx).settings.app());
    for path in [
        "iroriUi.startMaximized",
        "iroriNotificationEmoji",
        "panel.web-debrid",
    ] {
        let before = read(&vcx);
        vcx.update(|w, c| v.update(c, |v, c| v.set_section(&format!("field:{path}"), w, c)));
        for _ in 0..3 {
            resize(&mut vcx, 1280.);
        }
        if path == "panel.web-debrid" {
            activate_next(&mut vcx);
        } else {
            press_space(&mut vcx);
        }
        resize(&mut vcx, 1280.);
        let after = read(&vcx);
        match path {
            "iroriUi.startMaximized" => {
                assert_ne!(after.ui.start_maximized, before.ui.start_maximized)
            }
            "iroriNotificationEmoji" => {
                assert_ne!(after.notification_emoji, before.notification_emoji)
            }
            _ => assert_ne!(
                after.web_downloads.debrid_provider,
                before.web_downloads.debrid_provider
            ),
        }
    }
}
