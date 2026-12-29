use super::super::*;
use gpui_kit::{TestAppContext, VisualTestContext, WindowOptions, px, size};
fn click(vcx: &mut VisualTestContext, id: &'static str) {
    let bounds = vcx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    vcx.simulate_click(bounds.center(), Default::default());
    vcx.run_until_parked();
}
#[gpui_kit::test]
fn expanded_player_keeps_controls_inside_window(cx: &mut TestAppContext) {
    let closed = Rc::new(Cell::new(false));
    let flag = closed.clone();
    let (handle, player) = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::i18n::register(irori_ui::i18n::CATALOGS);
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| {
                let mut player = NewsVideoPlayer::new(
                    NewsVideoSource::Direct {
                        stream_url: "https://media.invalid/sample.mp4".into(),
                        poster_url: None,
                    },
                    None,
                    Rc::new(move |_, _| flag.set(true)),
                    cx,
                );
                player.state = PlayerState::Paused;
                player.ffmpeg = Some(FfmpegStatus {
                    found: true,
                    sound: true,
                    can_download: false,
                });
                player.resolved_stream.as_mut().unwrap().duration = Some(Duration::from_secs(150));
                player
            })
        })
        .unwrap()
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| {
        window.set_client_inset(px(20.));

        player.update(cx, |v, cx| v.toggle_theater(window, cx));
    });
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
        for (w, h) in [
            (2047.95, 981.95),
            (2047., 981.),
            (2047.4, 981.4),
            (2048., 982.),
            (3000., 1440.),
            (1920., 1080.),
            (1365., 767.),
            (1280., 800.),
            (800., 600.),
        ] {
            vcx.simulate_resize(size(px(w), px(h)));
            vcx.run_until_parked();
            let frame = vcx.update(|window, cx| {
                window.set_scale_factor(scale);
                window.draw(cx).clear(cx);
                irori_ui::style::visible_bounds(window)
            });
            let overlay = vcx.debug_bounds("player-overlay").unwrap();
            let card = vcx.debug_bounds("player-card").unwrap();
            let bar = vcx.debug_bounds("player-bar").unwrap();
            assert_eq!(overlay.origin, frame.origin);
            for id in [
                "player-mute",
                "player-expand",
                "player-close",
                "player-settings",
            ] {
                let button = vcx
                    .debug_bounds(id)
                    .unwrap_or_else(|| panic!("missing {id}"));
                assert!(
                    button.left() >= bar.left()
                        && button.right() <= bar.right()
                        && button.bottom() <= bar.bottom()
                        && button.top() >= bar.top(),
                    "{id} {button:?} outside {bar:?}"
                );
            }
            for bounds in [overlay, card, bar] {
                assert!(
                    bounds.top() >= frame.top()
                        && bounds.bottom() <= frame.bottom()
                        && bounds.left() >= frame.left()
                        && bounds.right() <= frame.right(),
                    "{bounds:?} outside {frame:?}"
                );
            }
            assert!(bar.size.height > px(32.));
            assert!((card.size.width / card.size.height - 16. / 9.).abs() < 0.005);
        }
    }
    click(&mut vcx, "player-mute");
    vcx.update(|_, cx| {
        let v = player.read(cx);
        assert!(v.muted && v.theater);
        assert_eq!(v.state, PlayerState::Paused);
    });
    click(&mut vcx, "player-volume");
    vcx.update(|_, cx| {
        let v = player.read(cx);
        assert!(!v.muted && (v.volume - 0.5).abs() < 0.02);
        assert_eq!(v.state, PlayerState::Paused);
    });
    click(&mut vcx, "player-settings");
    vcx.update(|w, _| {
        assert!(
            w.context_stack()
                .iter()
                .any(|ctx| ctx.contains("PopupMenu"))
        )
    });
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("player-overlay").is_some());
    click(&mut vcx, "player-expand");
    assert!(vcx.debug_bounds("player-overlay").is_none());
    click(&mut vcx, "player-expand");
    assert!(vcx.debug_bounds("player-overlay").is_some());
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("player-overlay").is_none());
    click(&mut vcx, "player-expand");
    click(&mut vcx, "player-close");
    assert!(closed.get());
    assert!(vcx.debug_bounds("player-overlay").is_none());
}
