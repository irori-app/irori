//! The library's unified tab strip: built-in presets (`All`, `Installed`,
//! `Favorites`, `Recently added`) and dynamic/manual collections with direct
//! drag-and-drop reordering and context-menu tab management.
//!
//! Each tab automatically remembers its own layout, cover shape, size, sort,
//! and grouping in [`crate::views::TabViewPrefs`]. Turning
//! `iroriUi.libraryQuickControls` off hides the tab strip.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, canvas,
    div, point, px, rems, transparent_black,
};
use irori_services::CategoryRef;
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::style::KeyboardFocusable as _;

use super::LibraryView;
use super::tabs_manager::{DraggedTab, collection_tab_menu, simple_tab_menu};
use crate::chips::{self, PresetChip};
use crate::dialogs::collection::{is_simple_tag_collection, open_collection_dialog};
use crate::filter::ViewFilter;
use crate::views::{self, TabKey};

/// Context menu for a pinned category or collection row in the sidebar.
pub fn pinned_category_menu(mut menu: PopupMenu, category: &CategoryRef, cx: &App) -> PopupMenu {
    if let CategoryRef::Smart(id) = category
        && let Some(cat) = models(cx).library.read(cx).user.smart_categories.get(id)
        && !cat.is_unreadable()
    {
        if is_simple_tag_collection(cat) {
            let edit_id = id.clone();
            menu = menu.item(
                PopupMenuItem::new(t("library.collection.edit"))
                    .icon(Icon::new(IconName::Pencil))
                    .on_click(move |_, window, cx| {
                        open_collection_dialog(Some(edit_id.clone()), window, cx)
                    }),
            );
        }
        let rules_id = id.clone();
        menu = menu
            .item(
                PopupMenuItem::new(t("library.categories.edit_rules"))
                    .icon(Icon::new(IconName::Settings2))
                    .on_click(move |_, window, cx| {
                        crate::dialogs::smart::open_smart_category_editor(
                            Some(rules_id.clone()),
                            None,
                            window,
                            cx,
                        )
                    }),
            )
            .separator();
    }
    let unpin_category = category.clone();
    menu.item(
        PopupMenuItem::new(t("library.categories.unpin"))
            .icon(Icon::new(IconName::PinOff))
            .on_click(move |_, _, cx| crate::set_category_pinned(&unpin_category, false, cx)),
    )
}

impl LibraryView {
    /// Hide or show `key` in the top tab strip (respecting the minimum-one
    /// visible tab guard) and switch away if the currently active tab was hidden.
    pub(super) fn set_tab_hidden_and_sync(
        &mut self,
        key: &TabKey,
        hidden: bool,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let user = models(cx).library.read(cx).user.clone();
        let col_tabs = views::all_collection_tabs(&user);
        let changed = views::saved_views(cx).update(cx, |m, cx| {
            let mut ok = false;
            m.update(|v| ok = v.set_tab_hidden_all(key, hidden, &col_tabs), cx);
            ok
        });
        if changed && hidden && self.active_tab.as_ref() == Some(key) {
            let next = views::saved_views(cx)
                .read(cx)
                .views()
                .visible_tabs_all(&col_tabs)
                .into_iter()
                .next();
            if let Some(next_tab) = next {
                self.apply_tab(next_tab, window, cx);
            }
        }
    }

    /// Apply a dynamic collection tab, keeping the current search text and
    /// restoring that collection's saved visualization settings.
    pub(crate) fn apply_collection_tab(&mut self, id: String, cx: &mut Context<Self>) {
        self.apply_tab(TabKey::Collection(id), None, cx);
    }

    /// The borderless horizontal strip of draggable tabs (presets and dynamic
    /// or manual collections), optional inline filter controls next to tabs,
    /// and right-aligned search/display/header utilities. Returns `None` while
    /// `libraryQuickControls` is off.
    pub(super) fn render_view_tabs(
        &mut self,
        filter: &ViewFilter,
        left_extras: Option<AnyElement>,
        trailing: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.ui_prefs.library_quick_controls {
            return None;
        }
        let saved = views::saved_views(cx).read(cx).views().clone();
        let user = models(cx).library.read(cx).user.clone();
        let col_tabs = views::all_collection_tabs(&user);
        let counts = self.frame.chip_counts.clone();
        let mut visible = saved.visible_tabs_all(&col_tabs);
        let emulated_count = counts.preset(PresetChip::Emulated).unwrap_or(0);
        if (emulated_count > 0
            || filter.store == irori_services::StoreFilter::Store(irori_core::Runner::Emulation))
            && !saved.is_tab_hidden(&TabKey::Emulated)
            && !visible.contains(&TabKey::Emulated)
        {
            if let Some(pos) = visible.iter().position(|t| *t == TabKey::RecentlyAdded) {
                visible.insert(pos, TabKey::Emulated);
            } else {
                visible.push(TabKey::Emulated);
            }
        }
        let active = chips::active_tab_for_collections(filter, self.active_tab.as_ref(), &col_tabs);
        let theme = cx.theme();
        let fg = theme.foreground;
        let bg = theme.background;
        let primary = theme.primary;
        let muted = theme.muted_foreground;
        let mono = theme.mono_font_family.clone();
        let active_primary_fg =
            irori_ui::style::legible(primary, &[bg], irori_ui::style::TEXT_CONTRAST, cx);
        let hover_bg = irori_ui::surface::hover_wash(cx);
        let tab_count_text = move |count: usize, selected: bool, tone_fg: Hsla| {
            let mono = mono.clone();
            (count > 0).then(move || {
                div()
                    .flex_shrink_0()
                    .font_family(mono)
                    .text_size(rems(0.6875))
                    .line_height(rems(1.))
                    .font_medium()
                    .text_color(if selected {
                        tone_fg.opacity(0.85)
                    } else {
                        muted.opacity(0.75)
                    })
                    .child(count.to_string())
            })
        };

        let can_hide_tab = visible.len() > 1;
        let view_weak = cx.entity().downgrade();
        let tabs: Vec<AnyElement> = visible
            .into_iter()
            .filter_map(|tab_key| match tab_key {
                TabKey::All
                | TabKey::Installed
                | TabKey::Favorites
                | TabKey::Emulated
                | TabKey::RecentlyAdded => {
                    let preset = match tab_key {
                        TabKey::All => PresetChip::All,
                        TabKey::Installed => PresetChip::Installed,
                        TabKey::Favorites => PresetChip::Favourites,
                        TabKey::Emulated => PresetChip::Emulated,
                        TabKey::RecentlyAdded => PresetChip::RecentlyAdded,
                        _ => return None,
                    };
                    let selected = active.as_ref() == Some(&tab_key);
                    let count = counts.preset(preset);
                    let label = preset.label();
                    let icon = preset.icon();
                    let dragged = DraggedTab {
                        key: tab_key.clone(),
                        icon,
                        tint: None,
                        label: label.clone(),
                    };
                    let drop_target = tab_key.clone();
                    let drop_cols = col_tabs.clone();
                    let click_key = tab_key.clone();
                    let ctx_key = tab_key;
                    let ctx_view = view_weak.clone();
                    Some(
                        h_flex()
                            .id(preset.id())
                            .debug_selector(move || preset.id().to_string())
                            .keyboard_focusable(cx)
                            .flex_shrink_0()
                            .h(rems(1.75))
                            .px_2p5()
                            .gap_1p5()
                            .items_center()
                            .rounded_full()
                            .border_1()
                            .cursor_pointer()
                            .text_xs()
                            .map(|el| {
                                if selected {
                                    el.bg(primary.opacity(0.16))
                                        .border_color(primary.opacity(0.65))
                                        .text_color(active_primary_fg)
                                        .font_semibold()
                                } else {
                                    el.border_color(transparent_black())
                                        .text_color(muted)
                                        .font_medium()
                                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                                }
                            })
                            .on_drag(dragged, |d, _, _, cx| cx.new(|_| d.clone()))
                            .drag_over::<DraggedTab>(|style, _, _, cx| {
                                style
                                    .bg(cx.theme().drop_target)
                                    .border_color(cx.theme().primary.opacity(0.65))
                            })
                            .on_drop(move |d: &DraggedTab, _, cx| {
                                let from = d.key.clone();
                                let to = drop_target.clone();
                                let cols = drop_cols.clone();
                                views::saved_views(cx).update(cx, |m, cx| {
                                    m.update(|v| v.move_tab_all(&from, &to, &cols), cx)
                                });
                            })
                            .child(Icon::new(icon).xsmall())
                            .child(label)
                            .when_some(count, |el, n| {
                                el.children(tab_count_text(n, selected, active_primary_fg))
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_tab(click_key.clone(), Some(window), cx)
                            }))
                            .context_menu(move |menu, window, cx| {
                                simple_tab_menu(
                                    menu,
                                    ctx_key.clone(),
                                    can_hide_tab,
                                    ctx_view.clone(),
                                    window,
                                    cx,
                                )
                            })
                            .into_any_element(),
                    )
                }
                TabKey::Collection(id) => {
                    let cat = user.smart_categories.get(&id)?;
                    let is_simple = is_simple_tag_collection(cat);
                    let label: SharedString = cat.name.clone().into();
                    let tint = irori_ui::categories::colour(cat.look.colour.as_deref(), cx);
                    let tone = tint.unwrap_or(primary);
                    let tone_fg =
                        irori_ui::style::legible(tone, &[bg], irori_ui::style::TEXT_CONTRAST, cx);
                    let icon = irori_ui::categories::icon_for(
                        &CategoryRef::Smart(id.clone()),
                        cat.look.icon.as_deref(),
                    );
                    let tab_key = TabKey::Collection(id.clone());
                    let selected = active.as_ref() == Some(&tab_key);
                    let count = counts.collection(&id);
                    let dragged = DraggedTab {
                        key: tab_key.clone(),
                        icon,
                        tint,
                        label: label.clone(),
                    };
                    let drop_target = tab_key.clone();
                    let drop_cols = col_tabs.clone();
                    let click_key = tab_key;
                    let menu_id = id.clone();
                    let ctx_id = id.clone();
                    let menu_view = view_weak.clone();
                    let ctx_view = view_weak.clone();
                    let icon_color = if selected {
                        Some(tone_fg)
                    } else {
                        tint.map(|colour| {
                            irori_ui::style::legible(
                                colour,
                                &[bg],
                                irori_ui::style::ICON_CONTRAST,
                                cx,
                            )
                        })
                    };
                    Some(
                        h_flex()
                            .id(SharedString::from(format!("collection-tab:{id}")))
                            .debug_selector({
                                let id = id.clone();
                                move || format!("collection-tab:{id}")
                            })
                            .relative()
                            .keyboard_focusable(cx)
                            .flex_shrink_0()
                            .h(rems(1.75))
                            .map(|el| {
                                if selected {
                                    el.pl_2p5().pr_1p5()
                                } else {
                                    el.px_2p5()
                                }
                            })
                            .gap_1p5()
                            .items_center()
                            .rounded_full()
                            .border_1()
                            .cursor_pointer()
                            .text_xs()
                            .map(|el| {
                                if selected {
                                    el.bg(tone.opacity(0.18))
                                        .border_color(tone.opacity(0.68))
                                        .text_color(tone_fg)
                                        .font_semibold()
                                } else {
                                    el.border_color(transparent_black())
                                        .text_color(muted)
                                        .font_medium()
                                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                                }
                            })
                            .on_drag(dragged, |d, _, _, cx| cx.new(|_| d.clone()))
                            .drag_over::<DraggedTab>(|style, _, _, cx| {
                                style
                                    .bg(cx.theme().drop_target)
                                    .border_color(cx.theme().primary.opacity(0.65))
                            })
                            .on_drop(move |d: &DraggedTab, _, cx| {
                                let from = d.key.clone();
                                let to = drop_target.clone();
                                let cols = drop_cols.clone();
                                views::saved_views(cx).update(cx, |m, cx| {
                                    m.update(|v| v.move_tab_all(&from, &to, &cols), cx)
                                });
                            })
                            .child(
                                Icon::new(icon)
                                    .xsmall()
                                    .when_some(icon_color, |el, colour| el.text_color(colour)),
                            )
                            .child(label)
                            .children(tab_count_text(count, selected, tone_fg))
                            .when(selected, |el| {
                                el.child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "collection-tab-more-wrap:{id}"
                                        )))
                                        .flex_shrink_0()
                                        .on_click(|_, _, cx| cx.stop_propagation())
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "collection-tab-more:{id}"
                                            )))
                                            .debug_selector({
                                                let id = id.clone();
                                                move || format!("collection-tab-more:{id}")
                                            })
                                            .xsmall()
                                            .ghost()
                                            .rounded_full()
                                            .text_color(tone_fg)
                                            .icon(IconName::Ellipsis)
                                            .tooltip(t("library.views.tab_menu"))
                                            .dropdown_menu(move |menu, window, cx| {
                                                collection_tab_menu(
                                                    menu,
                                                    menu_id.clone(),
                                                    is_simple,
                                                    can_hide_tab,
                                                    menu_view.clone(),
                                                    window,
                                                    cx,
                                                )
                                            }),
                                        ),
                                )
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_tab(click_key.clone(), Some(window), cx)
                            }))
                            .context_menu(move |menu, window, cx| {
                                collection_tab_menu(
                                    menu,
                                    ctx_id.clone(),
                                    is_simple,
                                    can_hide_tab,
                                    ctx_view.clone(),
                                    window,
                                    cx,
                                )
                            })
                            .into_any_element(),
                    )
                }
                TabKey::ManualCollection(name) => {
                    if !user.categories.contains_key(&name) {
                        return None;
                    }
                    let cat_ref = CategoryRef::Manual(name.clone());
                    let look = user.category_look(&cat_ref);
                    let tint = irori_ui::categories::colour(look.colour.as_deref(), cx);
                    let tone = tint.unwrap_or(primary);
                    let tone_fg =
                        irori_ui::style::legible(tone, &[bg], irori_ui::style::TEXT_CONTRAST, cx);
                    let icon = irori_ui::categories::icon_for(&cat_ref, look.icon.as_deref());
                    let label = SharedString::from(name.clone());
                    let tab_key = TabKey::ManualCollection(name.clone());
                    let selected = active.as_ref() == Some(&tab_key);
                    let count = counts.manual_collection(&name);
                    let dragged = DraggedTab {
                        key: tab_key.clone(),
                        icon,
                        tint,
                        label: label.clone(),
                    };
                    let drop_target = tab_key.clone();
                    let drop_cols = col_tabs.clone();
                    let click_key = tab_key.clone();
                    let ctx_key = tab_key;
                    let ctx_view = view_weak.clone();
                    let icon_color = if selected {
                        Some(tone_fg)
                    } else {
                        tint.map(|colour| {
                            irori_ui::style::legible(
                                colour,
                                &[bg],
                                irori_ui::style::ICON_CONTRAST,
                                cx,
                            )
                        })
                    };
                    Some(
                        h_flex()
                            .id(SharedString::from(format!("manual-collection-tab:{name}")))
                            .keyboard_focusable(cx)
                            .flex_shrink_0()
                            .h(rems(1.75))
                            .px_2p5()
                            .gap_1p5()
                            .items_center()
                            .rounded_full()
                            .border_1()
                            .cursor_pointer()
                            .text_xs()
                            .map(|el| {
                                if selected {
                                    el.bg(tone.opacity(0.18))
                                        .border_color(tone.opacity(0.68))
                                        .text_color(tone_fg)
                                        .font_semibold()
                                } else {
                                    el.border_color(transparent_black())
                                        .text_color(muted)
                                        .font_medium()
                                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                                }
                            })
                            .on_drag(dragged, |d, _, _, cx| cx.new(|_| d.clone()))
                            .drag_over::<DraggedTab>(|style, _, _, cx| {
                                style
                                    .bg(cx.theme().drop_target)
                                    .border_color(cx.theme().primary.opacity(0.65))
                            })
                            .on_drop(move |d: &DraggedTab, _, cx| {
                                let from = d.key.clone();
                                let to = drop_target.clone();
                                let cols = drop_cols.clone();
                                views::saved_views(cx).update(cx, |m, cx| {
                                    m.update(|v| v.move_tab_all(&from, &to, &cols), cx)
                                });
                            })
                            .child(
                                Icon::new(icon)
                                    .xsmall()
                                    .when_some(icon_color, |el, colour| el.text_color(colour)),
                            )
                            .child(label)
                            .children(tab_count_text(count, selected, tone_fg))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_tab(click_key.clone(), Some(window), cx)
                            }))
                            .context_menu(move |menu, window, cx| {
                                simple_tab_menu(
                                    menu,
                                    ctx_key.clone(),
                                    can_hide_tab,
                                    ctx_view.clone(),
                                    window,
                                    cx,
                                )
                            })
                            .into_any_element(),
                    )
                }
                TabKey::View(_) => None,
            })
            .collect();

        let max_x = self.tabs_scroll.max_offset().x;
        let scroll_x = (-self.tabs_scroll.offset().x).clamp(px(0.), max_x.max(px(0.)));
        let can_scroll_left = scroll_x > px(1.);
        let can_scroll_right = max_x > px(1.) && (max_x - scroll_x) > px(1.);
        self.tabs_overflow = (can_scroll_left, can_scroll_right);

        let watch_scroll = self.tabs_scroll.clone();
        let watch_view = view_weak;
        let overflow_watch = canvas(
            move |_, window, cx| {
                let mx = watch_scroll.max_offset().x;
                let sx = (-watch_scroll.offset().x).clamp(px(0.), mx.max(px(0.)));
                let next = (sx > px(1.), mx > px(1.) && (mx - sx) > px(1.));
                let changed = watch_view
                    .update(cx, |this, _| this.tabs_overflow != next)
                    .unwrap_or(false);
                if changed {
                    window.defer(cx, move |_, cx| {
                        watch_view.update(cx, |_, cx| cx.notify()).ok();
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();

        let scroll_left_btn = can_scroll_left.then(|| {
            Button::new("library-tabs-scroll-left")
                .debug_selector(|| "library-tabs-scroll-left".into())
                .xsmall()
                .ghost()
                .rounded_full()
                .text_color(muted)
                .icon(IconName::ChevronLeft)
                .on_click(cx.listener(|this, _, window, cx| {
                    let step = window.rem_size() * 12.;
                    let mx = this.tabs_scroll.max_offset().x.max(px(0.));
                    let cur = (-this.tabs_scroll.offset().x).clamp(px(0.), mx);
                    let next = (cur - step).max(px(0.));
                    this.tabs_scroll.set_offset(point(-next, px(0.)));
                    cx.notify();
                }))
        });

        let scroll_right_btn = can_scroll_right.then(|| {
            Button::new("library-tabs-scroll-right")
                .debug_selector(|| "library-tabs-scroll-right".into())
                .xsmall()
                .ghost()
                .rounded_full()
                .text_color(muted)
                .icon(IconName::ChevronRight)
                .on_click(cx.listener(|this, _, window, cx| {
                    let step = window.rem_size() * 12.;
                    let mx = this.tabs_scroll.max_offset().x.max(px(0.));
                    let cur = (-this.tabs_scroll.offset().x).clamp(px(0.), mx);
                    let next = (cur + step).min(mx);
                    this.tabs_scroll.set_offset(point(-next, px(0.)));
                    cx.notify();
                }))
        });

        let tabs_strip = h_flex()
            .relative()
            .min_w_0()
            .flex_shrink(1.)
            .items_center()
            .gap_0p5()
            .overflow_hidden()
            .child(overflow_watch)
            .children(scroll_left_btn)
            .child(
                h_flex()
                    .id("library-view-tabs")
                    .min_w_0()
                    .flex_shrink(1.)
                    .overflow_x_scroll()
                    .track_scroll(&self.tabs_scroll)
                    .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
                    .items_center()
                    .gap_0p5()
                    .children(tabs),
            )
            .children(scroll_right_btn);

        Some(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_3()
                .track_focus(self.nav_focus.band(super::gamepad_nav::Band::Tabs))
                .on_key_down(cx.listener(|this, e, window, cx| {
                    this.on_band_key_down(super::gamepad_nav::Band::Tabs, e, window, cx);
                }))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_1p5()
                        .child(tabs_strip)
                        .children(left_extras),
                )
                .children(trailing)
                .into_any_element(),
        )
    }

    /// Inline console filter strip shown while viewing the `Emulated` tab:
    /// `All systems` plus one pill per console currently in the library,
    /// paired with a direct `+ Add folder` shortcut.
    pub(super) fn render_emulated_systems_bar(
        &self,
        filter: &ViewFilter,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if filter.store != irori_services::StoreFilter::Store(irori_core::Runner::Emulation) {
            return None;
        }
        let snapshot = models(cx).library.read(cx).snapshot.clone();
        let present = crate::filter::present_systems(&snapshot);
        let theme = cx.theme();
        let fg = theme.foreground;
        let bg = theme.background;
        let primary = theme.primary;
        let active_fg =
            irori_ui::style::legible(primary, &[bg], irori_ui::style::TEXT_CONTRAST, cx);
        let muted = theme.muted_foreground;
        let border = irori_ui::surface::hairline_color(cx);
        let idle_bg = theme.secondary.opacity(0.42);
        let hover_bg = irori_ui::surface::hover_wash(cx);
        let all_selected = filter.systems.is_empty();

        let make_chip = |id: SharedString, label: SharedString, selected: bool| {
            h_flex()
                .id(id.clone())
                .debug_selector(move || id.to_string())
                .keyboard_focusable(cx)
                .flex_shrink_0()
                .h(rems(1.6))
                .px_2p5()
                .items_center()
                .rounded_full()
                .border_1()
                .cursor_pointer()
                .text_xs()
                .map(|el| {
                    if selected {
                        el.bg(primary.opacity(0.16))
                            .border_color(primary.opacity(0.65))
                            .text_color(active_fg)
                            .font_semibold()
                    } else {
                        el.bg(idle_bg)
                            .border_color(border)
                            .text_color(muted)
                            .font_medium()
                            .hover(move |s| s.bg(hover_bg).text_color(fg))
                    }
                })
                .child(label)
        };

        let all_chip = make_chip(
            "emulated-sys-all".into(),
            t("library.emulated.all_systems"),
            all_selected,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.update_filter(|f| f.systems.clear(), cx);
        }));

        let system_chips = present.into_iter().map(|sys_id| {
            let selected = filter.systems.len() == 1 && filter.systems.contains(&sys_id);
            let label: SharedString = irori_engines::systems::get(&sys_id)
                .map_or_else(|| sys_id.clone(), |s| s.short.clone())
                .into();
            let toggle_id = sys_id.clone();
            make_chip(
                SharedString::from(format!("emulated-sys-{sys_id}")),
                label,
                selected,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let id = toggle_id.clone();
                this.update_filter(
                    move |f| {
                        if f.systems.len() == 1 && f.systems.contains(&id) {
                            f.systems.clear();
                        } else {
                            f.systems.clear();
                            f.systems.insert(id);
                        }
                    },
                    cx,
                );
            }))
        });

        let box_art_button = crate::emulation_store(cx).and_then(|store| {
            use irori_emulation::LaunchBoxStatus;
            match store.launchbox_status() {
                LaunchBoxStatus::Ready => None,
                status => {
                    let downloading = status == LaunchBoxStatus::Downloading;
                    Some(
                        Button::new("library-emulated-get-box-art")
                            .debug_selector(|| "library-emulated-get-box-art".into())
                            .xsmall()
                            .outline()
                            .rounded_full()
                            .icon(IconName::Image)
                            .loading(downloading)
                            .disabled(downloading)
                            .label(if downloading {
                                t("library.emulated.getting_box_art")
                            } else {
                                t("library.emulated.get_box_art")
                            })
                            .tooltip(t("library.emulated.get_box_art_tooltip"))
                            .on_click(|_, window, cx| crate::launchbox::start_download(window, cx)),
                    )
                }
            }
        });

        Some(
            h_flex()
                .id("library-emulated-systems-bar")
                .debug_selector(|| "library-emulated-systems-bar".into())
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .flex_wrap()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .flex_wrap()
                        .gap_1p5()
                        .child(all_chip)
                        .children(system_chips),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_1p5()
                        .children(box_art_button)
                        .child(
                            Button::new("library-emulated-add-folder")
                                .xsmall()
                                .ghost()
                                .icon(IconName::FolderPlus)
                                .label(t("library.emulated.add_folder"))
                                .on_click(|_, window, cx| {
                                    irori_ui::hooks::open_emulation_setup(window, cx)
                                }),
                        ),
                )
                .into_any_element(),
        )
    }
}
