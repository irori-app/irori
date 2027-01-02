//! Pinned library tabs (built-in presets and user collections) in the sidebar,
//! in both expanded and collapsed modes.

use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Point, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px, rems,
};
use irori_library::{PinnedSidebarEntry, SidebarPin};
use irori_ui::categories::CategoryIcon;
use irori_ui::i18n::t;
use irori_ui::models::models;
use irori_ui::nav::{Route, navigator};
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, SidebarPalette, caption, legible};

/// Floating drag preview while reordering pinned presets and collections
/// inside the sidebar's Pinned section.
#[derive(Clone)]
struct DraggedSidebarPin {
    pin: SidebarPin,
    name: SharedString,
    icon: CategoryIcon,
    colour: Option<String>,
    cursor_offset: Point<Pixels>,
}

impl Render for DraggedSidebarPin {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let tone =
            irori_ui::categories::colour(self.colour.as_deref(), cx).unwrap_or(theme.primary);
        let icon_fg = legible(tone, &[theme.popover], ICON_CONTRAST, cx);
        div().child(
            h_flex()
                .debug_selector(|| "dragged-sidebar-pin-pill".into())
                .relative()
                .left(self.cursor_offset.x + px(12.))
                .top(self.cursor_offset.y - px(12.))
                .gap_2()
                .px_3()
                .py_1p5()
                .rounded_full()
                .bg(theme.popover.opacity(0.94))
                .text_color(theme.popover_foreground)
                .border_1()
                .border_color(tone.opacity(0.65))
                .shadow_md()
                .text_xs()
                .font_semibold()
                .items_center()
                .child(
                    Icon::new(self.icon)
                        .xsmall()
                        .flex_shrink_0()
                        .text_color(icon_fg),
                )
                .child(div().max_w(rems(14.)).truncate().child(self.name.clone())),
        )
    }
}

struct PinRowStyle {
    collapsed: bool,
    on_library: bool,
    can_reorder: bool,
    primary: Hsla,
    sidebar_surfaces: [Hsla; 2],
    palette: SidebarPalette,
    hover_bg: Hsla,
}

fn render_pin_row(entry: &PinnedSidebarEntry, style: &PinRowStyle, cx: &mut App) -> AnyElement {
    let collapsed = style.collapsed;
    let can_reorder = style.can_reorder;
    let selected = style.on_library && irori_library::is_sidebar_pin_active(&entry.pin, cx);
    let colour = irori_ui::categories::colour(entry.colour.as_deref(), cx);
    let selector = entry.id.clone();
    let click_pin = entry.pin.clone();
    let menu_pin = entry.pin.clone();
    let can_drop_pin = entry.pin.clone();
    let drop_pin = entry.pin.clone();
    let tooltip = entry.name.clone();
    let tone = colour.unwrap_or(style.primary);
    let (active_fg, fg) = (style.palette.selected_text, style.palette.text);
    let row_text_colour = if selected {
        colour.map_or(active_fg, |c| {
            legible(
                c,
                &style.sidebar_surfaces,
                irori_ui::style::TEXT_CONTRAST,
                cx,
            )
        })
    } else {
        fg
    };
    let collapsed_icon_colour = match colour {
        Some(c) => legible(c, &style.sidebar_surfaces, ICON_CONTRAST, cx),
        None if selected => style.palette.selected_icon,
        None => style.palette.icon,
    };
    let hover_bg = style.hover_bg;
    h_flex()
        .id(ElementId::Name(entry.id.clone()))
        .debug_selector(move || selector.to_string())
        .keyboard_focusable(cx)
        .h(rems(if collapsed {
            super::COLLAPSED_ITEM_H_REM
        } else {
            2.3
        }))
        .when_else(
            collapsed,
            |d| d.justify_center().px_0(),
            |d| d.px_2().gap_2(),
        )
        .rounded_full()
        .border_1()
        .cursor_pointer()
        .text_sm()
        .text_color(row_text_colour)
        .when(selected, |d| {
            d.bg(tone.opacity(0.16))
                .border_color(tone.opacity(0.45))
                .font_semibold()
        })
        .when(!selected, |d| {
            d.border_color(gpui_kit::transparent_black())
                .hover(move |s| s.bg(hover_bg).text_color(active_fg))
        })
        .when_else(
            collapsed,
            |d| {
                d.child(
                    Icon::new(entry.icon)
                        .size(rems(super::COLLAPSED_ICON_REM))
                        .flex_shrink_0()
                        .text_color(collapsed_icon_colour),
                )
            },
            |d| {
                d.child(irori_ui::surface::icon_halo_for(
                    entry.icon.into_icon(),
                    tone,
                    rems(1.45),
                    cx,
                ))
            },
        )
        .when(!collapsed, |d| {
            d.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_nowrap()
                    .truncate()
                    .child(entry.name.clone()),
            )
        })
        .when(collapsed, |d| {
            d.tooltip(move |window, cx| irori_ui::tooltip::plain(tooltip.clone(), window, cx))
        })
        .on_click(move |_, _, cx| {
            super::clear_active_addon_page(cx);
            irori_library::show_sidebar_pin(click_pin.clone(), cx);
        })
        .can_drop(move |value, _, cx| {
            if let Some(game) = value.downcast_ref::<irori_library::DraggedGame>() {
                return irori_library::can_add_game_to_pin(game.id(), &can_drop_pin, cx);
            }
            if can_reorder && let Some(dragged) = value.downcast_ref::<DraggedSidebarPin>() {
                return dragged.pin != can_drop_pin;
            }
            false
        })
        .drag_over::<irori_library::DraggedGame>(move |style, _, _, _| {
            style
                .bg(tone.opacity(0.28))
                .border_color(tone)
                .text_color(active_fg)
        })
        .on_drop(move |game: &irori_library::DraggedGame, window, cx| {
            irori_library::add_game_to_pin(game.id(), game.title(), &drop_pin, window, cx);
        })
        .when(can_reorder, |d| {
            let dragged = DraggedSidebarPin {
                pin: entry.pin.clone(),
                name: entry.name.clone(),
                icon: entry.icon,
                colour: entry.colour.clone(),
                cursor_offset: Point::default(),
            };
            let target_pin = entry.pin.clone();
            d.on_drag(dragged, |d, cursor_offset, _, cx| {
                let mut preview = d.clone();
                preview.cursor_offset = cursor_offset;
                cx.new(|_| preview)
            })
            .drag_over::<DraggedSidebarPin>(move |style, _, _, cx| {
                style
                    .bg(cx.theme().drop_target)
                    .border_color(tone.opacity(0.65))
            })
            .on_drop(move |dragged: &DraggedSidebarPin, _, cx| {
                irori_library::move_sidebar_pin(&dragged.pin, &target_pin, cx);
            })
        })
        .context_menu(move |menu, _, cx| irori_library::pinned_sidebar_menu(menu, &menu_pin, cx))
        .into_any_element()
}

/// The pinned library tabs and collections, one click from anywhere. Hides
/// itself when nothing is pinned. A view of its own so pinning, renaming or
/// recolouring items redraws only it.
pub(crate) struct SavedViewsNav {
    /// Following the library's criteria, once a library view exists, to
    /// mark the tab or collection it shows.
    filters: Option<Subscription>,
    cached: Vec<PinnedSidebarEntry>,
    collapsed: bool,
    _subscriptions: Vec<Subscription>,
}

impl SavedViewsNav {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let m = models(cx).clone();
        let saved = irori_library::saved_views(cx);
        let cached = irori_library::pinned_sidebar_entries(cx);
        let rebuild = |this: &mut Self, cx: &mut Context<Self>| {
            this.cached = irori_library::pinned_sidebar_entries(cx);
            cx.notify();
        };
        Self {
            filters: None,
            cached,
            collapsed: false,
            _subscriptions: vec![
                // Categories pinned, renamed or recoloured.
                cx.observe(&m.library, move |this, _, cx| rebuild(this, cx)),
                // Built-in presets pinned/unpinned or active tab changed.
                cx.observe(&saved, move |this, _, cx| rebuild(this, cx)),
                // UI language change updates localized preset labels.
                cx.observe(&m.settings, move |this, _, cx| rebuild(this, cx)),
                cx.observe(&navigator(cx), |_, _, cx| cx.notify()),
            ],
        }
    }

    pub(crate) fn set_collapsed(&mut self, collapsed: bool) {
        self.collapsed = collapsed;
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.cached.is_empty()
    }
}

impl Render for SavedViewsNav {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.filters.is_none()
            && let Some(filters) = irori_library::active_filters(cx)
        {
            self.filters = Some(cx.observe(&filters, |_, _, cx| cx.notify()));
        }
        if self.cached.is_empty() {
            return v_flex();
        }
        let collapsed = self.collapsed;
        let on_library = super::active_addon_page(cx).is_none()
            && *navigator(cx).read(cx).current() == Route::Library;
        let (primary, sidebar_surfaces) = {
            let theme = cx.theme();
            (
                theme.primary,
                irori_ui::glass::chrome_surfaces(&[theme.sidebar, theme.sidebar_accent], cx),
            )
        };
        let palette = SidebarPalette::new(cx);
        let style = PinRowStyle {
            collapsed,
            on_library,
            can_reorder: self.cached.len() > 1,
            primary,
            sidebar_surfaces,
            palette,
            hover_bg: irori_ui::surface::hover_wash(cx),
        };
        let rows: Vec<AnyElement> = self
            .cached
            .iter()
            .map(|entry| render_pin_row(entry, &style, cx))
            .collect();

        v_flex()
            .w_full()
            .when_else(collapsed, |d| d.gap_1(), |d| d.gap_0p5())
            .when_else(
                collapsed,
                |d| d.child(super::collapsed_divider(cx)),
                |d| {
                    d.child(
                        div().px_3().pt_5().pb_2().child(
                            caption(t("shell.nav.pinned"), cx)
                                .whitespace_nowrap()
                                .text_color(palette.caption),
                        ),
                    )
                },
            )
            .children(rows)
    }
}
