use super::*;

#[test]
fn each_shape_shows_its_own_art_and_falls_back() {
    let mut game = GameInfo {
        art_cover: Some("box".into()),
        art_square: Some("square".into()),
        art_wide: Some("wide".into()),
        art_background: Some("hero".into()),
        ..Default::default()
    };
    assert_eq!(cover_art_for(&game, CoverShape::Portrait), Some("box"));
    assert_eq!(cover_art_for(&game, CoverShape::Square), Some("square"));
    assert_eq!(cover_art_for(&game, CoverShape::Banner), Some("wide"));
    game.art_wide = None;
    assert_eq!(cover_art_for(&game, CoverShape::Banner), Some("hero"));
    game.art_square = None;
    game.art_background = None;
    assert_eq!(cover_art_for(&game, CoverShape::Square), Some("box"));
    assert_eq!(cover_art_for(&game, CoverShape::Banner), Some("box"));
    game.art_square = Some(String::new());
    assert_eq!(cover_art_for(&game, CoverShape::Square), Some("box"));
    game.art_cover = None;
    assert_eq!(cover_art_for(&game, CoverShape::Portrait), None);
}

#[test]
fn mismatched_emulated_boxes_contain_while_tall_boxes_cover() {
    let portrait = CoverShape::Portrait.ratio(); // 1.5
    // Horizontal N64/SNES box (~0.70) and square PS1/GB case (1.0) should not crop.
    assert!(should_contain_emulated_cover(portrait, 0.70));
    assert!(should_contain_emulated_cover(portrait, 1.0));
    // Tall PS2/GameCube/Switch covers (~1.38..1.60) fill cleanly with Cover.
    assert!(!should_contain_emulated_cover(portrait, 1.40));
    assert!(!should_contain_emulated_cover(portrait, 1.50));
    // Invalid inputs never trigger contain.
    assert!(!should_contain_emulated_cover(portrait, 0.0));
    assert!(!should_contain_emulated_cover(portrait, f32::NAN));
}

#[gpui_kit::test]
fn banner_mini_card_system_cover_keeps_title_inside_card_bounds(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{
        AppContext as _, Bounds, Context, IntoElement, Render, Window, WindowBounds, WindowOptions,
        px, size,
    };

    struct MiniCardView(Arc<GameInfo>);
    impl Render for MiniCardView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().debug_selector(|| "mini-card-outer".into()).child(
                GameCover::new(self.0.clone())
                    .shape(CoverShape::Banner)
                    .width(rems(5.8)),
            )
        }
    }

    cx.update(gpui_kit::init);
    let game = Arc::new(GameInfo {
        runner: Some(irori_core::Runner::Emulation),
        app_name: "ps2-irori".into(),
        title: "Irori".into(),
        system: Some("ps2".into()),
        ..Default::default()
    });
    let (handle, _) = cx.update(|cx| {
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(640.), px(480.)),
                cx,
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(opts, cx, |w, cx| {
            w.set_rem_size(px(18.));
            cx.new(|_| MiniCardView(game))
        })
        .expect("open cover test window")
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    let card = vcx
        .debug_bounds("mini-card-outer")
        .expect("mini card rendered");
    let title = vcx
        .debug_bounds("cover-placeholder-title")
        .expect("placeholder title rendered");
    assert!(
        title.bottom() <= card.bottom() + px(0.5),
        "mini-card title {title:?} clipped past card bottom {card:?}"
    );
}

#[test]
fn emulated_box_size_adapts_landscape_square_and_portrait_within_limits() {
    let (n64_w, n64_h) = emulated_box_size_for_aspect(0.72, 6.2, 9.2, 9.3);
    assert!(
        n64_w > n64_h,
        "N64 box must stay horizontal: {n64_w}x{n64_h}"
    );
    assert!(n64_w <= 9.21 && n64_h <= 9.31);

    let (psx_w, psx_h) = emulated_box_size_for_aspect(1.0, 6.2, 9.2, 9.3);
    assert!(
        (psx_w - psx_h).abs() < 0.01,
        "PS1 box must stay square: {psx_w}x{psx_h}"
    );

    let (sw_w, sw_h) = emulated_box_size_for_aspect(1.62, 6.2, 9.2, 9.3);
    assert!(
        sw_h > sw_w && sw_h <= 9.31,
        "Switch box must stay clamped portrait: {sw_w}x{sw_h}"
    );
    assert!(should_contain_emulated_cover(1.5, 0.72));
    assert!(!should_contain_emulated_cover(1.5, 1.48));
}
