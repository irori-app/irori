use super::*;
use gpui_kit::{TestAppContext, WindowOptions, WindowVisibility};
use irori_ui::pack_theme::{LoadedDesktopPack, stage_active_pack};

fn open(cx: &mut TestAppContext) -> (gpui_kit::AnyWindowHandle, Entity<LibraryView>) {
    cx.update(|cx| {
        cx.set_reduce_motion(false);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| LibraryView::new(window, cx))
        })
    })
    .unwrap()
}

#[gpui_kit::test]
fn library_switch_uses_the_authored_delay_and_current_game_only(cx: &mut TestAppContext) {
    let _backend = crate::ui_tests::start(cx);
    let (window, view) = open(cx);
    cx.update(|cx| {
        models(cx).settings.clone().update(cx, |s, cx| {
            Arc::make_mut(&mut s.app)
                .ui
                .scenes
                .update("desktop.library", |c| c.motion = true);
            cx.notify();
        });
        let manifest = serde_json::from_value(serde_json::json!({
            "manifest_version":2,"id":"local.dissolve","name":"Dissolve","version":"1.0.0",
            "targets":["desktop"],"scenes":{"desktop.library":{"motion":{"version":1,
            "rules":[{"event":"switch","target":"surface","effect":"dissolve",
            "duration_ms":120,"delay_ms":20,"curve":"linear","intensity":100,
            "when":{"installed":true}}]}}}
        }))
        .unwrap();
        stage_active_pack(
            Some(LoadedDesktopPack {
                manifest,
                dir: Default::default(),
                discovered: Default::default(),
                parts: None,
                is_dev: true,
            }),
            cx,
        );
    });
    cx.update_window(window, |_, w, cx| {
        view.update(cx, |v, cx| {
            let t = Instant::now();
            let mut at = |ms, url, installed| {
                let game = GameInfo {
                    is_installed: installed,
                    ..Default::default()
                };
                v.backdrop_frame(url, Some(&game), t + Duration::from_millis(ms), w, cx)
            };
            assert!(at(0, "a", false).previous.is_none());
            assert_eq!(at(10, "b", true).previous.as_deref(), Some("a"));
            assert_eq!(at(30, "b", true).opacity, 0.);
            assert!((at(90, "b", true).opacity - 0.5).abs() < 0.001);
            assert!(at(150, "b", true).previous.is_none());
            assert!(at(200, "c", false).previous.is_none());
            assert_eq!(at(310, "d", true).previous.as_deref(), Some("c"));
            stage_active_pack(None, cx);
            assert!(
                v.backdrop_frame("d", None, t + Duration::from_millis(330), w, cx)
                    .previous
                    .is_none()
            );
        })
    })
    .unwrap();
}

#[gpui_kit::test]
fn hiding_or_leaving_library_releases_the_underlay_without_a_draw(cx: &mut TestAppContext) {
    let _backend = crate::ui_tests::start(cx);
    let (window, view) = open(cx);
    cx.update_window(window, |_, w, cx| {
        view.update(cx, |v, cx| {
            let now = Instant::now();
            v.backdrop_frame("a", None, now, w, cx);
            assert_eq!(
                v.backdrop_frame("b", None, now, w, cx).previous.as_deref(),
                Some("a")
            );
        })
    })
    .unwrap();
    cx.simulate_window_visibility_change(window, WindowVisibility::Hidden);
    cx.update(|cx| view.update(cx, |v, _| assert!(!v.interrupt_backdrop())));
    cx.simulate_window_visibility_change(window, WindowVisibility::Visible);
    cx.update_window(window, |_, w, cx| {
        view.update(cx, |v, cx| {
            let now = Instant::now();
            assert!(v.backdrop_frame("b", None, now, w, cx).previous.is_none());
            assert_eq!(
                v.backdrop_frame("c", None, now, w, cx).previous.as_deref(),
                Some("b")
            );
            v.clear_inactive_caches(w, cx);
            assert!(v.backdrop_frame("d", None, now, w, cx).previous.is_none());
        })
    })
    .unwrap();
}
