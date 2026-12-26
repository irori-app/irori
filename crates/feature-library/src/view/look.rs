//! Irori's tabbed Display studio popover in the library toolbar.
//!
//! Uses a direct 3-mode `Grid` | `List` | `Focus` wireframe header paired with
//! centered context-aware studio tabs (`Layout`, `Cards`, `Backdrop`) inside a
//! frosted glass container.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::{
    Anchor, AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, rems,
};
use irori_core::LibraryTopSection;
use irori_core::settings::{
    CoverShape, FocusCoverSize, FocusSidebarMode, LibraryBackground, LibraryLayout, ListRowSize,
    UiPrefs,
};
use irori_ui::UiColors;
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant};
use irori_ui::i18n::t;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::{backend, models};

use super::{LibraryView, display_mode_button, persist_ui};

mod backdrop;
mod card_preview;
mod controls;
mod focus;
mod media;
mod previews;
mod sections;
use backdrop::build_backdrop_tab;
pub(crate) use controls::{Segment, UnderlineTab, segmented_bar, underline_tab};
pub(super) use controls::{
    active_accent, control_label, control_label_with_icon, primary_toggle_pill,
    semantic_toggle_pill, separator, surface_card,
};
use media::build_media_tab;
use sections::{build_cards_tab, build_layout_tab};

/// Active sub-tab inside Irori's Display studio popover.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum LookTab {
    #[default]
    Layout,
    Cards,
    Backdrop,
    Media,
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
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let tiles = [
        (
            LibraryLayout::Grid,
            "look-layout-grid",
            "library.toolbar.grid",
            previews::grid_mode_glyph(current == LibraryLayout::Grid, cx),
        ),
        (
            LibraryLayout::List,
            "look-layout-list",
            "library.toolbar.list",
            previews::list_mode_glyph(current == LibraryLayout::List, cx),
        ),
        (
            LibraryLayout::Focus,
            "look-mode-focus",
            "library.toolbar.focus",
            previews::focus_mode_glyph(focus_sidebar_mode, current == LibraryLayout::Focus, cx),
        ),
    ]
    .into_iter()
    .map(|(layout, id, key, glyph)| {
        let view = view.clone();
        previews::visual_tile(
            id,
            t(key),
            current == layout,
            glyph,
            move |window, cx| {
                view.update(cx, |this, cx| {
                    if layout == LibraryLayout::List && this.look_tab == LookTab::Cards {
                        this.look_tab = LookTab::Layout;
                    }
                    this.on_show_layout(layout, window, cx)
                })
                .ok();
            },
            cx,
        )
    });

    v_flex()
        .debug_selector(|| "look-section-layout".into())
        .w_full()
        .gap_2()
        .child(
            div()
                .text_sm()
                .font_bold()
                .text_color(c.fg)
                .child(t("library.look.button")),
        )
        .child(h_flex().w_full().gap_2().children(tiles))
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
    let c = UiColors::of(cx);
    let active_fg = active_accent(cx);
    let tabs = [
        (
            true,
            LookTab::Layout,
            "look-tab-layout",
            IconName::LayoutGrid,
            "library.look.tab.layout",
        ),
        (
            show_cards,
            LookTab::Cards,
            "look-tab-cards",
            IconName::SlidersHorizontal,
            "library.look.tab.cards",
        ),
        (
            true,
            LookTab::Backdrop,
            "look-tab-backdrop",
            IconName::Image,
            "library.look.tab.backdrop",
        ),
        (
            true,
            LookTab::Media,
            "look-tab-media",
            IconName::Music,
            "library.look.tab.media",
        ),
    ];
    h_flex()
        .w_full()
        .justify_center()
        .gap_1()
        .border_b_1()
        .border_color(c.hairline)
        .children(
            tabs.into_iter()
                .filter(|t| t.0)
                .map(|(_, tab, id, icon, key)| {
                    let selected = active == tab;
                    let view = view.clone();
                    underline_tab(
                        UnderlineTab {
                            id,
                            icon,
                            icon_color: Some(if selected { active_fg } else { c.muted }),
                            label: t(key),
                            selected,
                            trailing: None,
                        },
                        move |cx| {
                            view.update(cx, |this, cx| {
                                this.look_tab = tab;
                                cx.notify();
                            })
                            .ok();
                        },
                        cx,
                    )
                }),
        )
        .into_any_element()
}

pub(super) struct TabLookState {
    pub(super) cover_shape: CoverShape,
    pub(super) list_row_size: ListRowSize,
    pub(super) focus_cover_size: FocusCoverSize,
    pub(super) focus_sidebar_mode: FocusSidebarMode,
    pub(super) focus_max_columns: usize,
    pub(super) tile_rem: f32,
    pub(super) rem_px: f32,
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
        u.library_background_blur = defaults.library_background_blur;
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

fn active_collection_for_media(
    view: &WeakEntity<LibraryView>,
    music_volume: u32,
    window: &mut Window,
    cx: &mut App,
) -> Option<(irori_services::CategoryRef, String)> {
    let v = view.upgrade()?;
    v.update(cx, |this, cx| {
        this.sync_music_slider(music_volume, window, cx);
    });
    let cat = super::preview::single_category(&v.read(cx).filter(cx))?;
    let lib = models(cx).library.read(cx);
    let name = match &cat {
        irori_services::CategoryRef::Manual(n) => n.clone(),
        irori_services::CategoryRef::Smart(id) => lib
            .user
            .smart_categories
            .get(id)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| id.clone()),
    };
    Some((cat, name))
}

fn intersperse_separators(items: Vec<AnyElement>, cx: &App) -> Vec<AnyElement> {
    let mut out = Vec::with_capacity(items.len() * 2);
    for (ix, item) in items.into_iter().enumerate() {
        if ix > 0 {
            out.push(separator(cx));
        }
        out.push(item);
    }
    out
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
        let music_slider = self.ambient.music_slider.clone();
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
                            rem_px,
                        }
                    })
                    .unwrap_or(TabLookState {
                        cover_shape: ui.cover_shape,
                        list_row_size: ui.library_list_row_size,
                        focus_cover_size: ui.library_focus_cover_size,
                        focus_sidebar_mode: ui.library_focus_sidebar_mode,
                        focus_max_columns: 3,
                        tile_rem: ui.tile_size,
                        rem_px,
                    });
                let show_cards = shows_cards_tab(layout, tab_state.focus_sidebar_mode);
                let effective_tab = if !show_cards && active_tab == LookTab::Cards {
                    LookTab::Layout
                } else {
                    active_tab
                };
                let max_h = (irori_ui::style::visible_bounds(window).size.height - rem * 15.)
                    .max(rem * 10.);
                let (select_view, reset_view, more_view) =
                    (view.clone(), view.clone(), view.clone());
                let body_items = match effective_tab {
                    LookTab::Layout => build_layout_tab(
                        layout,
                        &tab_state,
                        ui,
                        app.library_top_section,
                        &tile_slider,
                        &view,
                        cx,
                    ),
                    LookTab::Cards => build_cards_tab(layout, &tab_state, ui, &view, cx),
                    LookTab::Backdrop => build_backdrop_tab(layout, ui, cx),
                    LookTab::Media => build_media_tab(
                        &app.ambient_media,
                        &music_slider,
                        active_collection_for_media(
                            &view,
                            app.ambient_media.music_volume,
                            window,
                            cx,
                        ),
                        cx,
                    ),
                };

                let separated_items = intersperse_separators(body_items, cx);

                let mut select_btn = CapsuleBtn::new(
                    "library-look-select".into(),
                    if selecting {
                        CapsuleBtnVariant::Primary
                    } else {
                        CapsuleBtnVariant::Outline
                    },
                );
                select_btn.size = Size::XSmall;
                select_btn.icon = Some(IconName::ListChecks);
                select_btn.label = Some(if selecting {
                    t("library.bulk.done")
                } else {
                    t("library.look.select")
                });
                select_btn.on_click = Some(Box::new(move |_, _, cx| {
                    select_view
                        .update(cx, |this, cx| {
                            this.look_open = false;
                            this.toggle_selection_mode(cx);
                        })
                        .ok();
                }));

                let mut reset_btn =
                    CapsuleBtn::new("library-look-reset".into(), CapsuleBtnVariant::Outline);
                reset_btn.debug_id = Some("library-look-reset".into());
                reset_btn.size = Size::XSmall;
                reset_btn.icon = Some(IconName::RotateCcw);
                reset_btn.tooltip = Some(t("library.look.reset"));
                reset_btn.on_click = Some(Box::new(move |_, window, cx| {
                    reset_display_defaults(cx);
                    reset_view
                        .update(cx, |this, cx| this.reset_display_for_active_tab(window, cx))
                        .ok();
                }));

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
                    .text_color(cx.theme().popover_foreground)
                    .child(layout_strip(
                        layout,
                        tab_state.focus_sidebar_mode,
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
                                    .child(select_btn)
                                    .child(reset_btn),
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
