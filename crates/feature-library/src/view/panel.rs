//! The selected game beside the covers: the grid's drawer and the Focus
//! view's page. Both show the game feature's own page, reached through
//! [`irori_ui::hooks::game_panel`] so the library doesn't depend on it.
//!
//! Views are made when a game is selected and kept for the last few games,
//! so stepping back and forth is instant; keyboard steps wait for the keys to
//! rest before a new one is made. A new game crossfades in over the last.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, DragMoveEvent, Empty, Entity,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, Window, div, px, rems,
};
use irori_core::GameId;
use irori_settings_schema::settings::{FocusSidebarMode, LibraryLayout, UiPrefs};
use irori_ui::art::{GAME_PAGE_IMAGE_BUDGET_BYTES, LruImageCache};
use irori_ui::components::{EmptyState, GameCover};
use irori_ui::hooks::GamePanel;
use irori_ui::i18n::t;
use irori_ui::panel_deck::{PANEL_LEAVE_SETTLE, PanelDeck};
use irori_ui::style::{KeyboardFocusable as _, reduce_motion};
use irori_ui::theme::UiColors;

use super::{LibraryView, persist_ui};
use crate::layouts;

/// Views kept for the active shape, newest last.
const KEPT: usize = 1;
/// How long the keyboard must rest on a game before its view is made.
const SETTLE: Duration = Duration::from_millis(140);
/// Width of the drawer's grab handle, in pixels.
const HANDLE_PX: f32 = 6.0;
/// Width of the dedicated Focus divider hit target, in pixels.
const FOCUS_HANDLE_PX: f32 = 8.0;
/// How far the drawer slides in from the window's edge as it opens, in
/// pixels.
const DRAWER_SLIDE_PX: f32 = 12.0;
/// How long the drawer waits after a resize before saving its width.
const SAVE_AFTER: Duration = Duration::from_millis(400);

/// The drag payload of the drawer's edge.
#[derive(Clone)]
pub(super) struct DrawerResize;

/// The drag payload of the Focus view's column edge.
#[derive(Clone)]
pub(super) struct FocusResize;

/// The views of selected games and the drawer's state.
pub(crate) struct Panels {
    deck: PanelDeck<GameId, GamePanel>,
    image_cache: Option<Entity<LruImageCache>>,
    /// A selection waiting for the keyboard to rest.
    settling: Option<Task<()>>,
    /// Whether the grid's drawer is open.
    pub drawer_open: bool,
    /// Counts the drawer's openings, naming each slide in.
    drawer_opened: usize,
    /// The drawer's requested width, in rem (kept within limits when drawn).
    pub drawer_rem: f32,
    saving: Option<Task<()>>,
}

impl Panels {
    pub fn new(drawer_rem: f32) -> Self {
        Self {
            deck: PanelDeck::default(),
            image_cache: None,
            settling: None,
            drawer_open: false,
            drawer_opened: 0,
            drawer_rem,
            saving: None,
        }
    }

    /// The game whose view is shown, if any.
    pub fn shown_game(&self) -> Option<&GameId> {
        self.deck.shown_key()
    }

    #[cfg(test)]
    pub(crate) fn slot_ids_for_test(&self) -> (Option<SharedString>, Option<SharedString>) {
        self.deck.slot_ids()
    }

    #[cfg(test)]
    pub(crate) fn has_image_cache_for_test(&self) -> bool {
        self.image_cache.is_some()
    }

    fn clear_cache(&mut self, window: Option<&mut Window>, cx: &mut App) {
        if let Some(cache) = self.image_cache.take() {
            cache.update(cx, |c, cx| c.clear(window, cx));
        }
    }

    /// Release kept and active game panel views when leaving the Library route.
    pub fn clear_views(&mut self, window: Option<&mut Window>, cx: &mut App) {
        self.settling = None;
        self.deck.clear_all();
        self.clear_cache(window, cx);
    }
}

/// Which shape the selected game takes in `layout`, if any.
fn panel_for(layout: LibraryLayout, drawer_open: bool) -> Option<GamePanel> {
    match layout {
        LibraryLayout::Focus => Some(GamePanel::Focus),
        LibraryLayout::Grid if drawer_open => Some(GamePanel::Drawer),
        _ => None,
    }
}

impl LibraryView {
    /// The shape the selected game takes now, if any.
    pub(super) fn panel_kind(&self) -> Option<GamePanel> {
        panel_for(self.layout, self.panels.drawer_open)
    }

    /// Show the focused game in the drawer or Focus page: at once after a
    /// click, after the keys rest when `settle` (arrow keys held down step
    /// through many games).
    pub(super) fn show_focused(
        &mut self,
        settle: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.panel_kind().is_none() {
            return;
        }
        if !settle {
            self.panels.settling = None;
            self.sync_panel(window, cx);
            return;
        }
        self.panels.settling = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            this.update_in(cx, |this, window, cx| {
                this.panels.settling = None;
                this.sync_panel(window, cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// Make the shown view match the focused game and the current view.
    /// Cheap when nothing changed; called every frame.
    pub(super) fn sync_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kind) = self.panel_kind() else {
            self.panels.clear_views(Some(window), cx);
            return;
        };
        // While the keys are moving, the last game stays on screen.
        if self.panels.settling.is_some() {
            return;
        }
        let Some(id) = self.focused.clone() else {
            self.panels.deck.clear_shown();
            return;
        };
        if self.panels.deck.is_showing(&id, kind) {
            return;
        }
        let view = match self.panels.deck.take_kept(&id, kind) {
            Some(view) => view,
            None => {
                let cache = self
                    .panels
                    .image_cache
                    .get_or_insert_with(|| {
                        LruImageCache::with_budget(48, GAME_PAGE_IMAGE_BUDGET_BYTES, cx)
                    })
                    .clone();
                match irori_ui::hooks::game_panel(id.clone(), kind, Some(cache), window, cx) {
                    Some(view) => view,
                    None => {
                        // Without the game feature (tests) the cover stands in.
                        self.panels.deck.clear_shown();
                        return;
                    }
                }
            }
        };
        let suffix = SharedString::from(id.key());
        let reduce = reduce_motion(cx);
        if let Some(fade) = self
            .panels
            .deck
            .activate(id, kind, suffix, view, KEPT, reduce)
        {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(PANEL_LEAVE_SETTLE).await;
                this.update(cx, |this, cx| {
                    if this.panels.deck.finish_leave(fade) {
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
    }

    /// Open the grid's drawer on the focused game.
    pub(super) fn open_drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.panels.drawer_open {
            self.panels.drawer_open = true;
            self.panels.drawer_opened += 1;
            cx.notify();
        }
        self.show_focused(false, window, cx);
    }

    /// Close the grid's drawer; `true` when it was open.
    pub(super) fn close_drawer(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.panels.drawer_open {
            return false;
        }
        self.panels.drawer_open = false;
        self.panels.deck.clear_shape(GamePanel::Drawer);
        self.panels.clear_cache(None, cx);
        cx.notify();
        true
    }

    fn viewport_rem(&self, window: &Window) -> f32 {
        f32::from(self.viewport.width) / f32::from(window.rem_size())
    }

    fn save_panel_pref(
        &mut self,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut UiPrefs) + Send + 'static,
    ) {
        self.panels.saving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_AFTER).await;
            this.update(cx, |this, cx| {
                this.panels.saving = None;
                persist_ui(cx, apply);
            })
            .ok();
        }));
    }

    /// Set the drawer's width (kept within its limits when drawn) and save
    /// it once the resizing stops.
    fn resize_drawer(&mut self, rem: f32, window: &mut Window, cx: &mut Context<Self>) {
        let width = layouts::drawer_width(rem, self.viewport_rem(window));
        if (width - self.panels.drawer_rem).abs() < 0.05 {
            return;
        }
        self.panels.drawer_rem = width;
        cx.notify();
        self.save_panel_pref(cx, move |ui| ui.library_drawer_width = width);
    }

    /// The drawer's width now, in rem.
    pub(super) fn drawer_rem(&self, window: &Window) -> f32 {
        layouts::drawer_width(self.panels.drawer_rem, self.viewport_rem(window))
    }

    /// The shown view crossfading in over the one leaving; the selected
    /// game's cover and title without the game feature.
    fn render_shown(&self, kind: GamePanel, cx: &mut Context<Self>) -> AnyElement {
        let Some(shown_id) = self.panels.shown_game() else {
            return self.render_stand_in(cx);
        };
        let opaque_entering = kind == GamePanel::Drawer
            && (self.ui_prefs.library_info_panel_solid
                || irori_ui::theme::reduce_transparency(cx)
                || !irori_ui::glass::current(cx).is_translucent()
                || self
                    .game(shown_id, cx)
                    .is_some_and(|g| g.hero_art().is_some()));
        let Some((leaving, entering)) = self.panels.deck.render_layers(opaque_entering) else {
            return self.render_stand_in(cx);
        };
        div()
            .id(match kind {
                GamePanel::Focus => "library-focus-page",
                GamePanel::Drawer => "library-drawer-page",
            })
            .relative()
            .size_full()
            .children(leaving)
            .child(entering)
            .into_any_element()
    }

    /// The selected game's cover and title, where the game page can't be
    /// shown (no game feature), or nothing selected yet.
    fn render_stand_in(&self, cx: &mut Context<Self>) -> AnyElement {
        let game = self.focused.as_ref().and_then(|id| self.game(id, cx));
        match game {
            Some(game) => v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_4()
                .p_6()
                .child(GameCover::new(game.clone()).width(rems(12.)))
                .child(
                    div()
                        .max_w_full()
                        .text_lg()
                        .font_semibold()
                        .truncate()
                        .child(game.title.clone()),
                )
                .into_any_element(),
            None => EmptyState::new(IconName::LayoutPanelLeft, t("library.focus.empty"))
                .into_any_element(),
        }
    }

    /// The Focus view's page beside the covers.
    pub(super) fn render_focus_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        div()
            .debug_selector(|| "library-focus-page".into())
            .track_focus(&self.nav_focus.side_panel)
            .flex_1()
            .min_w_0()
            .h_full()
            .when(self.ui_prefs.library_info_panel_solid, |el| el.bg(c.bg))
            .child(self.render_shown(GamePanel::Focus, cx))
            .into_any_element()
    }

    /// The grid's drawer at its width, with its grab handle on the leading
    /// edge: drag it, or focus it and use the arrow keys.
    pub(super) fn render_drawer(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let width = self.drawer_rem(window);
        let c = UiColors::of(cx);
        let (ring, border, specular) = (
            cx.theme().ring,
            irori_ui::surface::hairline_strong(cx),
            irori_ui::surface::specular_color(cx),
        );
        let scrim = c.bg.opacity(0.88);
        let surface = if self.ui_prefs.library_info_panel_solid {
            c.bg
        } else {
            irori_ui::glass::page(c.bg, cx)
        };
        let handle = div()
            .id("library-drawer-handle")
            .keyboard_focusable(cx)
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(-HANDLE_PX / 2.))
            .w(px(HANDLE_PX))
            .cursor_col_resize()
            .hover(move |s| s.bg(ring.opacity(0.5)))
            .focus(move |s| s.bg(ring))
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                let step = match e.keystroke.key.as_str() {
                    "left" => layouts::DRAWER_STEP_REM,
                    "right" => -layouts::DRAWER_STEP_REM,
                    _ => return,
                };
                cx.stop_propagation();
                this.resize_drawer(width + step, window, cx);
            }))
            .on_drag(DrawerResize, |_, _, _, cx| {
                cx.stop_propagation();
                cx.new(|_| Empty)
            })
            .tooltip(|window, cx| Tooltip::new(t("library.drawer.resize")).build(window, cx));
        let close = Button::new("library-drawer-close")
            .ghost()
            .small()
            .icon(IconName::X)
            .accessibility_label(t("library.drawer.close"))
            .tooltip(t("library.drawer.close"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_drawer(cx);
                this.grid_focus.focus(window, cx);
            }));
        let opened = self.panels.drawer_opened;
        let drawer = div()
            .id("library-drawer")
            .track_focus(&self.nav_focus.side_panel)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape"
                    && !e.keystroke.modifiers.modified()
                    && this.close_drawer(cx)
                {
                    this.grid_focus.focus(window, cx);
                    cx.stop_propagation();
                }
            }))
            .relative()
            .flex_shrink_0()
            .h_full()
            .w(rems(width))
            .p_2p5()
            .child(
                div()
                    .relative()
                    .size_full()
                    .rounded(rems(0.85))
                    .overflow_hidden()
                    .bg(surface)
                    .border_1()
                    .border_color(border)
                    .shadow(irori_ui::surface::elevation_shadow(cx))
                    .child(self.render_shown(GamePanel::Drawer, cx))
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left(rems(0.85))
                            .right(rems(0.85))
                            .h(px(1.))
                            .bg(specular),
                    )
                    // Over the game's art, like the markers on covers.
                    .child(
                        h_flex()
                            .absolute()
                            .top_2()
                            .right_2()
                            .rounded_full()
                            .bg(scrim)
                            .child(close),
                    ),
            )
            .child(handle);
        // A click on a cover opens the drawer: it slides in from the edge
        // rather than appearing at once.
        irori_ui::motion::slide_in(
            SharedString::from(format!("library-drawer-in:{opened}")),
            drawer,
            DRAWER_SLIDE_PX,
        )
    }

    /// Show `columns` covers to a row in the Focus view's column (`0` for
    /// automatic), and keep the choice.
    pub(super) fn set_focus_columns(&mut self, columns: usize, cx: &mut Context<Self>) {
        let columns = (columns as u32).min(3);
        if self.ui_prefs.library_focus_columns == columns {
            return;
        }
        self.ui_prefs.library_focus_columns = columns;
        cx.notify();
        persist_ui(cx, move |ui| ui.library_focus_columns = columns);
    }

    /// Resize the Focus sidebar smoothly in `List` mode and persist once
    /// dragging stops.
    pub(super) fn resize_focus_list(
        &mut self,
        rem: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let width = layouts::focus_list_width(rem, self.viewport_rem(window));
        if (width - self.focus_list_rem).abs() < 0.05 {
            return;
        }
        self.focus_list_rem = width;
        cx.notify();
        self.save_panel_pref(cx, move |ui| ui.library_focus_list_width = width);
    }

    /// The Focus view's column edge: a dedicated divider between the sidebar
    /// and the game page so it neither collides with the scrollbar nor is
    /// overlapped by the details pane. Drag it, or focus it and use the arrow
    /// keys, to resize `List` mode smoothly or step 1..3 columns in `Covers`.
    pub(super) fn render_focus_handle(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let ring = cx.theme().ring;
        let list_mode = self.focus_sidebar_mode == FocusSidebarMode::List;
        let tile = self.sidebar_tile();
        let density = self.density;
        let now_cols = layouts::focus_columns_near_at(self.frame.focus_rem, tile, density);
        let now_rem = self.frame.focus_rem;
        let tip_key = if list_mode {
            "library.focus.resize_list"
        } else if self.focus_sidebar_mode == FocusSidebarMode::Icons {
            "library.focus.resize_icons"
        } else {
            "library.focus.resize"
        };
        div()
            .id("library-focus-handle")
            .debug_selector(|| "library-focus-handle".into())
            .keyboard_focusable(cx)
            .group("focus-divider")
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .h_full()
            .w(px(FOCUS_HANDLE_PX))
            .cursor_col_resize()
            .hover(move |s| s.bg(ring.opacity(0.14)))
            .focus(move |s| s.bg(ring.opacity(0.22)))
            .child(
                div()
                    .w(px(1.))
                    .h_full()
                    .bg(c.hairline)
                    .group_hover("focus-divider", move |s| s.w(px(2.)).bg(ring)),
            )
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                if list_mode {
                    let step = match e.keystroke.key.as_str() {
                        "right" => layouts::FOCUS_LIST_STEP_REM,
                        "left" => -layouts::FOCUS_LIST_STEP_REM,
                        _ => return,
                    };
                    cx.stop_propagation();
                    this.resize_focus_list(now_rem + step, window, cx);
                } else {
                    let columns = match e.keystroke.key.as_str() {
                        "right" => now_cols + 1,
                        "left" => now_cols.saturating_sub(1),
                        _ => return,
                    };
                    cx.stop_propagation();
                    this.set_focus_columns(columns.clamp(1, 3), cx);
                }
            }))
            .on_drag(FocusResize, |_, _, _, cx| {
                cx.stop_propagation();
                cx.new(|_| Empty)
            })
            .tooltip(move |window, cx| Tooltip::new(t(tip_key)).build(window, cx))
            .into_any_element()
    }

    /// Follow a drag of the Focus column's edge over the library body, whose
    /// left edge the column keeps.
    pub(super) fn on_focus_drag(
        &mut self,
        event: &DragMoveEvent<FocusResize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let left: Pixels = event.bounds.left();
        let width = (event.event.position.x - left).max(px(0.)) / window.rem_size();
        if self.focus_sidebar_mode == FocusSidebarMode::List {
            self.resize_focus_list(width, window, cx);
        } else {
            let tile = self.sidebar_tile();
            self.set_focus_columns(
                layouts::focus_columns_near_at(width, tile, self.density),
                cx,
            );
        }
    }

    /// Follow a drag of the drawer's edge anywhere over the library body,
    /// whose right edge the drawer keeps.
    pub(super) fn on_drawer_drag(
        &mut self,
        event: &DragMoveEvent<DrawerResize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let right: Pixels = event.bounds.right();
        let width = (right - event.event.position.x).max(px(0.)) / window.rem_size();
        self.resize_drawer(width, window, cx);
    }
}

#[cfg(test)]
mod tests {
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
}
