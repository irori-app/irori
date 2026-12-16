//! The library's unified tab strip: built-in presets (`All`, `Installed`,
//! `Favorites`, `Recently added`), dynamic tag collections (smart categories),
//! a 1-click `+ New collection` button, and the right-aligned `Edit tabs`
//! popover.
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
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, rems,
    transparent_black,
};
use irori_services::CategoryRef;
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::style::KeyboardFocusable as _;

use super::LibraryView;
use crate::chips::{self, PresetChip};
use crate::dialogs::collection::{
    delete_collection_with_undo, is_simple_tag_collection, open_collection_dialog,
};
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

/// Context and "⋯" menu for a dynamic collection tab.
fn collection_tab_menu(
    mut menu: PopupMenu,
    id: String,
    is_simple: bool,
    smart_ids: Vec<String>,
    can_hide: bool,
    view: WeakEntity<LibraryView>,
    cx: &App,
) -> PopupMenu {
    let pinned = models(cx)
        .library
        .read(cx)
        .user
        .smart_categories
        .get(&id)
        .is_some_and(|cat| cat.look.pinned);
    let tab_key = TabKey::Collection(id.clone());
    let edit_id = id.clone();
    let rules_id = id.clone();
    let pin_cat = CategoryRef::Smart(id.clone());
    let del_id = id;
    let left_key = tab_key.clone();
    let left_smart = smart_ids.clone();
    let right_key = tab_key.clone();
    let right_smart = smart_ids;
    let hide_key = tab_key;

    if is_simple {
        menu = menu.item(
            PopupMenuItem::new(t("library.collection.edit"))
                .icon(Icon::new(IconName::Pencil))
                .on_click(move |_, window, cx| {
                    open_collection_dialog(Some(edit_id.clone()), window, cx)
                }),
        );
    }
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
        .item(
            PopupMenuItem::new(if pinned {
                t("library.categories.unpin")
            } else {
                t("library.categories.pin")
            })
            .icon(Icon::new(if pinned {
                IconName::PinOff
            } else {
                IconName::Pin
            }))
            .on_click(move |_, _, cx| crate::set_category_pinned(&pin_cat, !pinned, cx)),
        )
        .separator()
        .item(
            PopupMenuItem::new(t("library.views.move_left"))
                .icon(Icon::new(IconName::ChevronLeft))
                .on_click(move |_, _, cx| {
                    views::saved_views(cx).update(cx, |m, cx| {
                        m.update(|v| v.shift_visible_tab(&left_key, -1, &left_smart), cx)
                    });
                }),
        )
        .item(
            PopupMenuItem::new(t("library.views.move_right"))
                .icon(Icon::new(IconName::ChevronRight))
                .on_click(move |_, _, cx| {
                    views::saved_views(cx).update(cx, |m, cx| {
                        m.update(|v| v.shift_visible_tab(&right_key, 1, &right_smart), cx)
                    });
                }),
        );
    if can_hide {
        menu = menu.item(
            PopupMenuItem::new(t("library.tabs.hide"))
                .icon(Icon::new(IconName::EyeOff))
                .on_click(move |_, window, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.set_tab_hidden_and_sync(&hide_key, true, Some(window), cx);
                    });
                }),
        );
    }
    menu.separator().item(
        PopupMenuItem::new(t("library.views.delete"))
            .icon(Icon::new(IconName::Trash))
            .on_click(move |_, window, cx| delete_collection_with_undo(del_id.clone(), window, cx)),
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

    /// The horizontal capsule strip of collection tabs (presets and dynamic
    /// collections), unified `Edit tabs` (+ New collection) button, optional
    /// inline filter controls next to tabs, and right-aligned search/display
    /// utilities. Returns `None` while `libraryQuickControls` is off.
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
        let smart_ids = views::smart_collection_ids(&user);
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
        let track_bg = if theme.mode.is_dark() {
            theme.secondary.opacity(0.45)
        } else {
            theme.secondary.opacity(0.75)
        };
        let hover_bg = irori_ui::surface::hover_wash(cx);
        let tab_count_pill = move |count: usize, selected: bool, tone: Hsla, tone_fg: Hsla| {
            let mono = mono.clone();
            (count > 0).then(move || {
                h_flex()
                    .flex_shrink_0()
                    .h(rems(1.05))
                    .min_w(rems(1.15))
                    .px_1p5()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(if selected {
                        tone.opacity(0.18)
                    } else {
                        fg.opacity(0.08)
                    })
                    .font_family(mono)
                    .text_size(rems(0.6875))
                    .line_height(rems(1.))
                    .font_medium()
                    .text_color(if selected { tone_fg } else { muted })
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
                    let click_key = tab_key.clone();
                    let hide_key = tab_key;
                    let hide_view = view_weak.clone();
                    let tab = h_flex()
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
                        .child(Icon::new(preset.icon()).xsmall())
                        .child(preset.label())
                        .when_some(count, |el, n| {
                            el.children(tab_count_pill(n, selected, primary, active_primary_fg))
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_tab(click_key.clone(), Some(window), cx)
                        }));
                    Some(if can_hide_tab {
                        tab.context_menu(move |menu, _, _| {
                            let key = hide_key.clone();
                            let view = hide_view.clone();
                            menu.item(
                                PopupMenuItem::new(t("library.tabs.hide"))
                                    .icon(Icon::new(IconName::EyeOff))
                                    .on_click(move |_, window, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            this.set_tab_hidden_and_sync(
                                                &key,
                                                true,
                                                Some(window),
                                                cx,
                                            );
                                        });
                                    }),
                            )
                        })
                        .into_any_element()
                    } else {
                        tab.into_any_element()
                    })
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
                        &irori_services::CategoryRef::Smart(id.clone()),
                        cat.look.icon.as_deref(),
                    );
                    let selected = active == Some(TabKey::Collection(id.clone()));
                    let count = counts.collection(&id);
                    let click_key = TabKey::Collection(id.clone());
                    let menu_id = id.clone();
                    let ctx_id = id.clone();
                    let menu_smart = smart_ids.clone();
                    let ctx_smart = smart_ids.clone();
                    let menu_view = view_weak.clone();
                    let ctx_view = view_weak.clone();
                    let icon_color = if selected {
                        Some(tone_fg)
                    } else {
                        tint.map(|colour| {
                            irori_ui::style::legible(
                                colour,
                                &[track_bg],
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
                            .child(
                                Icon::new(icon)
                                    .xsmall()
                                    .when_some(icon_color, |el, colour| el.text_color(colour)),
                            )
                            .child(label)
                            .children(tab_count_pill(count, selected, tone, tone_fg))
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
                                            .xsmall()
                                            .ghost()
                                            .rounded_full()
                                            .text_color(tone_fg)
                                            .icon(IconName::Ellipsis)
                                            .tooltip(t("library.views.tab_menu"))
                                            .dropdown_menu(move |menu, _, cx| {
                                                collection_tab_menu(
                                                    menu,
                                                    menu_id.clone(),
                                                    is_simple,
                                                    menu_smart.clone(),
                                                    can_hide_tab,
                                                    menu_view.clone(),
                                                    cx,
                                                )
                                            }),
                                        ),
                                )
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_tab(click_key.clone(), Some(window), cx)
                            }))
                            .context_menu(move |menu, _, cx| {
                                collection_tab_menu(
                                    menu,
                                    ctx_id.clone(),
                                    is_simple,
                                    ctx_smart.clone(),
                                    can_hide_tab,
                                    ctx_view.clone(),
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
                    let cat_ref = irori_services::CategoryRef::Manual(name.clone());
                    let look = user.category_look(&cat_ref);
                    let tint = irori_ui::categories::colour(look.colour.as_deref(), cx);
                    let tone = tint.unwrap_or(primary);
                    let tone_fg =
                        irori_ui::style::legible(tone, &[bg], irori_ui::style::TEXT_CONTRAST, cx);
                    let icon = irori_ui::categories::icon_for(&cat_ref, look.icon.as_deref());
                    let selected = active == Some(TabKey::ManualCollection(name.clone()));
                    let count = counts.manual_collection(&name);
                    let click_key = TabKey::ManualCollection(name.clone());
                    let hide_key = click_key.clone();
                    let hide_view = view_weak.clone();
                    let icon_color = if selected {
                        Some(tone_fg)
                    } else {
                        tint.map(|colour| {
                            irori_ui::style::legible(
                                colour,
                                &[track_bg],
                                irori_ui::style::ICON_CONTRAST,
                                cx,
                            )
                        })
                    };
                    let tab = h_flex()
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
                        .child(
                            Icon::new(icon)
                                .xsmall()
                                .when_some(icon_color, |el, colour| el.text_color(colour)),
                        )
                        .child(SharedString::from(name))
                        .children(tab_count_pill(count, selected, tone, tone_fg))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_tab(click_key.clone(), Some(window), cx)
                        }));
                    Some(if can_hide_tab {
                        tab.context_menu(move |menu, _, _| {
                            let key = hide_key.clone();
                            let view = hide_view.clone();
                            menu.item(
                                PopupMenuItem::new(t("library.tabs.hide"))
                                    .icon(Icon::new(IconName::EyeOff))
                                    .on_click(move |_, window, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            this.set_tab_hidden_and_sync(
                                                &key,
                                                true,
                                                Some(window),
                                                cx,
                                            );
                                        });
                                    }),
                            )
                        })
                        .into_any_element()
                    } else {
                        tab.into_any_element()
                    })
                }
                TabKey::View(_) => None,
            })
            .collect();

        let edit_tabs = self.render_tabs_manager_popover(cx);

        let capsule = h_flex()
            .min_w_0()
            .flex_shrink(1.)
            .p_1()
            .rounded_full()
            .bg(track_bg)
            .border_1()
            .border_color(irori_ui::surface::hairline_color(cx))
            .overflow_hidden()
            .child(
                h_flex()
                    .id("library-view-tabs")
                    .min_w_0()
                    .overflow_x_scroll()
                    .items_center()
                    .gap_0p5()
                    .rounded_full()
                    .children(tabs),
            );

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
                        .child(capsule)
                        .child(div().relative().flex_shrink_0().child(edit_tabs))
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
