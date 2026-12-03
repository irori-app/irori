//! The layout-aware Display popover in the library toolbar.
//!
//! Combines visual mini-wireframe layout cards (Grid, List, Focus), immediate
//! context-aware controls for the active layout, and collapsible Background,
//! Covers, and Panels accordion cards with live summary headers.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, Context, Entity, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity,
    div, px, rems, transparent_black,
};
use irori_core::LibraryTopSection;
use irori_core::settings::{
    CoverCaption, CoverShape, FocusCoverSize, LibraryBackground, LibraryLayout, ListRowSize,
    UiPrefs,
};
use irori_ui::i18n::t;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::{backend, models};

use super::{LibraryView, layout_button, persist_ui};
use crate::layouts;

mod sections;
use sections::{build_accordions, switch_row};

/// Which accordion card is currently expanded in the Display popover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LookAccordion {
    Background,
    Covers,
    Panels,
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

pub(super) fn section_card(
    title: SharedString,
    children: impl IntoIterator<Item = AnyElement>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    v_flex()
        .w_full()
        .p_2()
        .gap_2()
        .rounded(rems(0.6))
        .bg(theme.secondary.opacity(0.32))
        .border_1()
        .border_color(irori_ui::surface::hairline_color(cx))
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(theme.muted_foreground)
                .child(title),
        )
        .children(children)
        .into_any_element()
}

pub(super) fn separator(cx: &App) -> AnyElement {
    irori_ui::surface::hairline(cx).into_any_element()
}

/// One segment inside [`segmented_bar`].
pub(super) struct Segment {
    id: &'static str,
    label: SharedString,
    selected: bool,
    on_click: Box<dyn Fn(&mut App)>,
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
    let rail_bg = theme.secondary.opacity(0.45);
    let border = irori_ui::surface::hairline_color(cx);
    let radius = theme.radius;

    h_flex()
        .w_full()
        .p_0p5()
        .gap_1()
        .rounded(radius)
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
                .px_1p5()
                .py_1()
                .rounded_md()
                .border_1()
                .cursor_pointer()
                .keyboard_focusable(cx)
                .text_xs()
                .when(seg.selected, |el| {
                    el.bg(primary.opacity(0.16))
                        .border_color(primary.opacity(0.65))
                        .text_color(active_fg)
                        .font_semibold()
                })
                .when(!seg.selected, |el| {
                    el.border_color(transparent_black())
                        .text_color(muted)
                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                })
                .child(div().min_w_0().truncate().child(seg.label))
                .on_click(move |_, _, cx| on_click(cx))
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

/// Miniature GPUI wireframe illustration for one of the three library layouts.
fn layout_wireframe(layout: LibraryLayout, active: bool, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let accent = if active {
        theme.primary.opacity(0.85)
    } else {
        theme.muted_foreground.opacity(0.45)
    };
    let soft = if active {
        theme.primary.opacity(0.28)
    } else {
        theme.muted_foreground.opacity(0.22)
    };
    let frame_bg = theme.background.opacity(0.55);
    let tile = |c: Hsla| div().w(px(10.)).h(px(12.)).rounded(px(2.)).bg(c);

    let diagram = match layout {
        LibraryLayout::Grid => v_flex()
            .gap(px(2.5))
            .child(
                h_flex()
                    .gap(px(2.5))
                    .child(tile(accent))
                    .child(tile(soft))
                    .child(tile(soft)),
            )
            .child(
                h_flex()
                    .gap(px(2.5))
                    .child(tile(soft))
                    .child(tile(accent))
                    .child(tile(soft)),
            )
            .into_any_element(),
        LibraryLayout::List => v_flex()
            .w(px(36.))
            .gap(px(3.5))
            .children([accent, soft, soft].into_iter().map(|c| {
                h_flex()
                    .items_center()
                    .gap(px(3.))
                    .child(div().size(px(6.)).rounded(px(1.5)).bg(c))
                    .child(div().flex_1().h(px(4.)).rounded(px(1.5)).bg(c))
            }))
            .into_any_element(),
        LibraryLayout::Focus => h_flex()
            .items_center()
            .gap(px(3.5))
            .child(
                v_flex()
                    .gap(px(2.))
                    .child(
                        h_flex()
                            .gap(px(2.))
                            .child(div().w(px(7.)).h(px(10.)).rounded(px(1.5)).bg(accent))
                            .child(div().w(px(7.)).h(px(10.)).rounded(px(1.5)).bg(soft)),
                    )
                    .child(
                        h_flex()
                            .gap(px(2.))
                            .child(div().w(px(7.)).h(px(10.)).rounded(px(1.5)).bg(soft))
                            .child(div().w(px(7.)).h(px(10.)).rounded(px(1.5)).bg(soft)),
                    ),
            )
            .child(div().w(px(19.)).h(px(22.)).rounded(px(2.5)).bg(soft))
            .into_any_element(),
    };

    div()
        .h(px(32.))
        .px_2()
        .flex()
        .items_center()
        .justify_center()
        .rounded(rems(0.35))
        .bg(frame_bg)
        .child(diagram)
        .into_any_element()
}

/// Visual 3-card layout selector at the top of the Display popover.
fn layout_cards(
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
    let border = irori_ui::surface::hairline_color(cx);
    let idle_bg = theme.secondary.opacity(0.32);
    let hover = irori_ui::surface::hover_wash(cx);

    v_flex()
        .debug_selector(|| "look-section-layout".into())
        .w_full()
        .gap_1p5()
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(muted)
                        .child(SharedString::from(t("library.look.layout").to_uppercase())),
                )
                .when_some(tab_hint, |el, text| {
                    el.child(div().text_xs().text_color(muted.opacity(0.8)).child(text))
                }),
        )
        .child(
            h_flex()
                .w_full()
                .gap_1p5()
                .children(layouts::LAYOUTS.into_iter().map(|l| {
                    let (id, _, label) = layout_button(l);
                    let selected = current == l;
                    let view = view.clone();
                    v_flex()
                        .id(id)
                        .debug_selector(move || format!("look-{id}"))
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_1p5()
                        .p_1p5()
                        .rounded(rems(0.6))
                        .border_1()
                        .cursor_pointer()
                        .keyboard_focusable(cx)
                        .when(selected, |el| {
                            el.bg(primary.opacity(0.14))
                                .border_color(primary.opacity(0.7))
                                .text_color(active_fg)
                                .font_semibold()
                        })
                        .when(!selected, |el| {
                            el.bg(idle_bg)
                                .border_color(border)
                                .text_color(muted)
                                .hover(move |s| s.bg(hover).text_color(fg))
                        })
                        .child(layout_wireframe(l, selected, cx))
                        .child(div().text_xs().truncate().child(label))
                        .on_click(move |_, window, cx| {
                            view.update(cx, |this, cx| this.on_show_layout(l, window, cx))
                                .ok();
                        })
                })),
        )
        .into_any_element()
}

fn caption_control(current: CoverCaption, for_focus: bool, cx: &App) -> AnyElement {
    let items: [(CoverCaption, &'static str, &'static str); 4] = [
        (
            CoverCaption::Full,
            if for_focus {
                "look-fcap-full"
            } else {
                "look-cap-full"
            },
            "library.look.caption_full",
        ),
        (
            CoverCaption::Title,
            if for_focus {
                "look-fcap-title"
            } else {
                "look-cap-title"
            },
            "library.look.caption_title",
        ),
        (
            CoverCaption::Hover,
            if for_focus {
                "look-fcap-hover"
            } else {
                "look-cap-hover"
            },
            "library.look.caption_hover",
        ),
        (
            CoverCaption::None,
            if for_focus {
                "look-fcap-none"
            } else {
                "look-cap-none"
            },
            "library.look.caption_none",
        ),
    ];
    v_flex()
        .gap_1()
        .child(control_label(t("library.look.under_covers"), cx))
        .child(segmented_bar(
            items.into_iter().map(|(value, id, key)| {
                Segment::new(id, t(key), current == value, move |cx| {
                    persist_ui(cx, move |u| {
                        if for_focus {
                            u.library_focus_cover_caption = Some(value);
                        } else {
                            u.cover_caption = value;
                        }
                    });
                })
            }),
            cx,
        ))
        .into_any_element()
}

pub(super) struct TabLookState {
    pub(super) cover_shape: CoverShape,
    pub(super) list_row_size: ListRowSize,
    pub(super) focus_cover_size: FocusCoverSize,
    pub(super) tile_rem: f32,
    pub(super) per_tab: bool,
}

/// Build the immediate layout-specific controls rendered directly under the layout cards.
fn build_immediate_controls(
    layout: LibraryLayout,
    tab_state: &TabLookState,
    ui: &UiPrefs,
    tile_slider: &Entity<SliderState>,
    rem_px: f32,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> Vec<AnyElement> {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let mono = theme.mono_font_family.clone();
    let mut controls = match layout {
        LibraryLayout::Grid => {
            let px_readout = format!("{} px", (tab_state.tile_rem * rem_px).round() as u32);
            vec![
                v_flex()
                    .debug_selector(|| "look-section-tile-size".into())
                    .gap_1()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(control_label(t("library.toolbar.tile_size"), cx))
                            .child(
                                div()
                                    .text_xs()
                                    .font_family(mono)
                                    .text_color(muted)
                                    .child(px_readout),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_1()
                            .child(Icon::new(IconName::Grid3x3).xsmall().text_color(muted))
                            .child(
                                div()
                                    .debug_selector(|| "look-tile-slider-wrap".into())
                                    .flex_1()
                                    .min_w_0()
                                    .px_2p5()
                                    .py_0p5()
                                    .child(
                                        Slider::new(tile_slider)
                                            .accessibility_label(t("library.toolbar.tile_size"))
                                            .w_full(),
                                    ),
                            )
                            .child(Icon::new(IconName::Grid2x2).xsmall().text_color(muted)),
                    )
                    .into_any_element(),
                caption_control(ui.cover_caption, false, cx),
            ]
        }
        LibraryLayout::Focus => {
            let focus_size = tab_state.focus_cover_size;
            let focus_columns = ui.library_focus_columns.min(3);
            vec![
                v_flex()
                    .debug_selector(|| "look-section-focus-size".into())
                    .gap_1()
                    .child(control_label(t("library.look.focus_size"), cx))
                    .child(segmented_bar(
                        [
                            (
                                FocusCoverSize::Small,
                                "look-focus-small",
                                "library.look.focus_small",
                            ),
                            (
                                FocusCoverSize::Medium,
                                "look-focus-medium",
                                "library.look.focus_medium",
                            ),
                            (
                                FocusCoverSize::Large,
                                "look-focus-large",
                                "library.look.focus_large",
                            ),
                        ]
                        .into_iter()
                        .map(|(value, id, key)| {
                            let view = view.clone();
                            Segment::new(id, t(key), focus_size == value, move |cx| {
                                view.update(cx, |this, cx| this.set_focus_cover_size(value, cx))
                                    .ok();
                            })
                        }),
                        cx,
                    ))
                    .into_any_element(),
                v_flex()
                    .debug_selector(|| "look-section-focus-columns".into())
                    .gap_1()
                    .child(control_label(t("library.look.focus_columns"), cx))
                    .child(segmented_bar(
                        [
                            (
                                0u32,
                                "look-focus-cols-auto",
                                t("library.look.focus_columns_auto"),
                            ),
                            (1, "look-focus-cols-1", SharedString::from("1")),
                            (2, "look-focus-cols-2", SharedString::from("2")),
                            (3, "look-focus-cols-3", SharedString::from("3")),
                        ]
                        .into_iter()
                        .map(|(value, id, label)| {
                            let view = view.clone();
                            Segment::new(id, label, focus_columns == value, move |cx| {
                                view.update(cx, |this, cx| {
                                    this.set_focus_columns(value as usize, cx)
                                })
                                .ok();
                            })
                        }),
                        cx,
                    ))
                    .into_any_element(),
                caption_control(ui.focus_cover_caption(), true, cx),
            ]
        }
        LibraryLayout::List => {
            let row_size = tab_state.list_row_size;
            let cols = ui.library_list_columns;
            vec![
                v_flex()
                    .debug_selector(|| "look-section-row-size".into())
                    .gap_1()
                    .child(control_label(t("library.look.row_size"), cx))
                    .child(segmented_bar(
                        [
                            (
                                ListRowSize::Compact,
                                "look-row-compact",
                                "library.look.row_size_compact",
                            ),
                            (
                                ListRowSize::Medium,
                                "look-row-medium",
                                "library.look.row_size_medium",
                            ),
                            (
                                ListRowSize::Large,
                                "look-row-large",
                                "library.look.row_size_large",
                            ),
                        ]
                        .into_iter()
                        .map(|(value, id, key)| {
                            let view = view.clone();
                            Segment::new(id, t(key), row_size == value, move |cx| {
                                view.update(cx, |this, cx| this.set_list_row_size(value, cx))
                                    .ok();
                            })
                        }),
                        cx,
                    ))
                    .into_any_element(),
                v_flex()
                    .gap_1()
                    .child(control_label(t("library.look.columns"), cx))
                    .child(
                        h_flex()
                            .debug_selector(|| "look-section-columns".into())
                            .w_full()
                            .flex_wrap()
                            .gap_1p5()
                            .child(toggle_pill(
                                "look-col-store",
                                t("library.list.store"),
                                cols.store,
                                |cx| {
                                    persist_ui(cx, |u| {
                                        u.library_list_columns.store = !u.library_list_columns.store
                                    })
                                },
                                cx,
                            ))
                            .child(toggle_pill(
                                "look-col-size",
                                t("library.list.size"),
                                cols.size,
                                |cx| {
                                    persist_ui(cx, |u| {
                                        u.library_list_columns.size = !u.library_list_columns.size
                                    })
                                },
                                cx,
                            ))
                            .child(toggle_pill(
                                "look-col-playtime",
                                t("library.list.playtime"),
                                cols.playtime,
                                |cx| {
                                    persist_ui(cx, |u| {
                                        u.library_list_columns.playtime =
                                            !u.library_list_columns.playtime
                                    })
                                },
                                cx,
                            ))
                            .child(toggle_pill(
                                "look-col-last-played",
                                t("library.list.last_played"),
                                cols.last_played,
                                |cx| {
                                    persist_ui(cx, |u| {
                                        u.library_list_columns.last_played =
                                            !u.library_list_columns.last_played
                                    })
                                },
                                cx,
                            ))
                            .child(toggle_pill(
                                "look-col-status",
                                t("library.list.status"),
                                cols.status,
                                |cx| {
                                    persist_ui(cx, |u| {
                                        u.library_list_columns.status =
                                            !u.library_list_columns.status
                                    })
                                },
                                cx,
                            ))
                            .child(toggle_pill(
                                "look-col-compat",
                                t("library.list.compat"),
                                cols.compat,
                                |cx| {
                                    persist_ui(cx, |u| {
                                        u.library_list_columns.compat =
                                            !u.library_list_columns.compat
                                    })
                                },
                                cx,
                            )),
                    )
                    .into_any_element(),
            ]
        }
    };
    controls.push(switch_row(
        "look-group-copies",
        t("library.look.group_copies"),
        ui.group_copies,
        |next, cx| persist_ui(cx, move |u| u.group_copies = next),
        cx,
    ));
    controls
}

/// Reset visual display preferences to defaults.
fn reset_display_defaults(cx: &App) {
    let defaults = UiPrefs::default();
    persist_ui(cx, move |u| {
        u.tile_size = defaults.tile_size;
        u.cover_shape = defaults.cover_shape;
        u.cover_fit = defaults.cover_fit;
        u.cover_corners = defaults.cover_corners;
        u.cover_caption = defaults.cover_caption;
        u.cover_hover = defaults.cover_hover;
        u.density = defaults.density;
        u.cover_favourite = defaults.cover_favourite;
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
        u.library_focus_cover_caption = defaults.library_focus_cover_caption;
        u.library_list_columns = defaults.library_list_columns;
        u.library_list_row_size = defaults.library_list_row_size;
        u.library_open_details_on_select = defaults.library_open_details_on_select;
    });
}

impl LibraryView {
    /// The layout-aware Display popover pill button and popover body.
    pub(super) fn render_look_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let view: WeakEntity<LibraryView> = cx.entity().downgrade();
        let tile_slider = self.tile_slider.clone();
        let layout = self.layout;
        let selecting = self.selection.is_active();
        let open = self.look_open;
        let open_section = self.look_section;
        let (_, layout_icon, layout_name) = layout_button(layout);

        Popover::new("library-look-popover")
            .anchor(Anchor::TopRight)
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
                            tile_rem: lib.tile_rem,
                            per_tab: lib.active_tab.is_some(),
                        }
                    })
                    .unwrap_or(TabLookState {
                        cover_shape: ui.cover_shape,
                        list_row_size: ui.library_list_row_size,
                        focus_cover_size: ui.library_focus_cover_size,
                        tile_rem: ui.tile_size,
                        per_tab: false,
                    });
                let tab_hint = tab_state.per_tab.then(|| t("library.look.per_tab_hint"));
                let visible = irori_ui::style::visible_bounds(window);
                let rem = window.rem_size();
                let max_h = (visible.size.height - rem * 11.).max(rem * 12.);
                let select_view = view.clone();
                let more_view = view.clone();
                let immediate = build_immediate_controls(
                    layout,
                    &tab_state,
                    ui,
                    &tile_slider,
                    f32::from(rem),
                    &view,
                    cx,
                );
                let accordions =
                    build_accordions(layout, &tab_state, ui, top_section, open_section, &view, cx);

                v_flex()
                    .id("library-look-panel")
                    .debug_selector(|| "library-look-panel".into())
                    .w(rems(22.5))
                    .gap_2p5()
                    .child(
                        v_flex().w_full().max_h(max_h).child(
                            v_flex().flex_1().overflow_hidden().child(
                                div().flex_1().overflow_hidden().child(
                                    v_flex()
                                        .id("library-look-body")
                                        .debug_selector(|| "library-look-body".into())
                                        .size_full()
                                        .overflow_y_scrollbar()
                                        .pr_2()
                                        .gap_2p5()
                                        .child(layout_cards(layout, tab_hint, &view, cx))
                                        .children(immediate)
                                        .child(separator(cx))
                                        .children(accordions),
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
                                            .xsmall()
                                            .ghost()
                                            .icon(IconName::RotateCcw)
                                            .tooltip(t("library.look.reset"))
                                            .on_click(|_, _, cx| reset_display_defaults(cx)),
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
