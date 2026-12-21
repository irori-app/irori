//! Pinned library tabs (built-in presets and user collections) in the sidebar,
//! in both expanded and collapsed modes.

use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, rems,
};
use irori_library::PinnedSidebarEntry;
use irori_ui::i18n::t;
use irori_ui::models::models;
use irori_ui::nav::{Route, navigator};
use irori_ui::style::{KeyboardFocusable as _, SidebarPalette, caption};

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
        let on_library = *navigator(cx).read(cx).current() == Route::Library;
        let (primary, sidebar_surfaces) = {
            let theme = cx.theme();
            (
                theme.primary,
                irori_ui::glass::chrome_surfaces(&[theme.sidebar, theme.sidebar_accent], cx),
            )
        };
        let palette = SidebarPalette::new(cx);
        let hover_bg = irori_ui::surface::hover_wash(cx);
        let (active_fg, fg) = (palette.selected_text, palette.text);
        let rows: Vec<AnyElement> = self
            .cached
            .iter()
            .map(|entry| {
                let selected = on_library && irori_library::is_sidebar_pin_active(&entry.pin, cx);
                let colour = irori_ui::categories::colour(entry.colour.as_deref(), cx);
                let selector = entry.id.clone();
                let click_pin = entry.pin.clone();
                let menu_pin = entry.pin.clone();
                let can_drop_pin = entry.pin.clone();
                let drop_pin = entry.pin.clone();
                let tooltip = entry.name.clone();
                let tone = colour.unwrap_or(primary);
                let row_text_colour = if selected {
                    colour.map_or(active_fg, |c| {
                        irori_ui::style::legible(
                            c,
                            &sidebar_surfaces,
                            irori_ui::style::TEXT_CONTRAST,
                            cx,
                        )
                    })
                } else {
                    fg
                };
                let collapsed_icon_colour = match colour {
                    Some(c) => irori_ui::style::legible(
                        c,
                        &sidebar_surfaces,
                        irori_ui::style::ICON_CONTRAST,
                        cx,
                    ),
                    None if selected => palette.selected_icon,
                    None => palette.icon,
                };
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
                            d.child(irori_ui::surface::icon_halo(
                                entry.icon,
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
                        d.tooltip(move |window, cx| {
                            irori_ui::tooltip::plain(tooltip.clone(), window, cx)
                        })
                    })
                    .on_click(move |_, _, cx| {
                        irori_library::show_sidebar_pin(click_pin.clone(), cx)
                    })
                    .can_drop(move |value, _, cx| {
                        value
                            .downcast_ref::<irori_library::DraggedGame>()
                            .is_some_and(|game| {
                                irori_library::can_add_game_to_pin(game.id(), &can_drop_pin, cx)
                            })
                    })
                    .drag_over::<irori_library::DraggedGame>(move |style, _, _, _| {
                        style
                            .bg(tone.opacity(0.28))
                            .border_color(tone)
                            .text_color(active_fg)
                    })
                    .on_drop(move |game: &irori_library::DraggedGame, window, cx| {
                        irori_library::add_game_to_pin(
                            game.id(),
                            game.title(),
                            &drop_pin,
                            window,
                            cx,
                        );
                    })
                    .context_menu(move |menu, _, cx| {
                        irori_library::pinned_sidebar_menu(menu, &menu_pin, cx)
                    })
                    .into_any_element()
            })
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
