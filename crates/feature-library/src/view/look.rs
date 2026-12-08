//! Irori's tabbed Display studio popover in the library toolbar.
//!
//! Uses a two-mode `Browse` | `Focus` header switch paired with a symmetric
//! `Grid` | `List` sub-style selector and context-aware studio tabs (`Layout`,
//! `Cards`, `Backdrop`) inside a frosted glass container.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity,
    Window, div, rems, transparent_black,
};
use irori_core::LibraryTopSection;
use irori_core::settings::{
    CoverShape, FocusCoverSize, FocusSidebarMode, LibraryBackground, LibraryLayout, ListRowSize,
    UiPrefs,
};
use irori_ui::i18n::t;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::{backend, models};

use super::{LibraryView, display_mode_button, persist_ui};

mod backdrop;
mod focus;
mod sections;
use backdrop::build_backdrop_tab;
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

/// Readable primary accent text colour on the popover surface.
pub(super) fn active_accent(cx: &App) -> Hsla {
    let theme = cx.theme();
    legible(theme.primary, &[theme.popover], TEXT_CONTRAST, cx)
}

pub(super) fn control_label(label: SharedString, cx: &App) -> AnyElement {
    div()
        .text_xs()
        .font_medium()
        .text_color(cx.theme().muted_foreground)
        .child(label)
        .into_any_element()
}

pub(super) fn separator(cx: &App) -> AnyElement {
    irori_ui::surface::hairline(cx).into_any_element()
}

/// Subtle tonal card grouping related controls inside Display studio tabs.
pub(super) fn surface_card(children: impl IntoIterator<Item = AnyElement>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let bg = theme
        .secondary
        .opacity(if theme.mode.is_dark() { 0.30 } else { 0.55 });
    v_flex()
        .w_full()
        .p_2p5()
        .gap_2p5()
        .rounded(rems(0.7))
        .bg(bg)
        .border_1()
        .border_color(irori_ui::surface::hairline_color(cx))
        .children(children)
        .into_any_element()
}

type SegmentClick = Box<dyn Fn(&mut Window, &mut App)>;

/// One segment inside [`segmented_bar`].
pub(super) struct Segment {
    id: &'static str,
    icon: Option<IconName>,
    label: SharedString,
    selected: bool,
    on_click: SegmentClick,
}

impl Segment {
    pub(super) fn new(
        id: &'static str,
        label: SharedString,
        selected: bool,
        on_click: impl Fn(&mut App) + 'static,
    ) -> Self {
        Self {
            id,
            icon: None,
            label,
            selected,
            on_click: Box::new(move |_, cx| on_click(cx)),
        }
    }

    pub(super) fn with_icon(
        id: &'static str,
        icon: IconName,
        label: SharedString,
        selected: bool,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id,
            icon: Some(icon),
            label,
            selected,
            on_click: Box::new(on_click),
        }
    }
}

/// Single-line segmented control with hairline rail and accent active state.
pub(super) fn segmented_bar(segments: impl IntoIterator<Item = Segment>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let primary = theme.primary;
    let active_fg = active_accent(cx);
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let hover_bg = irori_ui::surface::hover_wash(cx);
    let rail_bg = theme
        .secondary
        .opacity(if theme.mode.is_dark() { 0.50 } else { 0.65 });
    let border = irori_ui::surface::hairline_color(cx);

    h_flex()
        .w_full()
        .p_0p5()
        .gap_1()
        .rounded(rems(0.55))
        .bg(rail_bg)
        .border_1()
        .border_color(border)
        .children(segments.into_iter().map(move |seg| {
            let on_click = seg.on_click;
            let debug_id = seg.id;
            h_flex()
                .id(seg.id)
                .debug_selector(move || debug_id.into())
                .flex_auto()
                .min_w_0()
                .justify_center()
                .items_center()
                .gap_1()
                .px_1p5()
                .py_1()
                .rounded(rems(0.4))
                .border_1()
                .cursor_pointer()
                .keyboard_focusable(cx)
                .text_xs()
                .when(seg.selected, |el| {
                    el.bg(primary.opacity(0.18))
                        .border_color(primary.opacity(0.58))
                        .text_color(active_fg)
                        .font_semibold()
                })
                .when(!seg.selected, |el| {
                    el.border_color(transparent_black())
                        .text_color(muted)
                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                })
                .when_some(seg.icon, |el, glyph| {
                    el.child(Icon::new(glyph).xsmall().flex_shrink_0())
                })
                .child(div().min_w_0().truncate().child(seg.label))
                .on_click(move |_, window, cx| on_click(window, cx))
        }))
        .into_any_element()
}

/// Multi-select accent-highlighted pill (for cover badges, list columns, and Sort/Group).
pub(super) fn toggle_pill(
    id: impl Into<SharedString>,
    label: SharedString,
    selected: bool,
    on_click: impl Fn(&mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let primary = theme.primary;
    let active_fg = active_accent(cx);
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let border = irori_ui::surface::hairline_color(cx);
    let idle_bg = theme.secondary.opacity(0.4);
    let hover_bg = irori_ui::surface::hover_wash(cx);
    let id: SharedString = id.into();
    let debug_id = id.to_string();

    h_flex()
        .id(id)
        .debug_selector(move || debug_id.clone())
        .max_w_full()
        .min_w_0()
        .items_center()
        .px_2p5()
        .py_1()
        .rounded_full()
        .border_1()
        .cursor_pointer()
        .keyboard_focusable(cx)
        .text_xs()
        .when(selected, |el| {
            el.bg(primary.opacity(0.16))
                .border_color(primary.opacity(0.65))
                .text_color(active_fg)
                .font_semibold()
        })
        .when(!selected, |el| {
            el.bg(idle_bg)
                .border_color(border)
                .text_color(muted)
                .hover(move |s| s.bg(hover_bg).text_color(fg))
        })
        .child(div().min_w_0().truncate().child(label))
        .on_click(move |_, _, cx| on_click(cx))
        .into_any_element()
}

/// Two-mode (`Browse` | `Focus`) capsule switch at the top of Display studio.
fn layout_strip(
    current: LibraryLayout,
    tab_hint: Option<SharedString>,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let primary = theme.primary;
    let active_fg = active_accent(cx);
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let rail_bg = theme
        .secondary
        .opacity(if theme.mode.is_dark() { 0.52 } else { 0.68 });
    let border = irori_ui::surface::hairline_color(cx);
    let hover = irori_ui::surface::hover_wash(cx);
    let is_focus = current == LibraryLayout::Focus;

    struct ModeButton {
        id: &'static str,
        icon: IconName,
        label: SharedString,
        selected: bool,
        on_click: SegmentClick,
    }
    let browse_view = view.clone();
    let focus_view = view.clone();
    let modes = [
        ModeButton {
            id: "look-mode-browse",
            icon: IconName::LayoutGrid,
            label: t("library.look.mode_browse"),
            selected: !is_focus,
            on_click: Box::new(move |window, cx| {
                browse_view
                    .update(cx, |this, cx| {
                        let target = match this.last_browse_layout {
                            LibraryLayout::List => LibraryLayout::List,
                            LibraryLayout::Grid | LibraryLayout::Focus => LibraryLayout::Grid,
                        };
                        this.on_show_layout(target, window, cx);
                    })
                    .ok();
            }),
        },
        ModeButton {
            id: "look-mode-focus",
            icon: IconName::LayoutPanelLeft,
            label: t("library.toolbar.focus"),
            selected: is_focus,
            on_click: Box::new(move |window, cx| {
                focus_view
                    .update(cx, |this, cx| {
                        this.on_show_layout(LibraryLayout::Focus, window, cx)
                    })
                    .ok();
            }),
        },
    ];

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
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(theme.secondary.opacity(0.65))
                            .border_1()
                            .border_color(border)
                            .text_xs()
                            .text_color(muted)
                            .child(text),
                    )
                }),
        )
        .child(
            h_flex()
                .w_full()
                .p_1()
                .gap_1()
                .rounded(rems(0.7))
                .bg(rail_bg)
                .border_1()
                .border_color(border)
                .children(modes.into_iter().map(|mode| {
                    let id = mode.id;
                    let on_click = mode.on_click;
                    h_flex()
                        .id(id)
                        .debug_selector(move || id.into())
                        .flex_1()
                        .min_w_0()
                        .justify_center()
                        .items_center()
                        .gap_1p5()
                        .py_1p5()
                        .px_2p5()
                        .rounded(rems(0.5))
                        .border_1()
                        .cursor_pointer()
                        .keyboard_focusable(cx)
                        .text_xs()
                        .when(mode.selected, |el| {
                            el.bg(primary.opacity(0.18))
                                .border_color(primary.opacity(0.60))
                                .text_color(active_fg)
                                .font_semibold()
                        })
                        .when(!mode.selected, |el| {
                            el.border_color(transparent_black())
                                .text_color(muted)
                                .hover(move |s| s.bg(hover).text_color(fg))
                        })
                        .child(Icon::new(mode.icon).xsmall().flex_shrink_0())
                        .child(div().truncate().child(mode.label))
                        .on_click(move |_, window, cx| on_click(window, cx))
                })),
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

/// Studio sub-tab strip (`Layout` | `Cards` | `Backdrop`) using underlined editorial tabs.
fn studio_tabs(
    show_cards: bool,
    active: LookTab,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let primary = theme.primary;
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let border = irori_ui::surface::hairline_color(cx);

    let mut tabs: Vec<(LookTab, &'static str, IconName, SharedString)> = vec![(
        LookTab::Layout,
        "look-tab-layout",
        IconName::SlidersHorizontal,
        t("library.look.tab.layout"),
    )];
    if show_cards {
        tabs.push((
            LookTab::Cards,
            "look-tab-cards",
            IconName::LayoutGrid,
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
        .gap_1()
        .border_b_1()
        .border_color(border)
        .children(tabs.into_iter().map(|(tab, id, icon, label)| {
            let selected = active == tab;
            let view = view.clone();
            h_flex()
                .id(id)
                .debug_selector(move || id.into())
                .flex_1()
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
                .child(Icon::new(icon).xsmall().flex_shrink_0())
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
    pub(super) tile_rem: f32,
    pub(super) per_tab: bool,
}

/// Reset visual display preferences to defaults.
fn reset_display_defaults(cx: &App) {
    let defaults = UiPrefs::default();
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
        u.cover_categories = defaults.cover_categories;
        u.group_copies = defaults.group_copies;
        u.library_background = defaults.library_background;
        u.library_background_strength = defaults.library_background_strength;
        u.library_background_dim = defaults.library_background_dim;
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
    /// Remember the latest non-Focus layout (`Grid` or `List`) so toggling
    /// `Focus -> Browse` restores the user's preferred Browse style.
    pub(super) fn remember_browse_layout(&mut self, layout: LibraryLayout) {
        if matches!(layout, LibraryLayout::Grid | LibraryLayout::List) {
            self.last_browse_layout = layout;
        }
    }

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
        self.last_browse_layout = LibraryLayout::Grid;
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
                let tab_state = view
                    .upgrade()
                    .map(|v| {
                        let lib = v.read(cx);
                        TabLookState {
                            cover_shape: lib.cover_shape,
                            list_row_size: lib.list_row_size,
                            focus_cover_size: lib.focus_cover_size,
                            focus_sidebar_mode: lib.focus_sidebar_mode,
                            tile_rem: lib.tile_rem,
                            per_tab: lib.active_tab.is_some(),
                        }
                    })
                    .unwrap_or(TabLookState {
                        cover_shape: ui.cover_shape,
                        list_row_size: ui.library_list_row_size,
                        focus_cover_size: ui.library_focus_cover_size,
                        focus_sidebar_mode: ui.library_focus_sidebar_mode,
                        tile_rem: ui.tile_size,
                        per_tab: false,
                    });
                let show_cards = shows_cards_tab(layout, tab_state.focus_sidebar_mode);
                let effective_tab = if !show_cards && active_tab == LookTab::Cards {
                    LookTab::Layout
                } else {
                    active_tab
                };
                let tab_hint = tab_state.per_tab.then(|| t("library.look.per_tab_hint"));
                let visible = irori_ui::style::visible_bounds(window);
                let rem = window.rem_size();
                let max_h = (visible.size.height - rem * 12.).max(rem * 12.);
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
                    LookTab::Backdrop => build_backdrop_tab(ui, cx),
                };

                let theme = cx.theme();
                irori_ui::surface::glass_panel(rem * 0.95, cx)
                    .id("library-look-panel")
                    .debug_selector(|| "library-look-panel".into())
                    .flex()
                    .flex_col()
                    .w(rems(24.5))
                    .p_3p5()
                    .gap_3()
                    .text_color(theme.popover_foreground)
                    .child(layout_strip(layout, tab_hint, &view, cx))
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
                                        .children(body_items),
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
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        Button::new("library-look-reset")
                                            .debug_selector(|| "library-look-reset".into())
                                            .xsmall()
                                            .ghost()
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
                                    )
                                    .child(
                                        Button::new("library-look-more")
                                            .xsmall()
                                            .ghost()
                                            .label(t("library.look.more"))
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
                            ),
                    )
            })
            .into_any_element()
    }
}
