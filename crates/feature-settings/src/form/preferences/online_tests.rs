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
fn downloads_connection_precedes_speed_files_and_cache(cx: &mut TestAppContext) {
    let (h, _) = open(cx, |w, cx| {
        SettingsView::new("general/downloads".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(h, cx);
    for width in [1440., 960., 1920.] {
        resize(&mut vcx, width);
        let mode = vcx.debug_bounds("network-mode-offline").unwrap();
        let speed = vcx.debug_bounds("row-maxDownloadSpeed").unwrap();
        let web = vcx
            .debug_bounds("row-iroriWebDownloads.defaultFolder")
            .unwrap();
        let updates = vcx.debug_bounds("row-checkForUpdatesOnStartup").unwrap();
        assert!(
            mode.bottom() <= speed.top(),
            "Connection belongs above speed"
        );
        assert!(mode.right() <= px(width));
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
fn integrations_achievement_and_sunshine_reflow(cx: &mut TestAppContext) {
    let (h, _) = open(cx, |w, cx| {
        SettingsView::new("general/integrations".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(h, cx);
    for width in [1440., 960., 1920.] {
        resize(&mut vcx, width);
        let notifications = vcx.debug_bounds("row-iroriNotificationEmoji").unwrap();
        let notices = vcx.debug_bounds("row-iroriAchievementNotices").unwrap();
        let sun = vcx.debug_bounds("row-iroriSunshine.enabled").unwrap();
        let discord = vcx.debug_bounds("row-discordRPC").unwrap();
        let github = vcx.debug_bounds("field-githubApiToken").unwrap();
        assert!(notifications.bottom() <= notices.top() && notices.bottom() < discord.top());
        assert!(github.right() <= px(width) && github.top() > sun.bottom());
        if width > 1000. {
            assert!(
                notices.right() < sun.left(),
                "Place achievements beside Sunshine"
            );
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
    let (h, view) = open(cx, |w, cx| {
        SettingsView::new("general/integrations".into(), w, cx)
    });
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
        assert_eq!(vcx.debug_bounds("row-discordClientId").is_some(), notices);
        assert!(
            vcx.debug_bounds("achievement-retroachievements-link")
                .unwrap()
                .right()
                <= px(960.)
        );
    }
}
