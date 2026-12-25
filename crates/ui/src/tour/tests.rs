use super::*;
use gpui_kit::{bounds, size};

fn window() -> Bounds<Pixels> {
    bounds(point(px(20.), px(20.)), size(px(1000.), px(700.)))
}

#[test]
fn the_card_sits_below_above_or_beside_its_part() {
    let card = size(px(300.), px(150.));
    let gap = px(16.);
    // Room below: under the part, at its left edge.
    let header = bounds(point(px(300.), px(60.)), size(px(600.), px(50.)));
    assert_eq!(
        card_origin(Some(header), card, window(), gap),
        point(px(300.), px(126.))
    );
    // No room below: above it.
    let footer = bounds(point(px(300.), px(600.)), size(px(600.), px(80.)));
    assert_eq!(
        card_origin(Some(footer), card, window(), gap),
        point(px(300.), px(434.))
    );
    // A part as tall as the window: beside it.
    let sidebar = bounds(point(px(20.), px(20.)), size(px(200.), px(700.)));
    assert_eq!(
        card_origin(Some(sidebar), card, window(), gap),
        point(px(236.), px(36.))
    );
    // Kept inside the window on the right.
    let corner = bounds(point(px(950.), px(60.)), size(px(60.), px(30.)));
    assert_eq!(
        card_origin(Some(corner), card, window(), gap).x,
        px(20. + 1000. - 300. - 16.)
    );
    // No part: the window's middle.
    assert_eq!(
        card_origin(None, card, window(), gap),
        point(px(370.), px(295.))
    );
}

#[test]
fn every_step_has_its_own_part() {
    let mut anchors: Vec<&str> = STEPS.iter().map(|s| s.anchor).collect();
    anchors.sort_unstable();
    anchors.dedup();
    assert_eq!(anchors.len(), STEPS.len());
}

#[test]
fn probe_retries_are_bounded() {
    assert!(should_retry_probe(false, 0));
    assert!(should_retry_probe(false, MAX_PROBE_FRAMES - 1));
    assert!(!should_retry_probe(false, MAX_PROBE_FRAMES));
    assert!(!should_retry_probe(true, 0));
}

#[test]
fn shell_bounds_subtracts_non_zero_window_paddings() {
    // Unmaximized Linux window with 20px client-side shadow paddings on all sides:
    // a sidebar drawn at shell-local (0, 34) reports window coordinates (20, 54).
    let paddings = Edges::all(px(20.));
    let window_area = bounds(point(px(20.), px(20.)), size(px(1400.), px(860.)));
    let sidebar_window = bounds(point(px(20.), px(54.)), size(px(240.), px(826.)));

    let shell_area = to_shell_bounds(window_area, paddings);
    let sidebar_shell = to_shell_bounds(sidebar_window, paddings);

    assert_eq!(
        shell_area,
        bounds(point(px(0.), px(0.)), size(px(1400.), px(860.)))
    );
    assert_eq!(
        sidebar_shell,
        bounds(point(px(0.), px(34.)), size(px(240.), px(826.)))
    );

    // Card placement inside shell coordinates must sit right beside the sidebar
    // without adding the 20px shadow padding a second time.
    let origin = card_origin(
        Some(sidebar_shell),
        size(px(300.), px(150.)),
        shell_area,
        px(16.),
    );
    assert_eq!(origin, point(px(256.), px(50.)));

    // Asymmetric paddings (e.g., tiled against the right edge with shadow only on the left).
    let right_tiled = Edges {
        top: px(0.),
        bottom: px(0.),
        left: px(20.),
        right: px(0.),
    };
    assert_eq!(
        to_shell_bounds(
            bounds(point(px(20.), px(34.)), size(px(240.), px(800.))),
            right_tiled,
        ),
        bounds(point(px(0.), px(34.)), size(px(240.), px(800.)))
    );

    // Zero paddings (maximized, server decorations, macOS, Windows): unchanged.
    let plain = bounds(point(px(12.), px(40.)), size(px(200.), px(600.)));
    assert_eq!(to_shell_bounds(plain, Edges::all(px(0.))), plain);
}

#[test]
fn occlude_starts_below_title_bar_on_desktop() {
    assert_eq!(occlude_top_for_route(&Route::Library), TITLE_BAR_HEIGHT);
    assert!(occlude_top_for_route(&Route::Library) > px(0.));
    assert_eq!(occlude_top_for_route(&Route::BigPicture), px(0.));
}
