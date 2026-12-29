use super::*;
use gpui_kit::{WindowButton, WindowButtonLayout, WindowControls};

fn all() -> WindowControls {
    WindowControls::default()
}

#[test]
fn keeps_the_layouts_order_and_only_offered_buttons() {
    let side = [
        Some(WindowButton::Close),
        Some(WindowButton::Minimize),
        Some(WindowButton::Maximize),
    ];
    assert_eq!(
        shown(&side, all()),
        [
            WindowButton::Close,
            WindowButton::Minimize,
            WindowButton::Maximize
        ]
    );
    // A tiling compositor offers neither; close stays.
    let tiling = WindowControls {
        minimize: false,
        maximize: false,
        ..all()
    };
    assert_eq!(shown(&side, tiling), [WindowButton::Close]);
    assert!(shown(&[None, None, None], all()).is_empty());
}

#[test]
fn knows_the_kits_own_arrangement() {
    let kit = WindowButtonLayout {
        left: [None; 3],
        right: [
            Some(WindowButton::Minimize),
            Some(WindowButton::Maximize),
            Some(WindowButton::Close),
        ],
    };
    assert!(is_kits_layout(&kit));
    let gnome = WindowButtonLayout {
        left: [None; 3],
        right: [Some(WindowButton::Close), None, None],
    };
    assert!(!is_kits_layout(&gnome));
    let left = WindowButtonLayout {
        left: [Some(WindowButton::Close), None, None],
        right: [None; 3],
    };
    assert!(!is_kits_layout(&left));
}

#[test]
fn brand_rail_aligns_with_sidebar_across_window_button_layouts() {
    let rem = 18.;
    let expanded_sidebar = sidebar::WIDTH_REM * rem;
    let collapsed_sidebar = sidebar::COLLAPSED_REM * rem;

    // Right-side or server decorations (zero left inset): exact match.
    assert_eq!(brand_rail_width(false, 0., rem), px(expanded_sidebar));
    assert_eq!(brand_rail_width(true, 0., rem), px(collapsed_sidebar));

    // macOS traffic lights (80 px on left): expanded rail ends right on the
    // sidebar border; collapsed rail keeps a clean compact button slot.
    let mac_inset = title_bar_left_inset_px(true, false, true, 0, rem);
    assert_eq!(mac_inset, MACOS_TRAFFIC_LIGHTS_PX);
    assert_eq!(
        f32::from(brand_rail_width(false, mac_inset, rem)) + mac_inset,
        expanded_sidebar
    );
    assert_eq!(
        brand_rail_width(true, mac_inset, rem),
        px(COMPACT_LEFT_RAIL_REM * rem)
    );

    // GNOME with three left window buttons (3 * 34 = 102 px): expanded rail
    // still reaches the sidebar border; collapsed rail stays uncrushed.
    let gnome_left = title_bar_left_inset_px(false, false, false, 3, rem);
    assert_eq!(gnome_left, 3. * f32::from(TITLE_BAR_HEIGHT));
    assert_eq!(
        f32::from(brand_rail_width(false, gnome_left, rem)) + gnome_left,
        expanded_sidebar
    );
    assert_eq!(
        brand_rail_width(true, gnome_left, rem),
        px(COMPACT_LEFT_RAIL_REM * rem)
    );

    // GNOME with a single left button (e.g. split close:minimize = 34 px):
    // expanded rail aligns directly with the sidebar border, collapsed rail
    // never shrinks below `COMPACT_LEFT_RAIL_REM` (keeping the 2.25 rem
    // toggle + focus ring unclipped at 16-18 px) and aligns with the
    // collapsed sidebar once the remaining width exceeds the floor (20+ px).
    let gnome_one_left = title_bar_left_inset_px(false, false, false, 1, rem);
    assert_eq!(gnome_one_left, f32::from(TITLE_BAR_HEIGHT));
    assert_eq!(
        f32::from(brand_rail_width(false, gnome_one_left, rem)) + gnome_one_left,
        expanded_sidebar
    );
    assert_eq!(
        brand_rail_width(true, gnome_one_left, rem),
        px(COMPACT_LEFT_RAIL_REM * rem)
    );
    let large_rem = 20.;
    assert_eq!(
        f32::from(brand_rail_width(true, gnome_one_left, large_rem)) + gnome_one_left,
        sidebar::COLLAPSED_REM * large_rem
    );

    // Fullscreen adds gpui-kit's `pl_3()` inset only when TitleBar is used,
    // never on DesktopTitleBar (e.g. GNOME right-only Close button).
    let kit_fs_inset = title_bar_left_inset_px(false, true, true, 0, rem);
    assert_eq!(kit_fs_inset, 0.75 * rem);
    assert_eq!(
        f32::from(brand_rail_width(false, kit_fs_inset, rem)) + kit_fs_inset,
        expanded_sidebar
    );
    let desktop_fs_inset = title_bar_left_inset_px(false, true, false, 0, rem);
    assert_eq!(desktop_fs_inset, 0.);
    assert_eq!(
        brand_rail_width(false, desktop_fs_inset, rem),
        px(expanded_sidebar)
    );

    // Small zoom (12 px rem) with three left buttons clamps to minimum so
    // the wordmark and collapse button never clip.
    let small_rem = 12.;
    assert_eq!(
        brand_rail_width(false, gnome_left, small_rem),
        px(MIN_EXPANDED_RAIL_REM * small_rem)
    );
}

#[test]
fn right_controls_divider_only_shows_when_kit_draws_right_buttons() {
    assert!(!has_kit_right_controls(true, false, true));
    assert!(has_kit_right_controls(false, true, true));
    assert!(!has_kit_right_controls(false, true, false));
    assert!(has_kit_right_controls(false, false, false));
}
