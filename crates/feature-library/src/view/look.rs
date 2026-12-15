//! Irori's tabbed Display studio popover in the library toolbar.
//!
//! Uses a direct 3-mode `Grid` | `List` | `Focus` wireframe header paired with
//! centered context-aware studio tabs (`Layout`, `Cards`, `Backdrop`) inside a
//! frosted glass container.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, rems,
    transparent_black,
};
use irori_core::LibraryTopSection;
use irori_core::settings::{
    CoverShape, FocusCoverSize, FocusSidebarMode, LibraryBackground, LibraryLayout, ListRowSize,
    UiPrefs,
};
use irori_ui::i18n::t;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::{backend, models};

use super::{LibraryView, display_mode_button, persist_ui};

mod backdrop;
mod card_preview;
mod controls;
mod focus;
mod previews;
mod sections;
use backdrop::build_backdrop_tab;
pub(super) use controls::{
    Segment, active_accent, control_label, control_label_with_icon, segmented_bar,
    semantic_icon_color, semantic_toggle_pill, separator, surface_card,
};
use sections::{build_cards_tab, build_layout_tab};

/// Active sub-tab inside Irori's Display studio popover.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum LookTab {
    #[default]
    Layout,
    Cards,
    Backdrop,
}

/// Persist `AppSettings::library_top_section` off the UI thread.
pub(super) fn persist_top_section(cx: &App, section: LibraryTopSection) {
    let b = backend(cx);
    irori_ui::state::run_infallible(cx, async move {
        b.settings
            .update_app(move |s| s.library_top_section = section)
    })
    .detach();
}

/// Whether the Display popover offers `background`: a picture needs choosing
/// first, in Settings, unless it is already the one shown.
pub(super) fn offers_background(ui: &UiPrefs, background: LibraryBackground) -> bool {
    background != LibraryBackground::Picture
        || !ui.library_background_picture.trim().is_empty()
        || ui.library_background == background
}

/// Three-mode (`Grid` | `List` | `Focus`) visual wireframe selector at the top
/// of the Display studio popover.
fn layout_strip(
    current: LibraryLayout,
    focus_sidebar_mode: FocusSidebarMode,
    tab_hint: Option<SharedString>,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let fg = theme.foreground;
    let primary = theme.primary;
    let active_fg = active_accent(cx);
    let is_grid = current == LibraryLayout::Grid;
    let is_list = current == LibraryLayout::List;
    let is_focus = current == LibraryLayout::Focus;

    let grid_view = view.clone();
    let list_view = view.clone();
    let focus_view = view.clone();
    let grid_tile = previews::visual_tile(
        "look-layout-grid",
        t("library.toolbar.grid"),
        is_grid,
        previews::grid_mode_glyph(is_grid, cx),
        move |window, cx| {
            grid_view
                .update(cx, |this, cx| {
                    this.on_show_layout(LibraryLayout::Grid, window, cx)
                })
                .ok();
        },
        cx,
    );
    let list_tile = previews::visual_tile(
        "look-layout-list",
        t("library.toolbar.list"),
        is_list,
        previews::list_mode_glyph(is_list, cx),
        move |window, cx| {
            list_view
                .update(cx, |this, cx| {
                    if this.look_tab == LookTab::Cards {
                        this.look_tab = LookTab::Layout;
                    }
                    this.on_show_layout(LibraryLayout::List, window, cx)
                })
                .ok();
        },
        cx,
    );
    let focus_tile = previews::visual_tile(
        "look-mode-focus",
        t("library.toolbar.focus"),
        is_focus,
        previews::focus_mode_glyph(focus_sidebar_mode, is_focus, cx),
        move |window, cx| {
            focus_view
                .update(cx, |this, cx| {
                    this.on_show_layout(LibraryLayout::Focus, window, cx)
                })
                .ok();
        },
        cx,
    );

    v_flex()
        .debug_selector(|| "look-section-layout".into())
        .w_full()
        .gap_2()
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_sm()
                        .font_bold()
                        .text_color(fg)
                        .child(t("library.look.button")),
                )
                .when_some(tab_hint, |el, text| {
                    el.child(
                        div()
                            .id("look-tab-hint")
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(primary.opacity(0.14))
                            .border_1()
                            .border_color(primary.opacity(0.45))
                            .text_xs()
                            .font_medium()
                            .text_color(active_fg)
                            .tooltip(|window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(t(
                                    "library.look.per_tab_tooltip",
                                ))
                                .build(window, cx)
                            })
                            .child(text),
                    )
                }),
        )
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .child(grid_tile)
                .child(list_tile)
                .child(focus_tile),
        )
        .into_any_element()
}

/// Whether the active layout and Focus sidebar mode display cover cards.
pub(super) fn shows_cards_tab(layout: LibraryLayout, focus_sidebar_mode: FocusSidebarMode) -> bool {
    match layout {
        LibraryLayout::Grid => true,
        LibraryLayout::List => false,
        LibraryLayout::Focus => focus_sidebar_mode == FocusSidebarMode::Covers,
    }
}

/// Centered studio sub-tab strip (`Layout` | `Cards` | `Backdrop`) using
/// equal-width underlined editorial tabs.
fn studio_tabs(
    show_cards: bool,
    active: LookTab,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let primary = theme.primary;
    let active_fg = active_accent(cx);
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let border = irori_ui::surface::hairline_color(cx);

    let mut tabs: Vec<(LookTab, &'static str, IconName, SharedString)> = vec![(
        LookTab::Layout,
        "look-tab-layout",
        IconName::LayoutGrid,
        t("library.look.tab.layout"),
    )];
    if show_cards {
        tabs.push((
            LookTab::Cards,
            "look-tab-cards",
            IconName::SlidersHorizontal,
            t("library.look.tab.cards"),
        ));
    }
    tabs.push((
        LookTab::Backdrop,
        "look-tab-backdrop",
        IconName::Image,
        t("library.look.tab.backdrop"),
    ));

    h_flex()
        .w_full()
        .justify_center()
        .gap_1()
        .border_b_1()
        .border_color(border)
        .children(tabs.into_iter().map(|(tab, id, icon, label)| {
            let selected = active == tab;
            let view = view.clone();
            let icon_color = if selected { active_fg } else { muted };
            h_flex()
                .id(id)
                .debug_selector(move || id.into())
                .flex_1()
                .w_0()
                .min_w_0()
                .justify_center()
                .items_center()
                .gap_1p5()
                .pb_2()
                .pt_1()
                .border_b_2()
                .cursor_pointer()
                .keyboard_focusable(cx)
                .text_xs()
                .when(selected, |el| {
                    el.border_color(primary).text_color(fg).font_semibold()
                })
                .when(!selected, |el| {
                    el.border_color(transparent_black())
                        .text_color(muted)
                        .hover(move |s| s.text_color(fg))
                })
                .child(
                    Icon::new(icon)
                        .xsmall()
                        .flex_shrink_0()
                        .text_color(icon_color),
                )
                .child(div().truncate().child(label))
                .on_click(move |_, _, cx| {
                    view.update(cx, |this, cx| {
                        this.look_tab = tab;
                        cx.notify();
                    })
                    .ok();
                })
        }))
        .into_any_element()
}

pub(super) struct TabLookState {
    pub(super) cover_shape: CoverShape,
    pub(super) list_row_size: ListRowSize,
    pub(super) focus_cover_size: FocusCoverSize,
    pub(super) focus_sidebar_mode: FocusSidebarMode,
    pub(super) focus_max_columns: usize,
    pub(super) tile_rem: f32,
    pub(super) per_tab: bool,
}

/// Reset visual display preferences to defaults.
fn reset_display_defaults(cx: &App) {
    let defaults = UiPrefs::default();
    persist_top_section(cx, LibraryTopSection::default());
    persist_ui(cx, move |u| {
        u.library_layout = defaults.library_layout;
        u.tile_size = defaults.tile_size;
        u.cover_shape = defaults.cover_shape;
        u.cover_fit = defaults.cover_fit;
        u.cover_corners = defaults.cover_corners;
        u.cover_caption = defaults.cover_caption;
        u.cover_hover = defaults.cover_hover;
        u.density = defaults.density;
        u.cover_favourite = defaults.cover_favourite;
        u.cover_playtime = defaults.cover_playtime;
        u.show_store_badges = defaults.show_store_badges;
        u.store_badges_always = defaults.store_badges_always;
        u.store_badges_one_store = defaults.store_badges_one_store;
        u.cover_compat_badges = defaults.cover_compat_badges;
        u.cover_categories = defaults.cover_categories;
        u.group_copies = defaults.group_copies;
        u.library_background = defaults.library_background;
        u.library_background_strength = defaults.library_background_strength;
        u.library_background_dim = defaults.library_background_dim;
        u.library_info_panel_solid = defaults.library_info_panel_solid;
        u.translucency = defaults.translucency;
        u.library_focus_columns = defaults.library_focus_columns;
        u.library_focus_cover_size = defaults.library_focus_cover_size;
        u.library_focus_sidebar_mode = defaults.library_focus_sidebar_mode;
        u.library_focus_list_width = defaults.library_focus_list_width;
        u.library_focus_cover_caption = defaults.library_focus_cover_caption;
        u.library_list_columns = defaults.library_list_columns;
        u.library_list_row_size = defaults.library_list_row_size;
        u.library_open_details_on_select = defaults.library_open_details_on_select;
    });
}

impl LibraryView {
    /// Clear per-tab visual display overrides for the active tab (keeping its
    /// sort and grouping) and restore visual defaults in-memory immediately.
    pub(crate) fn reset_display_for_active_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let defaults = UiPrefs::default();
        if let Some(tab) = self.active_tab.clone() {
            crate::views::saved_views(cx).update(cx, |m, cx| {
                m.update(
                    |v| {
                        v.update_prefs(&tab, |p| {
                            p.layout = None;
                            p.cover_shape = None;
                            p.tile_size = None;
                            p.list_row_size = None;
                            p.focus_cover_size = None;
                            p.focus_sidebar_mode = None;
                        });
                    },
                    cx,
                );
            });
        }
        self.layout = defaults.library_layout;
        self.chosen_layout = defaults.library_layout;
        self.cover_shape = defaults.cover_shape;
        self.list_row_size = defaults.library_list_row_size;
        self.focus_cover_size = defaults.library_focus_cover_size;
        self.focus_sidebar_mode = defaults.library_focus_sidebar_mode;
        self.focus_list_rem = defaults.library_focus_list_width;
        let next_tile = defaults
            .tile_size
            .clamp(crate::grid::MIN_TILE_REM, crate::grid::MAX_TILE_REM);
        self.tile_rem = next_tile;
        self.tile_slider
            .update(cx, |s, cx| s.set_value(next_tile, window, cx));
        self.tile_slider_dirty = false;
        if !self.compat_active() {
            self.cancel_compat();
        }
        self.scroll_to_focused();
        cx.notify();
    }

    /// The layout-aware Display studio popover pill button and frosted glass panel.
    pub(super) fn render_look_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let view: WeakEntity<LibraryView> = cx.entity().downgrade();
        let tile_slider = self.tile_slider.clone();
        let layout = self.layout;
        let selecting = self.selection.is_active();
        let open = self.look_open;
        let show_cards = shows_cards_tab(layout, self.focus_sidebar_mode);
        let active_tab = if !show_cards && self.look_tab == LookTab::Cards {
            LookTab::Layout
        } else {
            self.look_tab
        };
        let (layout_icon, layout_name) = display_mode_button(layout);

        Popover::new("library-look-popover")
            .anchor(Anchor::TopRight)
            .appearance(false)
            .open(open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if this.look_open != *open {
                    this.look_open = *open;
                    cx.notify();
                }
            }))
            .trigger(
                Button::new("library-look")
                    .debug_selector(|| "library-look-trigger".into())
                    .small()
                    .outline()
                    .rounded_full()
                    .icon(layout_icon)
                    .label(layout_name)
                    .dropdown_caret(true)
                    .tooltip(t("library.look.tooltip")),
            )
            .content(move |_, window, cx| {
                let app = models(cx).settings.read(cx).app.clone();
                let ui = &app.ui;
                let top_section = app.library_top_section;
                let rem = window.rem_size();
                let rem_px = f32::from(rem);
                let tab_state = view
                    .upgrade()
                    .map(|v| {
                        let lib = v.read(cx);
                        let body_rem = if lib.viewport.width > gpui_kit::px(0.) {
                            f32::from(lib.viewport.width) / rem_px
                        } else {
                            f32::from(irori_ui::style::visible_size(window).width) / rem_px
                        };
                        let focus_tile = crate::layouts::focus_tile_rem(lib.focus_cover_size);
                        let focus_max_columns =
                            crate::layouts::focus_columns_at(body_rem, focus_tile, lib.density);
                        TabLookState {
                            cover_shape: lib.cover_shape,
                            list_row_size: lib.list_row_size,
                            focus_cover_size: lib.focus_cover_size,
                            focus_sidebar_mode: lib.focus_sidebar_mode,
                            focus_max_columns,
                            tile_rem: lib.tile_rem,
                            per_tab: lib.active_tab.is_some(),
                        }
                    })
                    .unwrap_or(TabLookState {
                        cover_shape: ui.cover_shape,
                        list_row_size: ui.library_list_row_size,
                        focus_cover_size: ui.library_focus_cover_size,
                        focus_sidebar_mode: ui.library_focus_sidebar_mode,
                        focus_max_columns: 3,
                        tile_rem: ui.tile_size,
                        per_tab: false,
                    });
                let show_cards = shows_cards_tab(layout, tab_state.focus_sidebar_mode);
                let effective_tab = if !show_cards && active_tab == LookTab::Cards {
                    LookTab::Layout
                } else {
                    active_tab
                };
                let tab_has_per_tab_controls = effective_tab == LookTab::Layout
                    || (effective_tab == LookTab::Cards && layout == LibraryLayout::Grid);
                let tab_hint = (tab_state.per_tab && tab_has_per_tab_controls)
                    .then(|| t("library.look.per_tab_hint"));
                let visible = irori_ui::style::visible_bounds(window);
                let max_h = (visible.size.height - rem * 15.).max(rem * 10.);
                let select_view = view.clone();
                let reset_view = view.clone();
                let more_view = view.clone();
                let body_items = match effective_tab {
                    LookTab::Layout => build_layout_tab(
                        layout,
                        &tab_state,
                        ui,
                        top_section,
                        &tile_slider,
                        f32::from(rem),
                        &view,
                        cx,
                    ),
                    LookTab::Cards => build_cards_tab(layout, &tab_state, ui, &view, cx),
                    LookTab::Backdrop => build_backdrop_tab(layout, ui, cx),
                };

                let mut separated_items: Vec<AnyElement> = Vec::new();
                for (ix, item) in body_items.into_iter().enumerate() {
                    if ix > 0 {
                        separated_items.push(separator(cx));
                    }
                    separated_items.push(item);
                }

                let theme = cx.theme();
                let accent_fg = active_accent(cx);
                let hover_bg = irori_ui::surface::hover_wash(cx);
                irori_ui::surface::glass_panel(rem * 0.95, cx)
                    .id("library-look-panel")
                    .debug_selector(|| "library-look-panel".into())
                    .flex()
                    .flex_col()
                    .w(rems(24.5))
                    .p_3p5()
                    .gap_2p5()
                    .text_color(theme.popover_foreground)
                    .child(layout_strip(
                        layout,
                        tab_state.focus_sidebar_mode,
                        tab_hint,
                        &view,
                        cx,
                    ))
                    .child(studio_tabs(show_cards, effective_tab, &view, cx))
                    .child(
                        v_flex().w_full().max_h(max_h).child(
                            v_flex().flex_1().overflow_hidden().child(
                                div().flex_1().overflow_hidden().child(
                                    v_flex()
                                        .id("library-look-body")
                                        .debug_selector(|| "library-look-body".into())
                                        .size_full()
                                        .overflow_y_scrollbar()
                                        .pr_1p5()
                                        .gap_2p5()
                                        .children(separated_items),
                                ),
                            ),
                        ),
                    )
                    .child(separator(cx))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_1p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child({
                                        let btn = Button::new("library-look-select")
                                            .xsmall()
                                            .rounded_full()
                                            .icon(IconName::ListChecks)
                                            .label(if selecting {
                                                t("library.bulk.done")
                                            } else {
                                                t("library.look.select")
                                            })
                                            .on_click(move |_, _, cx| {
                                                select_view
                                                    .update(cx, |this, cx| {
                                                        this.look_open = false;
                                                        this.toggle_selection_mode(cx);
                                                    })
                                                    .ok();
                                            });
                                        if selecting {
                                            btn.primary()
                                        } else {
                                            btn.outline()
                                        }
                                    })
                                    .child(
                                        Button::new("library-look-reset")
                                            .debug_selector(|| "library-look-reset".into())
                                            .xsmall()
                                            .outline()
                                            .rounded_full()
                                            .icon(IconName::RotateCcw)
                                            .tooltip(t("library.look.reset"))
                                            .on_click(move |_, window, cx| {
                                                reset_display_defaults(cx);
                                                reset_view
                                                    .update(cx, |this, cx| {
                                                        this.reset_display_for_active_tab(
                                                            window, cx,
                                                        )
                                                    })
                                                    .ok();
                                            }),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .id("library-look-more")
                                    .items_center()
                                    .gap_1()
                                    .px_2p5()
                                    .py_1()
                                    .rounded_full()
                                    .cursor_pointer()
                                    .keyboard_focusable(cx)
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(accent_fg)
                                    .hover(move |s| s.bg(hover_bg))
                                    .child(Icon::new(IconName::Palette).xsmall().flex_shrink_0())
                                    .child(t("library.look.more"))
                                    .child(
                                        Icon::new(IconName::ChevronRight).xsmall().flex_shrink_0(),
                                    )
                                    .on_click(move |_, _, cx| {
                                        more_view
                                            .update(cx, |this, cx| {
                                                this.look_open = false;
                                                cx.notify();
                                            })
                                            .ok();
                                        irori_ui::navigate(
                                            irori_ui::Route::Settings("appearance".into()),
                                            cx,
                                        );
                                    }),
                            ),
                    )
            })
            .into_any_element()
    }
}
