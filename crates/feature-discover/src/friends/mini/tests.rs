//! Native mini-window regressions with injected snapshots only.
use super::*;
use crate::ui_tests::{draw, open_root_window, setup};
use gpui_kit::{TestAppContext, VisualTestContext, px};
use irori_ui::store_ports::{
    launchers::{XboxFriend, XboxFriends, XboxOnlineState},
    steam::{FriendState, Friends, SteamFriend},
};

fn contact(id: u64, playing: Option<&str>) -> SteamFriend {
    SteamFriend {
        steamid: id,
        name: format!("Player {id}"),
        state: FriendState::Online,
        playing: playing.map(|s| (10, s.into())),
        avatar: String::new(),
        profile: String::new(),
        join: None,
    }
}

fn click(v: &mut VisualTestContext, id: &'static str) {
    let area = v.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}"));
    v.simulate_click(area.center(), Default::default());
    draw(v);
}

#[gpui_kit::test]
fn friends_mini_crops_every_art_shape_to_the_same_rounded_fade(cx: &mut TestAppContext) {
    use gpui_kit::{ImageSource, RenderImage, img, point, size};
    setup(cx);
    let window = cx.add_empty_window();
    for (width, height) in [(100, 240), (320, 160), (320, 70)] {
        let frame = image::Frame::new(image::RgbaImage::new(width, height));
        let source = ImageSource::Render(RenderImage::new(vec![frame]).into());
        window.draw(point(px(0.), px(0.)), size(px(330.), px(48.)), |_, cx| {
            div()
                .size_full()
                .relative()
                .child(rows::thumbnail(img(source), cx))
                .into_any_element()
        });
        window.update(|w, _| {
            let scene = w.painted_scene();
            let image = scene.polychrome_sprites.last().unwrap();
            let fade = scene.quads.last().unwrap();
            assert_eq!(image.bounds, fade.bounds);
            assert_eq!(image.bounds.size.height.0, 48. * w.scale_factor());
            assert_eq!(image.corner_radii, fade.corner_radii);
            let r = image.corner_radii;
            assert!(r.bottom_right.0 > 0.);
            assert_eq!(r.top_right, r.bottom_right);
            assert_eq!((r.top_left.0, r.bottom_left.0), (0., 0.));
        });
    }
}

#[gpui_kit::test]
fn friends_mini_keeps_collapsed_stores_after_filtering(cx: &mut TestAppContext) {
    setup(cx);
    let (mut v, view) = open_root_window(cx, 352., 554., |w, cx| {
        let mut d = FriendsDialog::new(None, None, None, Source::All, w, cx);
        d.mini = true;
        d.show(
            Friends {
                read_at: None,
                list: vec![contact(3, Some("Portal 2")), contact(2, None)],
            },
            cx,
        );
        d.show_xbox(
            XboxFriends {
                read_at: None,
                list: vec![XboxFriend {
                    xuid: "123".into(),
                    gamertag: "PlayerThree".into(),
                    state: XboxOnlineState::Online,
                    picture: String::new(),
                    playing: Some("Celeste".into()),
                    favorite: false,
                    follows_back: false,
                }],
            },
            cx,
        );
        d
    });
    draw(&mut v);
    for id in [
        "mini-friend-2",
        "mini-friend-3",
        "mini-xbox-friend-123",
        "mini-drag",
        "mini-fold",
        "mini-detach",
        "mini-full",
        "mini-settings",
    ] {
        assert!(v.debug_bounds(id).is_some(), "{id}");
    }
    click(&mut v, "mini-group-Xbox");
    assert!(v.debug_bounds("mini-xbox-friend-123").is_none());
    click(&mut v, "mini-playing");
    assert!(v.debug_bounds("mini-xbox-friend-123").is_some());
    assert!(v.debug_bounds("mini-friend-2").is_none());
    click(&mut v, "mini-playing");
    assert!(v.debug_bounds("mini-xbox-friend-123").is_none());
    assert!(v.debug_bounds("mini-friend-2").is_some());
    v.update(|w, cx| {
        view.read(cx)
            .search
            .clone()
            .update(cx, |s, cx| s.replace_all("Celeste", w, cx))
    });
    draw(&mut v);
    assert!(v.debug_bounds("mini-friend-3").is_none());
    assert!(v.debug_bounds("mini-xbox-friend-123").is_some());
    v.update(|w, cx| {
        view.read(cx)
            .search
            .clone()
            .update(cx, |s, cx| s.focus(w, cx))
    });
    draw(&mut v);
    v.simulate_keystrokes("escape");
    draw(&mut v);
    assert!(v.debug_bounds("mini-friend-3").is_some());
    assert!(v.debug_bounds("mini-xbox-friend-123").is_none());
}

#[gpui_kit::test]
fn friends_mini_short_roster_keeps_window_controls_visible(cx: &mut TestAppContext) {
    setup(cx);
    let (mut v, _) = open_root_window(cx, 295., 365., |w, cx| {
        let mut d = FriendsDialog::new(None, None, None, Source::All, w, cx);
        d.mini = true;
        d.show(
            Friends {
                read_at: None,
                list: (1..=1000)
                    .map(|n| {
                        contact(
                            n,
                            Some(
                                "An exceptionally long title that should never push controls away",
                            ),
                        )
                    })
                    .collect(),
            },
            cx,
        );
        d
    });
    draw(&mut v);
    let footer = v.debug_bounds("mini-settings").unwrap();
    let header = v.debug_bounds("mini-fold").unwrap();
    assert!(footer.bottom() <= px(365.));
    assert!(footer.right() <= px(295.));
    assert!(header.right() <= px(295.));
    assert!(v.debug_bounds("mini-friend-999").is_none());
    click(&mut v, "mini-group-Steam");
    assert!(v.debug_bounds("mini-friend-1").is_none());
    click(&mut v, "mini-group-Steam");
    assert!(v.debug_bounds("mini-friend-1").is_some());
}

#[gpui_kit::test]
fn friends_mini_covers_can_be_disabled_during_a_session(cx: &mut TestAppContext) {
    use irori_core::{GameInfo, Runner};
    use irori_services::{LibrarySnapshot, copies::Grouped};
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };

    setup(cx);
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("game.jpg");
    image::RgbImage::from_pixel(320, 160, image::Rgb([15, 20, 26]))
        .save(&path)
        .unwrap();
    let (mut v, _) = open_root_window(cx, 352., 554., |w, cx| {
        let mut d = FriendsDialog::new(None, None, None, Source::All, w, cx);
        d.mini = true;
        d.show(
            Friends {
                read_at: None,
                list: vec![contact(3, Some("Game"))],
            },
            cx,
        );
        d
    });
    draw(&mut v);
    let row = v.debug_bounds("mini-friend-3").unwrap();
    v.update(|_, cx| {
        let game = GameInfo {
            app_name: "10".into(),
            title: "Game".into(),
            runner: Some(Runner::Steam),
            art_cover: Some(path.to_string_lossy().into_owned()),
            ..Default::default()
        };
        irori_ui::models(cx)
            .library
            .clone()
            .update(cx, |state, cx| {
                state.snapshot = Arc::new(LibrarySnapshot::new(
                    202,
                    Grouped {
                        entries: vec![Arc::new(game)],
                        ..Default::default()
                    },
                    Default::default(),
                ));
                cx.notify();
            });
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        draw(&mut v);
        if v.debug_bounds("mini-art").is_some() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "mini should pick up new local artwork"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(v.debug_bounds("mini-friend-3"), Some(row));
    v.update(|_, cx| {
        irori_ui::models(cx)
            .settings
            .clone()
            .update(cx, |state, cx| {
                Arc::make_mut(&mut state.app).ui.friends_bubble_art = false;
                cx.notify();
            })
    });
    draw(&mut v);
    assert!(v.debug_bounds("mini-art").is_none());
    assert_eq!(v.debug_bounds("mini-friend-3"), Some(row));
}
