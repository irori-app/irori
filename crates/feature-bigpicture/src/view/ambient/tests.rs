use super::*;

#[test]
fn fits_all_video_ratios_inside_card_bounds() {
    let (w16, h16) = fit_box(40.0, 20.0, 16.0 / 9.0);
    assert!((w16 / h16 - 16.0 / 9.0).abs() < 0.001);
    assert!(w16 <= 40.01 && h16 <= 20.01);

    let (w43, h43) = fit_box(40.0, 20.0, 4.0 / 3.0);
    assert!((w43 / h43 - 4.0 / 3.0).abs() < 0.001);
    assert!((h43 - 20.0).abs() < 0.001);

    let (w34, h34) = fit_box(40.0, 20.0, 3.0 / 4.0);
    assert!((w34 - 15.0).abs() < 0.001);
    assert!((h34 - 20.0).abs() < 0.001);

    let (wn, hn) = fit_box(16.0, 20.0, 16.0 / 9.0);
    assert!((wn - 16.0).abs() < 0.001);
    assert!((hn - 9.0).abs() < 0.001);
}

#[test]
fn right_anchors_backdrop_only_when_screen_is_wider_than_video() {
    // 16:9 video on 16:9 screen -> full-bleed (None).
    assert_eq!(backdrop_preview_width(1920.0, 1080.0, 16.0 / 9.0), None);
    // 16:9 video on 16:10 Steam Deck -> full-bleed (None).
    assert_eq!(backdrop_preview_width(1280.0, 800.0, 16.0 / 9.0), None);
    // 16:9 video on 21:9 ultrawide -> right-anchored 1920px wide.
    let uw = backdrop_preview_width(2560.0, 1080.0, 16.0 / 9.0).unwrap();
    assert!((uw - 1920.0).abs() < 1.0);
    // 4:3 retro video on 16:9 (Wall/Library) -> right-anchored 1440px wide.
    let retro = backdrop_preview_width(1920.0, 1080.0, 4.0 / 3.0).unwrap();
    assert!((retro - 1440.0).abs() < 1.0);
}

#[test]
fn theater_dim_applies_only_to_cinema_and_shelves_backdrop_video() {
    assert!(should_theater_dim(
        Tab::Home,
        HomeLayout::Cinema,
        HomeFocus::Games,
        false,
        true
    ));
    assert!(should_theater_dim(
        Tab::Home,
        HomeLayout::Shelves,
        HomeFocus::Games,
        false,
        true
    ));
    assert!(!should_theater_dim(
        Tab::Home,
        HomeLayout::Wall,
        HomeFocus::Games,
        false,
        true
    ));
    assert!(!should_theater_dim(
        Tab::Home,
        HomeLayout::Compact,
        HomeFocus::Games,
        false,
        true
    ));
    assert!(!should_theater_dim(
        Tab::Home,
        HomeLayout::Spotlight,
        HomeFocus::Games,
        false,
        true
    ));
    assert!(!should_theater_dim(
        Tab::Library,
        HomeLayout::Cinema,
        HomeFocus::Games,
        false,
        true
    ));
    assert!(!should_theater_dim(
        Tab::Home,
        HomeLayout::Cinema,
        HomeFocus::ShelfBar,
        false,
        true
    ));
    assert!(!should_theater_dim(
        Tab::Home,
        HomeLayout::Cinema,
        HomeFocus::Games,
        true,
        true
    ));
    assert!(!should_theater_dim(
        Tab::Home,
        HomeLayout::Cinema,
        HomeFocus::Games,
        false,
        false
    ));
}

thread_local! {
    static TEST_PREVIEW_FRAME: std::cell::RefCell<Option<(GameId, Arc<RenderImage>)>> =
        const { std::cell::RefCell::new(None) };
}

pub(super) fn test_preview_frame(id: &GameId) -> Option<Arc<RenderImage>> {
    TEST_PREVIEW_FRAME.with(|slot| {
        slot.borrow()
            .as_ref()
            .filter(|(gid, _)| gid == id)
            .map(|(_, f)| f.clone())
    })
}

fn set_test_preview_frame(frame: Option<(GameId, Arc<RenderImage>)>) {
    TEST_PREVIEW_FRAME.with(|slot| *slot.borrow_mut() = frame);
}

fn synthetic_frame(w: u32, h: u32) -> Arc<RenderImage> {
    let img = image::RgbaImage::new(w, h);
    Arc::new(RenderImage::new(vec![image::Frame::new(img)]))
}

struct TestPreviewGuard;

impl Drop for TestPreviewGuard {
    fn drop(&mut self) {
        set_test_preview_frame(None);
    }
}

fn install_test_frame(id: GameId, w: u32, h: u32) -> (Arc<RenderImage>, TestPreviewGuard) {
    let frame = synthetic_frame(w, h);
    set_test_preview_frame(Some((id, frame.clone())));
    (frame, TestPreviewGuard)
}

#[test]
fn hd_widescreen_and_small_window_gate_matches_spec() {
    let hd_win = Some((1920, 1080));
    // HD widescreen clips (720p, 1080p, 21:9 HD) qualify for backdrop playback.
    for (w, h) in [
        (1920, 1080),
        (1280, 720),
        (2560, 1080),
        (1280, 544),
        (1920, 804),
    ] {
        assert!(
            backdrop_qualifies_size(w, h, hd_win),
            "{w}x{h} should qualify for HD backdrop"
        );
        let frame = synthetic_frame(w, h);
        assert!(is_widescreen_frame(&frame, hd_win));
    }

    // All < 720p retro/handheld clips and non-widescreen clips stay in a proportional card.
    for (w, h) in [
        (480, 272), // PSP
        (640, 480), // 4:3
        (320, 240), // SNES 4:3
        (240, 160), // GBA 3:2
        (160, 144), // GB 10:9
        (240, 320), // tate 3:4
        (1080, 1920),
    ] {
        assert!(
            !backdrop_qualifies_size(w, h, hd_win),
            "{w}x{h} should route to proportional card"
        );
        let frame = synthetic_frame(w, h);
        assert!(!is_widescreen_frame(&frame, hd_win));
    }

    // Small resized desktop window (< 720px tall): an HD trailer capped to the window
    // stays in backdrop, while a native 480x272 PSP clip stays in a proportional card.
    let small_win = Some((960, 540));
    assert!(backdrop_qualifies_size(960, 540, small_win));
    assert!(!backdrop_qualifies_size(480, 272, small_win));
    assert!(!backdrop_qualifies_size(0, 0, hd_win));
}

#[test]
fn proportional_card_sizes_scale_strictly_with_video_resolution() {
    let (max_w, max_h) = (50.0, 36.0);
    let (w_gb, h_gb) = proportional_card_size(160, 144, max_w, max_h);
    let (w_gba, h_gba) = proportional_card_size(240, 160, max_w, max_h);
    let (w_snes, h_snes) = proportional_card_size(320, 240, max_w, max_h);
    let (w_psp, h_psp) = proportional_card_size(480, 272, max_w, max_h);
    let (w_480, h_480) = proportional_card_size(640, 480, max_w, max_h);

    // Strictly monotonic by both width and area: 160x144 < 240x160 < 320x240 < 480x272 < 640x480 <= max_box.
    assert!(w_gb < w_gba && w_gba < w_snes && w_snes < w_psp && w_psp < w_480);
    assert!(w_gb * h_gb < w_gba * h_gba);
    assert!(w_gba * h_gba < w_snes * h_snes);
    assert!(w_snes * h_snes < w_psp * h_psp);
    assert!(w_psp * h_psp < w_480 * h_480);
    assert!(w_480 <= max_w + 0.01 && h_480 <= max_h + 0.01);

    // Exact aspect ratio preserved and couch floor (>= 14 rem longest side) enforced for tiny clips.
    assert!((w_psp / h_psp - 480.0 / 272.0).abs() < 0.01);
    let (w_tiny, h_tiny) = proportional_card_size(96, 64, max_w, max_h);
    assert!((w_tiny.max(h_tiny) - 14.0).abs() < 0.01);

    // >= 720p clips fill up to the available box (used in Compact/Spotlight).
    let (w_hd, h_hd) = proportional_card_size(1280, 720, max_w, max_h);
    assert!((w_hd - max_w).abs() < 0.01 && h_hd <= max_h + 0.01);
}

#[test]
fn backdrop_preview_width_right_anchors_retro_and_ultrawide_ratios() {
    let uw_43 = backdrop_preview_width(2560.0, 1080.0, 4.0 / 3.0).unwrap();
    assert!((uw_43 - 1440.0).abs() < 1.0);
    let gba = backdrop_preview_width(1920.0, 1080.0, 3.0 / 2.0).unwrap();
    assert!((gba - 1620.0).abs() < 1.0);
    assert_eq!(backdrop_preview_width(1920.0, 1080.0, 480.0 / 272.0), None);
}

#[gpui_kit::test]
fn dock_places_psp_and_4x3_clips_in_stage_beside_info_above_covers_and_hd_in_backdrop(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::theme::CoverShape;
    use gpui_kit::{VisualTestContext, px};

    let (_guard, _power, handle, view) =
        super::super::pass2_tests::open_at_size(cx, 1920.0, 1080.0, vec![]);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let game_id = vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.look.layout = HomeLayout::Dock;
            v.look.theme.covers.shape = CoverShape::Portrait;
            cx.notify();
            v.tab_game().expect("focused game").id()
        })
    });

    // PSP 480x272 and 4:3 retro clips play in the stage above the Dock strip beside info,
    // never inside the portrait cover tile and never stretched to 1080p backdrop.
    for (w, h) in [(480, 272), (640, 480), (320, 240)] {
        let (frame, _frame_guard) = install_test_frame(game_id.clone(), w, h);
        vcx.update(|win, cx| {
            view.update(cx, |v, cx| {
                assert!(
                    !v.backdrop_handles_frame(&frame),
                    "Dock should route {w}x{h} to proportional stage card"
                );
                cx.notify();
            });
            win.refresh();
            let _ = win.draw(cx);
        });
        let stage = vcx
            .debug_bounds("bp-dock-stage")
            .expect("Dock preview stage rendered");
        let info = vcx
            .debug_bounds("bp-dock-info")
            .expect("Dock left info rendered");
        let card = vcx
            .debug_bounds("bp-hybrid-preview-card")
            .expect("Dock proportional preview card rendered");
        let strip = vcx
            .debug_bounds("bp-dock-strip")
            .expect("Dock cover strip rendered");
        assert!(
            info.right() <= card.left() + px(1.0),
            "{w}x{h}: Dock info ({info:?}) overlapped card ({card:?})"
        );
        assert!(
            card.bottom() <= strip.top() + px(1.0),
            "{w}x{h}: Dock card ({card:?}) overlapped cover strip ({strip:?})"
        );
        assert!(
            card.top() >= stage.top() - px(1.0) && card.bottom() <= stage.bottom() + px(1.0),
            "{w}x{h}: Dock card ({card:?}) escaped stage ({stage:?})"
        );
    }

    // YouTube 1920x1080 HD trailer routes to backdrop with Theater Dim and no stage card.
    let (hd, _hd_guard) = install_test_frame(game_id, 1920, 1080);
    vcx.update(|win, cx| {
        view.update(cx, |v, cx| {
            assert!(v.backdrop_handles_frame(&hd));
            assert!(v.theater_dim_active(cx));
            cx.notify();
        });
        win.refresh();
        let _ = win.draw(cx);
    });
    assert!(vcx.debug_bounds("bp-hybrid-preview-card").is_none());
}

#[gpui_kit::test]
fn cinema_hybrid_card_never_overlaps_info_and_stays_inside_band(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{VisualTestContext, px};

    for (vw, vh) in [(1280.0, 800.0), (1920.0, 1080.0)] {
        let (_guard, _power, handle, view) =
            super::super::pass2_tests::open_at_size(cx, vw, vh, vec![]);
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let game_id = vcx.update(|_, cx| {
            view.update(cx, |v, cx| {
                v.look.layout = HomeLayout::Cinema;
                cx.notify();
                v.tab_game().expect("focused game").id()
            })
        });
        for (w, h) in [(480, 272), (240, 320)] {
            let (_frame, _frame_guard) = install_test_frame(game_id.clone(), w, h);
            vcx.update(|win, cx| {
                view.update(cx, |_, cx| cx.notify());
                win.refresh();
                let _ = win.draw(cx);
            });
            let band = vcx
                .debug_bounds("bp-cinema-band")
                .expect("Cinema band rendered");
            let info = vcx
                .debug_bounds("bp-cinema-info")
                .expect("Cinema info column rendered");
            let card = vcx
                .debug_bounds("bp-hybrid-preview-card")
                .expect("Cinema proportional hybrid card rendered");
            assert!(
                info.right() <= card.left() + px(1.0),
                "{vw}x{vh} ({w}x{h}): Cinema info ({info:?}) overlapped card ({card:?})"
            );
            assert!(
                card.top() >= band.top() - px(1.0) && card.bottom() <= band.bottom() + px(1.0),
                "{vw}x{vh} ({w}x{h}): Cinema card ({card:?}) overflowed band ({band:?})"
            );
        }
    }
}

#[gpui_kit::test]
fn shelves_and_wall_center_retro_card_in_stage_overlay_with_theater_dim(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{VisualTestContext, px};

    for (layout, root_sel) in [
        (HomeLayout::Shelves, "bp-shelves-root"),
        (HomeLayout::Wall, "bp-wall"),
        (HomeLayout::Tiles, "bp-tiles"),
    ] {
        let (_guard, _power, handle, view) =
            super::super::pass2_tests::open_at_size(cx, 1920.0, 1080.0, vec![]);
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let game_id = vcx.update(|_, cx| {
            view.update(cx, |v, cx| {
                v.look.layout = layout;
                cx.notify();
                v.tab_game().expect("focused game").id()
            })
        });

        // < 720p ScreenScraper clip renders as centered stage overlay with Theater Dim.
        let (retro, _rguard) = install_test_frame(game_id.clone(), 480, 272);
        vcx.update(|win, cx| {
            view.update(cx, |v, cx| {
                assert!(!v.backdrop_handles_frame(&retro));
                assert!(v.theater_dim_active(cx));
                cx.notify();
            });
            win.refresh();
            let _ = win.draw(cx);
        });
        let root = vcx
            .debug_bounds(root_sel)
            .unwrap_or_else(|| panic!("{layout:?} root rendered"));
        let card = vcx
            .debug_bounds("bp-hybrid-preview-card")
            .unwrap_or_else(|| panic!("{layout:?} centered stage card rendered"));
        assert!(
            card.left() >= root.left() - px(1.0)
                && card.right() <= root.right() + px(1.0)
                && card.top() >= root.top() - px(1.0)
                && card.bottom() <= root.bottom() + px(1.0),
            "{layout:?}: stage card ({card:?}) escaped root ({root:?})"
        );

        // HD 1920x1080 clip plays in the backdrop with no stage overlay card.
        let (hd, _hd_guard) = install_test_frame(game_id, 1920, 1080);
        vcx.update(|win, cx| {
            view.update(cx, |v, cx| {
                assert!(v.backdrop_handles_frame(&hd));
                cx.notify();
            });
            win.refresh();
            let _ = win.draw(cx);
        });
        assert!(
            vcx.debug_bounds("bp-stage-preview-overlay").is_none(),
            "{layout:?}: HD clip should use backdrop, not stage overlay"
        );
    }
}

#[gpui_kit::test]
fn crossbar_vertical_hybrid_card_stays_within_detail_bounds_at_720p(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{VisualTestContext, px};

    let (_guard, _power, handle, view) =
        super::super::pass2_tests::open_at_size(cx, 1280.0, 720.0, vec![]);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let game_id = vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.look.layout = HomeLayout::Crossbar;
            cx.notify();
            v.tab_game().expect("focused game").id()
        })
    });
    for (w, h) in [(480, 272), (240, 320)] {
        let (_frame, _fguard) = install_test_frame(game_id.clone(), w, h);
        vcx.update(|win, cx| {
            view.update(cx, |_, cx| cx.notify());
            win.refresh();
            let _ = win.draw(cx);
        });
        let detail = vcx
            .debug_bounds("bp-crossbar-detail")
            .expect("Crossbar detail pane rendered");
        let card = vcx
            .debug_bounds("bp-hybrid-preview-card")
            .expect("Crossbar proportional hybrid card rendered");
        assert!(
            card.bottom() <= detail.bottom() + px(1.0) && card.right() <= detail.right() + px(1.0),
            "{w}x{h}: Crossbar card ({card:?}) clipped outside detail pane ({detail:?})"
        );
    }
}
