//! The library's view tabs and toolbar: search, filters, sort (with grouping),
//! surprise me, layout switch, and the layout-aware Look popover. With a top
//! row ("Continue playing", favourites), which no filter changes, the tabs and
//! toolbar sit together under that row in the list and stay at the list's top
//! once the row scrolls away.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, MoveDown, MoveUp};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Selectable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Context, Focusable as _, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Pixels, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, ease_out_quint, point, px,
    rems,
};
use irori_core::Runner;
use irori_services::StoreFilter;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};

use super::{Item, LibraryView, item_rem};
use crate::chips::{self, FilterChipKind};
use crate::filter::{AccountFilter, Grouping, ViewFilter};
use crate::{grid, views};

/// Height of the tabs + toolbar block before it was first measured, in rem.
pub(super) const TOOLBAR_REM: f32 = 5.5;

impl LibraryView {
    /// Expand the search field (if collapsed) and move keyboard focus into it.
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_open = true;
        self.search.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    /// Type to search: a printable key the grid or list doesn't use itself
    /// expands and focuses the search field and adds its character to the query.
    pub(super) fn type_to_search(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.grid_focus.is_focused(window) {
            return;
        }
        let Some(text) = super::typed_search_text(&event.keystroke) else {
            return;
        };
        cx.stop_propagation();
        self.search_open = true;
        self.search.update(cx, |s, cx| {
            let query = s.value();
            s.set_value(query, window, cx);
            s.focus(window, cx);
            s.insert(text, window, cx);
        });
        cx.notify();
    }

    /// Unified single-line top bar shared identically across `Browse` and
    /// `Focus` modes:
    /// - Left: collection tabs + unified `Edit tabs` (`✎`) + icon-only Filters
    /// - Right: compact search + Shuffle (`🎲`) + unified `View ▾` trigger
    ///
    /// Active filter chips appear below only when filters are active.
    pub(super) fn render_toolbar_block(
        &mut self,
        filter: &ViewFilter,
        trailing: Option<AnyElement>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let parts = self.build_narrowing_parts(filter, window, cx);
        let display = self.render_display_controls(cx);
        let divider = irori_ui::surface::hairline_color(cx);

        let left_extras = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1p5()
            .child(div().w(px(1.)).h(rems(0.95)).mx_0p5().bg(divider))
            .child(parts.filters_trigger)
            .children(parts.account_switcher)
            .into_any_element();

        let right_controls = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1p5()
            .track_focus(self.nav_focus.band(super::gamepad_nav::Band::Toolbar))
            .on_key_down(cx.listener(|this, e, window, cx| {
                this.on_band_key_down(super::gamepad_nav::Band::Toolbar, e, window, cx);
            }))
            .child(parts.search_box)
            .child(display)
            .children(trailing)
            .into_any_element();

        let top_bar =
            match self.render_view_tabs(filter, Some(left_extras), Some(right_controls), cx) {
                Some(tabs_row) => tabs_row,
                None => {
                    let fallback_parts = self.build_narrowing_parts(filter, window, cx);
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .flex_wrap()
                        .track_focus(self.nav_focus.band(super::gamepad_nav::Band::Toolbar))
                        .on_key_down(cx.listener(|this, e, window, cx| {
                            this.on_band_key_down(super::gamepad_nav::Band::Toolbar, e, window, cx);
                        }))
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .child(fallback_parts.filters_trigger)
                                .children(fallback_parts.account_switcher),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .child(fallback_parts.search_box)
                                .child(self.render_display_controls(cx)),
                        )
                        .into_any_element()
                }
            };

        let emulated_bar = self.render_emulated_systems_bar(filter, cx);
        let score_banner = self.render_score_fetch_banner(filter, cx);
        v_flex()
            .w_full()
            .gap_2()
            .child(top_bar)
            .children(emulated_bar)
            .children(parts.chips_row)
            .children(score_banner)
            .into_any_element()
    }

    fn build_narrowing_parts(
        &mut self,
        filter: &ViewFilter,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> NarrowingParts {
        let user = models(cx).library.read(cx).user.clone();
        let col_tabs = views::all_collection_tabs(&user);
        let active_tab =
            chips::active_tab_for_collections(filter, self.active_tab.as_ref(), &col_tabs);
        let filter_chips = chips::active_filter_chips(filter, active_tab.as_ref(), &user);
        let active = filter_chips.len();
        let sort = filter.sort;
        let group = filter.group;
        let panel = self.filters_panel.clone();
        let filters_tooltip = {
            let order = crate::i18n::sort_summary_label(sort, filter.score_provider);
            let mut parts = vec![
                t("library.toolbar.filters_tooltip").to_string(),
                t_args("library.toolbar.filters_sort_summary", &[("order", &order)]).to_string(),
            ];
            if group != Grouping::None {
                parts.push(
                    t_args(
                        "library.toolbar.filters_group_summary",
                        &[("group", &group.label())],
                    )
                    .to_string(),
                );
            }
            SharedString::from(parts.join(" · "))
        };

        let anchor_bottom = panel.read(cx).anchor_bottom();
        let panel_for_anchor = panel.clone();
        let filters_open = self.filters_open;
        let anchor_measure = canvas(
            move |bounds, _, cx| {
                let bottom = bounds.bottom();
                let moved = anchor_bottom
                    .get()
                    .is_none_or(|prev| (prev - bottom).abs() > px(0.5));
                if moved {
                    anchor_bottom.set(Some(bottom));
                    if filters_open {
                        panel_for_anchor.update(cx, |_, cx| cx.notify());
                    }
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let theme = cx.theme();
        let primary = theme.primary;
        let chip_fg = legible(primary, &[theme.background], TEXT_CONTRAST, cx);
        let chip_bg = primary.opacity(0.14);
        let chip_hover = primary.opacity(0.24);
        let chip_border = primary.opacity(0.36);

        let multi_account_stores: Vec<(Runner, Vec<(String, String)>)> = {
            let accounts_model = models(cx).accounts.read(cx);
            Runner::ALL
                .iter()
                .copied()
                .filter_map(|runner| {
                    let signed_in: Vec<(String, String)> = accounts_model
                        .accounts(runner)
                        .iter()
                        .filter(|a| a.signed_in)
                        .map(|a| {
                            let display = if a.display_name.trim().is_empty() {
                                a.account_id.clone()
                            } else {
                                a.display_name.clone()
                            };
                            (a.account_id.clone(), display)
                        })
                        .collect();
                    (signed_in.len() >= 2).then_some((runner, signed_in))
                })
                .collect()
        };

        let active_account_label: Option<String> = filter.account.as_ref().and_then(|acc| {
            multi_account_stores
                .iter()
                .find(|(r, _)| *r == acc.runner)
                .and_then(|(_, list)| {
                    list.iter()
                        .find(|(id, _)| id == &acc.account_id)
                        .map(|(_, name)| name.clone())
                })
        });

        let account_switcher = (!multi_account_stores.is_empty()).then(|| {
            let several_stores = multi_account_stores.len() > 1;
            let active_account = filter.account.clone();
            let button_label: SharedString = active_account_label
                .clone()
                .map(SharedString::from)
                .unwrap_or_else(|| t("library.toolbar.all_accounts"));
            let filters_entity = self.filters.clone();
            Button::new("library-account-filter")
                .debug_selector(|| "library-account-filter".into())
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::CircleUser)
                .selected(active_account.is_some())
                .tooltip(t("library.filters.section.account"))
                .label(button_label)
                .dropdown_menu(move |menu, _, _| {
                    let clear_entity = filters_entity.clone();
                    let active_for_clear = active_account.clone();
                    let mut menu = menu.item(
                        PopupMenuItem::new(t("library.toolbar.all_accounts"))
                            .checked(active_account.is_none())
                            .on_click(move |_, _, cx| {
                                let prev = active_for_clear.clone();
                                clear_entity.update(cx, |m, cx| {
                                    m.update(
                                        move |f| {
                                            if let Some(prev_acc) = &prev
                                                && f.store == StoreFilter::Store(prev_acc.runner)
                                            {
                                                f.store = StoreFilter::All;
                                            }
                                            f.account = None;
                                        },
                                        cx,
                                    );
                                });
                            }),
                    );
                    for (runner, list) in &multi_account_stores {
                        let runner = *runner;
                        menu = menu.separator();
                        for (account_id, display_name) in list {
                            let label = if several_stores {
                                format!("{display_name} ({})", runner.store_name())
                            } else {
                                display_name.clone()
                            };
                            let checked = active_account
                                .as_ref()
                                .is_some_and(|a| a.runner == runner && a.account_id == *account_id);
                            let pick_entity = filters_entity.clone();
                            let picked_id = account_id.clone();
                            menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                                move |_, _, cx| {
                                    let id = picked_id.clone();
                                    pick_entity.update(cx, |m, cx| {
                                        m.update(
                                            move |f| {
                                                f.store = StoreFilter::Store(runner);
                                                f.account = Some(AccountFilter {
                                                    runner,
                                                    account_id: id,
                                                });
                                            },
                                            cx,
                                        );
                                    });
                                },
                            ));
                        }
                    }
                    menu
                })
        });

        let chip_elements: Vec<AnyElement> = filter_chips
            .into_iter()
            .map(|chip| {
                let kind = chip.kind;
                let label = if kind == FilterChipKind::Account {
                    active_account_label.clone().unwrap_or(chip.label)
                } else {
                    chip.label
                };
                let remove_tip = t_args("library.toolbar.remove_filter", &[("label", &label)]);
                let chip_id = SharedString::from(format!("library-filter-chip-{}", kind.id()));
                h_flex()
                    .id(chip_id.clone())
                    .debug_selector(move || chip_id.to_string())
                    .keyboard_focusable(cx)
                    .flex_shrink_0()
                    .h(rems(1.6))
                    .pl_2p5()
                    .pr_1p5()
                    .gap_1()
                    .items_center()
                    .rounded_full()
                    .bg(chip_bg)
                    .border_1()
                    .border_color(chip_border)
                    .text_xs()
                    .font_medium()
                    .text_color(chip_fg)
                    .cursor_pointer()
                    .hover(move |s| s.bg(chip_hover))
                    .tooltip(move |window, cx| Tooltip::new(remove_tip.clone()).build(window, cx))
                    .child(div().max_w(rems(14.)).truncate().child(label))
                    .child(Icon::new(IconName::X).xsmall())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.update_filter(|f| chips::remove_filter_chip(f, kind), cx);
                    }))
                    .into_any_element()
            })
            .collect();

        let clear_chips = (active > 0).then(|| {
            Button::new("library-clear-filter-chips")
                .debug_selector(|| "library-clear-filter-chips".into())
                .xsmall()
                .ghost()
                .rounded_full()
                .label(t("library.toolbar.clear_filters"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.update_filter(ViewFilter::reset_filters, cx);
                }))
        });

        let search_tooltip = super::search_placeholder_for(active_tab.as_ref(), false, &user);
        let has_exo = models(cx)
            .library
            .read(cx)
            .snapshot
            .games
            .iter()
            .any(|g| g.exo_collection.is_some());
        let search_expanded = self.search_open || self.search_help_open || !filter.query.is_empty();
        let search_focused = self.search.focus_handle(cx).is_focused(window);
        let hairline = irori_ui::surface::hairline_color(cx);
        let muted = theme.muted_foreground;
        let secondary = theme.secondary;
        let search_expand_delta =
            if irori_ui::style::visible_size(window).width >= window.rem_size() * 68. {
                16.3
            } else {
                12.8
            };
        let search_box = if search_expanded {
            let help_popover = self.render_search_help_popover(has_exo, cx);
            h_flex()
                .id("library-search")
                .debug_selector(|| "library-search".into())
                .h(rems(1.75))
                .pl_2p5()
                .pr_1()
                .gap_1()
                .items_center()
                .rounded_full()
                .bg(secondary)
                .border_1()
                .border_color(if search_focused || self.search_help_open {
                    primary.opacity(0.65)
                } else {
                    hairline
                })
                .overflow_hidden()
                .flex_shrink_0()
                .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                    if !this.any_popover_open() {
                        this.step_band(super::gamepad_nav::Band::Toolbar, false, window, cx);
                        cx.stop_propagation();
                    }
                }))
                .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                    if !this.any_popover_open() {
                        this.step_band(super::gamepad_nav::Band::Toolbar, true, window, cx);
                        cx.stop_propagation();
                    }
                }))
                .capture_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                    if e.keystroke.key == "escape" {
                        this.escape_search(window, cx);
                        cx.stop_propagation();
                    }
                }))
                .child(
                    Icon::new(IconName::Search)
                        .xsmall()
                        .text_color(muted)
                        .flex_shrink_0(),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&self.search)
                            .appearance(false)
                            .small()
                            .cleanable(true),
                    ),
                )
                .child(div().flex_shrink_0().child(help_popover))
                .with_animation(
                    "library-search-expand",
                    Animation::new(irori_ui::motion::QUICK).with_easing(ease_out_quint()),
                    move |el, t| {
                        el.w(rems(2.2 + search_expand_delta * t))
                            .opacity(0.6 + 0.4 * t)
                    },
                )
                .into_any_element()
        } else {
            div()
                .flex_shrink_0()
                .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space")
                        && !e.keystroke.modifiers.modified()
                    {
                        this.focus_search(window, cx);
                        cx.stop_propagation();
                    }
                }))
                .child(
                    Button::new("library-search-trigger")
                        .debug_selector(|| "library-search-trigger".into())
                        .small()
                        .outline()
                        .rounded_full()
                        .icon(IconName::Search)
                        .accessibility_label(search_tooltip.clone())
                        .tooltip(search_tooltip)
                        .on_click(cx.listener(|this, _, window, cx| this.focus_search(window, cx))),
                )
                .into_any_element()
        };

        let filters_trigger = div()
            .relative()
            .flex_shrink_0()
            .debug_selector(|| "library-filters-trigger".into())
            .child(anchor_measure)
            .child(
                Popover::new("library-filters-popover")
                    .appearance(false)
                    .open(self.filters_open)
                    .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                        if this.filters_open != *open {
                            this.filters_open = *open;
                            cx.notify();
                        }
                    }))
                    .trigger(
                        Button::new("library-filters")
                            .small()
                            .outline()
                            .rounded_full()
                            .icon(IconName::ListFilter)
                            .selected(active > 0)
                            .accessibility_label(if active > 0 {
                                t_args(
                                    "library.toolbar.filters_active",
                                    &[("count", &active.to_string())],
                                )
                            } else {
                                t("library.toolbar.filters")
                            })
                            .tooltip(filters_tooltip)
                            .when(active > 0, |b| b.label(active.to_string())),
                    )
                    .content(move |_, _, _| panel.clone()),
            )
            .into_any_element();

        let chips_row = (!chip_elements.is_empty()).then(|| {
            h_flex()
                .w_full()
                .items_center()
                .flex_wrap()
                .gap_1p5()
                .children(chip_elements)
                .children(clear_chips)
                .into_any_element()
        });

        NarrowingParts {
            filters_trigger,
            account_switcher: account_switcher.map(IntoElement::into_any_element),
            search_box,
            chips_row,
        }
    }

    /// The tabs + toolbar block over the list, under the top row until that
    /// scrolls away, then held at the list's top. The list keeps an empty item
    /// of the block's measured height where it sits.
    pub(super) fn render_list_toolbar(
        &mut self,
        filter: &ViewFilter,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rem = window.rem_size();
        // GPUI's scroll-wheel listener adds the raw delta before `VirtualList`
        // prepaint clamps `scroll.offset().y` back to `[-max_scroll, 0]`.
        // Clamping here keeps the overlay aligned on the same frame when the
        // user scrolls past either end of the list.
        let offset = clamped_scroll_offset(
            self.scroll.offset().y,
            self.frame.content_height,
            self.scroll.bounds().size.height,
        );
        let top_kind = self.frame.top.as_ref().map(|(kind, _)| *kind);
        let row = rem
            * item_rem(
                Item::Top,
                top_kind,
                self.frame.top_card_height_rem,
                self.ui_prefs.library_top_collapsed,
                &self.frame.metrics,
            );
        let (y, stuck) = toolbar_placement(row, offset);
        let sticky_actions = stuck && self.ui_prefs.library_quick_controls;
        self.toolbar.offset = offset;
        self.toolbar.sticky_actions = sticky_actions;
        let trailing = sticky_actions.then(|| self.render_header_actions(cx));
        let toolbar = self.render_toolbar_block(filter, trailing, window, cx);
        let view = cx.entity().downgrade();
        // Its height sizes the list's empty item, and a scroll the list
        // applied while laying out (a key moving the selection) moves it.
        let follow = canvas(
            move |bounds, window, cx| {
                let needs_redraw = view
                    .update(cx, |this, _| {
                        let height = bounds.size.height;
                        let offset = clamped_scroll_offset(
                            this.scroll.offset().y,
                            this.frame.content_height,
                            this.scroll.bounds().size.height,
                        );
                        if (this.toolbar.height - height).abs() > px(0.5)
                            || (this.toolbar.offset - offset).abs() > px(0.5)
                        {
                            this.toolbar.height = height;
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if needs_redraw {
                    // `canvas` prepaint runs during `DrawPhase::Prepaint`, where
                    // `cx.notify()` marks the view dirty without waking the
                    // platform frame loop. Deferring notifies after `draw()`
                    // finishes so the corrective frame runs without waiting for
                    // another input event.
                    window.defer(cx, move |_, cx| {
                        view.update(cx, |_, cx| cx.notify()).ok();
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let theme = cx.theme();
        let surface = if stuck {
            irori_ui::glass::page(theme.background, cx)
        } else {
            theme
                .background
                .opacity(if theme.mode.is_dark() { 0.56 } else { 0.72 })
        };
        let border = irori_ui::surface::hairline_color(cx);
        div()
            .id("library-list-toolbar")
            .debug_selector(|| "library-list-toolbar".into())
            .absolute()
            .left_0()
            .right_0()
            .top(y)
            .px(rems(grid::EDGE_REM))
            .py_2p5()
            // Covers scroll under it: a click between its controls is not a
            // click on them, while the wheel still scrolls the list.
            .block_mouse_except_scroll()
            .bg(surface)
            .border_b_1()
            .border_color(border)
            .child(follow)
            .child(toolbar)
            .child(irori_ui::tour::mark(
                irori_ui::tour::anchors::LIBRARY_HEADER,
            ))
            .into_any_element()
    }

    /// Height of the list's empty item under the toolbar.
    pub(super) fn toolbar_height(&self, rem: Pixels) -> Pixels {
        if self.toolbar.height > px(0.) {
            self.toolbar.height
        } else {
            rem * TOOLBAR_REM
        }
    }

    /// Scroll `item` into view, as little as needed, clear of the toolbar
    /// held over the list's top.
    pub(super) fn reveal_item(&mut self, item: usize) {
        let sizes = self.frame.sizes.clone();
        let item_top = sizes[..item.min(sizes.len())]
            .iter()
            .fold(px(0.), |sum, s| sum + s.height);
        let item_height = sizes.get(item).map_or(px(0.), |s| s.height);
        let inset = if self.frame.toolbar_in_list {
            self.toolbar.height
        } else {
            px(0.)
        };
        let viewport = self.scroll.bounds().size.height;
        let offset =
            clamped_scroll_offset(self.scroll.offset().y, self.frame.content_height, viewport);
        let next = nearest_offset(item_top, item_height, offset, viewport, inset);
        if (next - offset).abs() > px(0.5) {
            self.scroll.set_offset(point(px(0.), -next));
        }
    }
}

struct NarrowingParts {
    filters_trigger: AnyElement,
    account_switcher: Option<AnyElement>,
    search_box: AnyElement,
    chips_row: Option<AnyElement>,
}

/// Measured toolbar over the list.
#[derive(Debug, Default)]
pub(super) struct ListToolbar {
    /// Its height, zero until first painted.
    pub height: Pixels,
    /// The list's scroll offset it was placed for.
    pub offset: Pixels,
    /// Whether the pinned tabs row currently carries the library header
    /// actions (mutually exclusive with the top section heading row).
    pub sticky_actions: bool,
}

pub(super) use super::helpers::{clamped_scroll_offset, nearest_offset, toolbar_placement};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::look::offers_background;
    use irori_core::settings::{LibraryBackground, UiPrefs};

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
}
