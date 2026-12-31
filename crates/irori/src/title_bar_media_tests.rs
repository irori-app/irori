use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    TestAppContext, VisualTestContext, Window, WindowBounds, WindowOptions, div, px, size,
};
use irori_settings_schema::{AppSettings, TitleBarMediaMode};
use irori_ui::models::models;

use super::{SourceChoice, TitleBarMediaPill, resolve_source};
use crate::shell::title_bar_tests;

#[test]
fn resolve_source_off_hides_both_external_and_ambient() {
    for external_playing in [false, true] {
        for has_external in [false, true] {
            for external_count in [0, 1, 2] {
                for has_ambient in [false, true] {
                    for prefer_external in [false, true] {
                        assert_eq!(
                            resolve_source(
                                TitleBarMediaMode::Off,
                                external_playing,
                                has_external,
                                external_count,
                                has_ambient,
                                prefer_external,
                            ),
                            None,
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn resolve_source_irori_only_suppresses_external_and_shows_ambient_only() {
    // External players alone are completely suppressed.
    assert_eq!(
        resolve_source(TitleBarMediaMode::IroriOnly, true, true, 2, false, false),
        None
    );
    assert_eq!(
        resolve_source(TitleBarMediaMode::IroriOnly, false, true, 1, false, true),
        None
    );
    assert_eq!(
        resolve_source(TitleBarMediaMode::IroriOnly, false, false, 0, false, false),
        None
    );

    // When Irori ambient music is active, show ambient only with cycling disabled.
    let expected = Some(SourceChoice::Ambient {
        can_cycle: false,
        reset_prefer_external: true,
    });
    assert_eq!(
        resolve_source(TitleBarMediaMode::IroriOnly, true, true, 3, true, false),
        expected
    );
    assert_eq!(
        resolve_source(TitleBarMediaMode::IroriOnly, false, true, 2, true, true),
        expected
    );
    assert_eq!(
        resolve_source(TitleBarMediaMode::IroriOnly, false, false, 0, true, false),
        expected
    );
}

#[test]
fn resolve_source_all_preserves_external_priority_and_ambient_cycling() {
    // Active external player wins; cycles only when >1 external player exists.
    assert_eq!(
        resolve_source(TitleBarMediaMode::All, true, true, 1, true, false),
        Some(SourceChoice::External {
            can_cycle: false,
            has_ambient_peer: false,
            reset_prefer_external: true,
        })
    );
    assert_eq!(
        resolve_source(TitleBarMediaMode::All, true, true, 2, true, false),
        Some(SourceChoice::External {
            can_cycle: true,
            has_ambient_peer: false,
            reset_prefer_external: true,
        })
    );

    // Paused external + ambient defaults to ambient with cycle enabled, and
    // swaps to external with ambient peer when toggled.
    assert_eq!(
        resolve_source(TitleBarMediaMode::All, false, true, 1, true, false),
        Some(SourceChoice::Ambient {
            can_cycle: true,
            reset_prefer_external: false,
        })
    );
    assert_eq!(
        resolve_source(TitleBarMediaMode::All, false, true, 1, true, true),
        Some(SourceChoice::External {
            can_cycle: true,
            has_ambient_peer: true,
            reset_prefer_external: false,
        })
    );

    // Ambient alone has cycling off.
    assert_eq!(
        resolve_source(TitleBarMediaMode::All, false, false, 0, true, false),
        Some(SourceChoice::Ambient {
            can_cycle: false,
            reset_prefer_external: false,
        })
    );

    // Paused external alone shows external, cycling only with >1 external player.
    assert_eq!(
        resolve_source(TitleBarMediaMode::All, false, true, 1, false, false),
        Some(SourceChoice::External {
            can_cycle: false,
            has_ambient_peer: false,
            reset_prefer_external: true,
        })
    );
    assert_eq!(
        resolve_source(TitleBarMediaMode::All, false, true, 2, false, false),
        Some(SourceChoice::External {
            can_cycle: true,
            has_ambient_peer: false,
            reset_prefer_external: true,
        })
    );

    // Nothing active returns None.
    assert_eq!(
        resolve_source(TitleBarMediaMode::All, false, false, 0, false, false),
        None
    );
}

#[test]
fn title_bar_media_settings_round_trip() {
    for (mode, raw) in [
        (TitleBarMediaMode::All, "all"),
        (TitleBarMediaMode::IroriOnly, "irori_only"),
        (TitleBarMediaMode::Off, "off"),
    ] {
        let mut settings = AppSettings::default();
        settings.ui.title_bar_media = mode;
        let json = serde_json::to_value(&settings).unwrap();
        assert_eq!(json["iroriUi"]["titleBarMedia"], raw);
        let back: AppSettings = serde_json::from_value(json).unwrap();
        assert_eq!(back.ui.title_bar_media, mode);
    }
}

struct MediaPillHarness {
    pill: Entity<TitleBarMediaPill>,
}

impl Render for MediaPillHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.pill.clone())
    }
}

#[gpui_kit::test]
fn title_bar_media_pill_reacts_live_to_mode_changes(cx: &mut TestAppContext) {
    let _lock = title_bar_tests::lock_tour_test();
    let (_backend, _store) = title_bar_tests::start(cx);

    cx.update(|cx| {
        let np = models(cx).now_playing.clone();
        np.update(cx, |m, cx| {
            m.state.players = vec![irori_services::now_playing::MediaPlayerInfo {
                id: "org.mpris.MediaPlayer2.spotify".into(),
                identity: "Spotify".into(),
                title: "Test Track".into(),
                artist: "Test Artist".into(),
                album: String::new(),
                art_url: None,
                art_rev: 0,
                playing: true,
                volume_percent: Some(80),
                duration_secs: 180,
            }];
            cx.notify();
        });
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            std::sync::Arc::make_mut(&mut s.app).ui.title_bar_media = TitleBarMediaMode::All;
            cx.notify();
        });
    });

    let (handle, _) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(640.), px(120.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |_, cx| {
                    let pill = cx.new(TitleBarMediaPill::new);
                    cx.new(|_| MediaPillHarness { pill })
                },
            )
        })
        .expect("media pill window opens");

    let redraw = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("draw");
    };
    redraw(cx);

    // Mode All: external system player is visible.
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        assert!(
            vcx.debug_bounds("title-bar-media-pill").is_some(),
            "pill should render in All mode when external player is playing"
        );
    }

    // Mode IroriOnly: external system player is hidden immediately without restart.
    cx.update(|cx| {
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            std::sync::Arc::make_mut(&mut s.app).ui.title_bar_media = TitleBarMediaMode::IroriOnly;
            cx.notify();
        });
    });
    redraw(cx);
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        assert!(
            vcx.debug_bounds("title-bar-media-pill").is_none(),
            "pill should hide external player in IroriOnly mode"
        );
    }

    // Mode Off: stays hidden.
    cx.update(|cx| {
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            std::sync::Arc::make_mut(&mut s.app).ui.title_bar_media = TitleBarMediaMode::Off;
            cx.notify();
        });
    });
    redraw(cx);
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        assert!(
            vcx.debug_bounds("title-bar-media-pill").is_none(),
            "pill should stay hidden in Off mode"
        );
    }

    // Switching back to All brings the external player pill back live.
    cx.update(|cx| {
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            std::sync::Arc::make_mut(&mut s.app).ui.title_bar_media = TitleBarMediaMode::All;
            cx.notify();
        });
    });
    redraw(cx);
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        assert!(
            vcx.debug_bounds("title-bar-media-pill").is_some(),
            "pill should reappear live when switching back to All mode"
        );
    }
}
