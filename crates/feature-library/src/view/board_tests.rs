use super::*;
impl LibraryView {
    /// Picked games in display order, and whether selection mode is on.
    pub(crate) fn selection_state(&self) -> (Vec<String>, bool) {
        let picked = self.selection.games(&self.frame.games);
        (
            picked.iter().map(|g| g.title.clone()).collect(),
            self.selection.is_active(),
        )
    }

    pub(crate) fn click_for_test(
        &mut self,
        id: &GameId,
        modifiers: gpui_kit::Modifiers,
        count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.click_game(id, modifiers, count, window, cx)
    }

    pub(crate) fn hover_for_test(&mut self, id: &GameId, hovered: bool, cx: &mut Context<Self>) {
        self.set_hovered(id, hovered, cx)
    }

    /// Scroll `y` down from the top, as the wheel would.
    pub(crate) fn scroll_for_test(&mut self, y: Pixels, cx: &mut Context<Self>) {
        use gpui_kit::point;
        self.scroll.set_offset(point(px(0.), -y));
        cx.notify();
    }

    /// Forget the selected game, as a fresh library has none.
    pub(crate) fn clear_focus_for_test(&mut self, cx: &mut Context<Self>) {
        self.focused = None;
        self.focused_ix = None;
        cx.notify();
    }

    /// Switch views without remembering it (tests share one settings file).
    pub(crate) fn show_layout_for_test(&mut self, layout: LibraryLayout, cx: &mut Context<Self>) {
        self.layout = layout;
        self.scroll_to_focused();
        cx.notify();
    }

    /// Whether the view tabs strip is shown.
    pub(crate) fn view_tabs_shown(&self) -> bool {
        self.ui_prefs.library_quick_controls
    }

    /// Cached counts for the preset and saved-view tabs.
    pub(crate) fn chip_counts(&self) -> &crate::chips::ChipCountMap {
        &self.frame.chip_counts
    }
    /// Turn the header's quick controls on or off without saving it (tests
    /// share one settings file).
    pub(crate) fn set_quick_controls_for_test(&mut self, on: bool, cx: &mut Context<Self>) {
        self.ui_prefs.library_quick_controls = on;
        cx.notify();
    }

    /// Turn opening the drawer on a click on or off without saving it
    /// (tests share one settings file).
    pub(crate) fn set_open_details_for_test(&mut self, on: bool, cx: &mut Context<Self>) {
        self.ui_prefs.library_open_details_on_select = on;
        cx.notify();
    }

    /// Follow the window's width with the view, or stop, without saving it
    /// (tests share one settings file).
    pub(crate) fn set_auto_layout_for_test(&mut self, on: bool, cx: &mut Context<Self>) {
        self.ui_prefs.library_auto_layout = on;
        self.auto_wide = None;
        cx.notify();
    }

    /// The view shown, whether the drawer is open, and its width in rem.
    pub(crate) fn view_state(&self, window: &Window) -> (LibraryLayout, bool, f32) {
        (
            self.layout,
            self.panels.drawer_open,
            self.drawer_rem(window),
        )
    }

    /// The list's scroll offset (down from the top), the content height its
    /// scrollbar knows, the height of every item laid end to end, and the
    /// height of the list's viewport.
    pub(crate) fn scroll_state(&self) -> (Pixels, Pixels, Pixels, Pixels) {
        use gpui_kit::component::scroll::ScrollbarHandle as _;
        let items = self
            .frame
            .sizes
            .iter()
            .fold(px(0.), |sum, size| sum + size.height);
        (
            -self.scroll.offset().y,
            self.scroll.content_size().height,
            items,
            self.scroll.viewport_bounds().size.height,
        )
    }

    pub(crate) fn grid_focus_handle(&self) -> FocusHandle {
        self.grid_focus.clone()
    }

    pub(crate) fn search_focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.focus_handle(cx)
    }

    pub(crate) fn current_cover_shape(&self) -> CoverShape {
        self.cover_shape
    }

    pub(crate) fn current_emulated_physical_media(&self) -> bool {
        self.emulated_physical_media
    }

    pub(crate) fn visible_card_options(
        &self,
    ) -> (
        irori_settings_schema::settings::CoverCaption,
        ListRowSize,
        f32,
        usize,
    ) {
        (
            self.frame.caption,
            self.frame.row_size,
            self.frame.metrics.list_row_rem,
            self.frame.games.len(),
        )
    }

    pub(crate) fn current_list_row_size(&self) -> ListRowSize {
        self.list_row_size
    }

    pub(crate) fn current_tile_rem(&self) -> f32 {
        self.tile_rem
    }

    pub(crate) fn grid_body_for_test(&self, rem: Pixels) -> (f32, f32) {
        (self.viewport.width / rem, self.frame.metrics.tile_rem)
    }

    pub(crate) fn grid_columns_for_test(&self) -> usize {
        self.frame.metrics.columns
    }

    pub(crate) fn layout_for_test(&self) -> LibraryLayout {
        self.layout
    }

    pub(crate) fn set_layout_for_test(&mut self, layout: LibraryLayout, cx: &mut Context<Self>) {
        self.layout = layout;
        cx.notify();
    }
}
