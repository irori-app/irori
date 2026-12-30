use super::*;
use crate::view::look::offers_background;
use irori_settings_schema::settings::{LibraryBackground, UiPrefs};

#[test]
fn the_look_menu_offers_a_picture_only_once_one_is_chosen() {
    let mut ui = UiPrefs::default();
    assert!(offers_background(&ui, LibraryBackground::None));
    assert!(offers_background(&ui, LibraryBackground::GameArt));
    assert!(!offers_background(&ui, LibraryBackground::Picture));
    ui.library_background_picture = "/pictures/sky.png".into();
    assert!(offers_background(&ui, LibraryBackground::Picture));
    let ui = UiPrefs {
        library_background: LibraryBackground::Picture,
        ..UiPrefs::default()
    };
    assert!(offers_background(&ui, LibraryBackground::Picture));
}

#[test]
fn rows_scroll_clear_of_the_held_toolbar() {
    let (viewport, inset) = (px(500.), px(50.));
    // Already in view below the toolbar: nothing moves.
    assert_eq!(
        nearest_offset(px(300.), px(100.), px(200.), viewport, inset),
        px(200.)
    );
    // Under the toolbar: moved down to just below it.
    assert_eq!(
        nearest_offset(px(220.), px(100.), px(200.), viewport, inset),
        px(170.)
    );
    // Past the foot: its foot meets the viewport's.
    assert_eq!(
        nearest_offset(px(700.), px(100.), px(200.), viewport, inset),
        px(300.)
    );
    // Near the list's top the offset never goes negative.
    assert_eq!(
        nearest_offset(px(10.), px(100.), px(40.), viewport, inset),
        px(0.)
    );
    // Without a held toolbar, a row's top meets the viewport's.
    assert_eq!(
        nearest_offset(px(220.), px(100.), px(300.), viewport, px(0.)),
        px(220.)
    );
}

#[test]
fn toolbar_clamps_upward_and_downward_overscroll() {
    let row = px(240.);
    // Scrolling up past the top leaves GPUI's raw scroll_y positive until
    // VirtualList prepaint clamps it; the toolbar must stay at `row`.
    let offset = clamped_scroll_offset(px(120.), px(2000.), px(800.));
    assert_eq!(offset, px(0.));
    assert_eq!(toolbar_placement(row, offset), (row, false));

    // Normal scroll between 0 and `row` shifts the toolbar up smoothly.
    let offset = clamped_scroll_offset(px(-90.), px(2000.), px(800.));
    assert_eq!(offset, px(90.));
    assert_eq!(toolbar_placement(row, offset), (px(150.), false));

    // Scrolling past `row` pins the toolbar to the top edge.
    let offset = clamped_scroll_offset(px(-300.), px(2000.), px(800.));
    assert_eq!(offset, px(300.));
    assert_eq!(toolbar_placement(row, offset), (px(0.), true));

    // On a short list that cannot scroll as far as `row`, downward
    // overscroll clamps to the real maximum scroll distance.
    let offset = clamped_scroll_offset(px(-300.), px(860.), px(800.));
    assert_eq!(offset, px(60.));
    assert_eq!(toolbar_placement(row, offset), (px(180.), false));

    // When the entire list fits inside the viewport, downward overscroll
    // stays pinned at 0.
    let offset = clamped_scroll_offset(px(-150.), px(500.), px(800.));
    assert_eq!(offset, px(0.));
    assert_eq!(toolbar_placement(row, offset), (row, false));

    // Before the viewport has been measured, only the top bound clamps.
    assert_eq!(clamped_scroll_offset(px(80.), px(500.), px(0.)), px(0.));
    assert_eq!(clamped_scroll_offset(px(-80.), px(500.), px(0.)), px(80.));
}
