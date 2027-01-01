use super::*;

#[test]
fn the_selected_game_takes_the_shape_of_the_view() {
    assert_eq!(
        panel_for(LibraryLayout::Focus, false),
        Some(GamePanel::Focus)
    );
    assert_eq!(
        panel_for(LibraryLayout::Focus, true),
        Some(GamePanel::Focus)
    );
    assert_eq!(
        panel_for(LibraryLayout::Grid, true),
        Some(GamePanel::Drawer)
    );
    assert_eq!(panel_for(LibraryLayout::Grid, false), None);
    // The list opens pages; it has no drawer.
    assert_eq!(panel_for(LibraryLayout::List, true), None);
    assert_eq!(KEPT, 1);
}
