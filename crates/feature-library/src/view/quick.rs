//! The library's unified tab strip: built-in presets (`All`, `Installed`,
//! `Favorites`, `Recently added`) and dynamic/manual collections with direct
//! drag-and-drop reordering and context-menu tab management.
//!
//! Each tab automatically remembers its own layout, cover shape, size, sort,
//! and grouping in [`crate::views::TabViewPrefs`]. Turning
//! `iroriUi.libraryQuickControls` off hides the tab strip.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, canvas, div, point, px, rems, transparent_black,
};
use irori_services::CategoryRef;
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::LibraryView;
use super::tabs_manager::{DraggedTab, collection_tab_menu, preset_for_tab, simple_tab_menu};
use crate::chips::{self, PresetChip};
use crate::dialogs::collection::{is_simple_tag_collection, open_collection_dialog};
use crate::filter::ViewFilter;
use crate::views::{self, TabKey};

type TabMenuFn = Box<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

struct ViewTabSpec {
    id: ElementId,
    debug_id: Option<SharedString>,
    tab_key: TabKey,
    label: SharedString,
    icon: IconName,
    tint: Option<Hsla>,
    selected: bool,
    selected_bg_alpha: f32,
    selected_border_alpha: f32,
    count: Option<usize>,
    trailing: Option<AnyElement>,
    menu: TabMenuFn,
}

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
    let scrape_category = category.clone();
    menu = menu.item(
        PopupMenuItem::new(t("library.scrape.button"))
            .icon(Icon::new(IconName::Download))
            .on_click(move |_, window, cx| {
                crate::dialogs::scrape::download_media_for_category(&scrape_category, window, cx)
            }),
    );
    let unpin_category = category.clone();
    menu.item(
        PopupMenuItem::new(t("library.categories.unpin"))
            .icon(Icon::new(IconName::PinOff))
            .on_click(move |_, _, cx| crate::set_category_pinned(&unpin_category, false, cx)),
    )
}

fn render_view_tab_pill(
    spec: ViewTabSpec,
    col_tabs: Arc<Vec<TabKey>>,
    cx: &mut Context<LibraryView>,
) -> AnyElement {
    let c = UiColors::of(cx);
    let mono = cx.theme().mono_font_family.clone();

    let tone = spec.tint.unwrap_or(c.primary);
    let tone_fg = legible(tone, &[c.bg], TEXT_CONTRAST, cx);
    let icon_color = spec.tint.map(|colour| {
        if spec.selected {
            tone_fg
        } else {
            legible(colour, &[c.bg], ICON_CONTRAST, cx)
        }
    });
    let count_el = spec.count.filter(|&n| n > 0).map(|count| {
        div()
            .flex_shrink_0()
            .font_family(mono)
            .text_size(rems(0.6875))
            .line_height(rems(1.))
            .font_medium()
            .text_color(if spec.selected {
                tone_fg.opacity(0.85)
            } else {
                c.muted.opacity(0.75)
            })
            .child(count.to_string())
    });

    let dragged = DraggedTab {
        key: spec.tab_key.clone(),
        icon: spec.icon,
        tint: spec.tint,
        label: spec.label.clone(),
    };
    let drop_target = spec.tab_key.clone();
    let game_drop_pin = crate::SidebarPin::from_tab_key(&spec.tab_key);
    let can_drop_pin = game_drop_pin.clone();
    let click_key = spec.tab_key;
    let menu_fn = spec.menu;
    let has_trailing = spec.trailing.is_some();

    h_flex()
        .id(spec.id)
        .when_some(spec.debug_id, |el, dbg| {
            el.debug_selector(move || dbg.to_string())
        })
        .relative()
        .keyboard_focusable(cx)
        .flex_shrink_0()
        .h(rems(1.75))
        .when_else(has_trailing, |el| el.pl_2p5().pr_1p5(), |el| el.px_2p5())
        .gap_1p5()
        .items_center()
        .rounded_full()
        .border_1()
        .cursor_pointer()
        .text_xs()
        .map(|el| {
            if spec.selected {
                el.bg(tone.opacity(spec.selected_bg_alpha))
                    .border_color(tone.opacity(spec.selected_border_alpha))
                    .text_color(tone_fg)
                    .font_semibold()
            } else {
                let hover_bg = irori_ui::surface::hover_wash(cx);
                el.border_color(transparent_black())
                    .text_color(c.muted)
                    .font_medium()
                    .hover(move |s| s.bg(hover_bg).text_color(c.fg))
            }
        })
        .on_drag(dragged, |d, _, _, cx| cx.new(|_| d.clone()))
        .can_drop(move |value, _, cx| {
            if value.downcast_ref::<DraggedTab>().is_some() {
                return true;
            }
            if let Some(game) = value.downcast_ref::<crate::DraggedGame>() {
                return can_drop_pin
                    .as_ref()
                    .is_some_and(|pin| crate::can_add_game_to_pin(game.id(), pin, cx));
            }
            false
        })
        .drag_over::<DraggedTab>(|style, _, _, cx| {
            style
                .bg(cx.theme().drop_target)
                .border_color(cx.theme().primary.opacity(0.65))
        })
        .drag_over::<crate::DraggedGame>(move |style, _, _, _| {
            style
                .bg(tone.opacity(0.28))
                .border_color(tone)
                .text_color(tone_fg)
        })
        .on_drop(move |d: &DraggedTab, _, cx| {
            let from = d.key.clone();
            let to = drop_target.clone();
            let cols = Arc::clone(&col_tabs);
            views::saved_views(cx).update(cx, |m, cx| {
                m.update(|v| v.move_tab_all(&from, &to, &cols), cx)
            });
        })
        .on_drop(move |game: &crate::DraggedGame, window, cx| {
            if let Some(pin) = game_drop_pin.as_ref() {
                crate::add_game_to_pin(game.id(), game.title(), pin, window, cx);
            }
        })
        .child(
            Icon::new(spec.icon)
                .xsmall()
                .when_some(icon_color, |el, colour| el.text_color(colour)),
        )
        .child(spec.label)
        .children(count_el)
        .children(spec.trailing)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.apply_tab(click_key.clone(), Some(window), cx)
        }))
        .context_menu(move |menu, window, cx| menu_fn(menu, window, cx))
        .into_any_element()
}

fn manual_collection_tab_spec(
    name: String,
    count: usize,
    selected: bool,
    menu: TabMenuFn,
    tab_key: TabKey,
    user: &irori_services::UserData,
    cx: &App,
) -> ViewTabSpec {
    let cat_ref = CategoryRef::Manual(name.clone());
    let look = user.category_look(&cat_ref);
    let tint = irori_ui::categories::colour(look.colour.as_deref(), cx);
    let icon = irori_ui::categories::icon_for(&cat_ref, look.icon.as_deref());
    let tab_id: SharedString = format!("manual-collection-tab:{name}").into();
    ViewTabSpec {
        id: ElementId::Name(tab_id.clone()),
        debug_id: Some(tab_id),
        menu,
        tab_key,
        label: SharedString::from(name),
        icon,
        tint,
        selected,
        selected_bg_alpha: 0.18,
        selected_border_alpha: 0.68,
        count: Some(count),
        trailing: None,
    }
}

fn tabs_overflow_state(scroll: &gpui_kit::ScrollHandle) -> (bool, bool) {
    let max_x = scroll.max_offset().x;
    let scroll_x = (-scroll.offset().x).clamp(px(0.), max_x.max(px(0.)));
    (
        scroll_x > px(1.),
        max_x > px(1.) && (max_x - scroll_x) > px(1.),
    )
}

fn render_tab_scroll_btn(forward: bool, muted: Hsla, cx: &mut Context<LibraryView>) -> Button {
    let (id, icon) = if forward {
        ("library-tabs-scroll-right", IconName::ChevronRight)
    } else {
        ("library-tabs-scroll-left", IconName::ChevronLeft)
    };
    Button::new(id)
        .debug_selector(move || id.into())
        .xsmall()
        .ghost()
        .rounded_full()
        .text_color(muted)
        .icon(icon)
        .on_click(cx.listener(move |this, _, window, cx| {
            let step = window.rem_size() * 12.;
            let mx = this.tabs_scroll.max_offset().x.max(px(0.));
            let cur = (-this.tabs_scroll.offset().x).clamp(px(0.), mx);
            let next = if forward {
                (cur + step).min(mx)
            } else {
                (cur - step).max(px(0.))
            };
            this.tabs_scroll.set_offset(point(-next, px(0.)));
            cx.notify();
        }))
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
        let col_tabs = views::all_collection_tabs(&models(cx).library.read(cx).user);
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
        let col_tabs = Arc::new(views::all_collection_tabs(
            &models(cx).library.read(cx).user,
        ));
        let (mut visible, emulated_hidden) = {
            let saved_handle = views::saved_views(cx);
            let saved = saved_handle.read(cx).views();
            (
                saved.visible_tabs_all(&col_tabs),
                saved.is_tab_hidden(&TabKey::Emulated),
            )
        };
        let emulated_count = self
            .frame
            .chip_counts
            .preset(PresetChip::Emulated)
            .unwrap_or(0);
        if (emulated_count > 0
            || filter.store == irori_services::StoreFilter::Store(irori_core::Runner::Emulation))
            && !emulated_hidden
            && !visible.contains(&TabKey::Emulated)
        {
            if let Some(pos) = visible.iter().position(|t| *t == TabKey::RecentlyAdded) {
                visible.insert(pos, TabKey::Emulated);
            } else {
                visible.push(TabKey::Emulated);
            }
        }
        let active = chips::active_tab_for_collections(filter, self.active_tab.as_ref(), &col_tabs);
        let can_hide_tab = visible.len() > 1;
        let view_weak = cx.entity().downgrade();
        let c = UiColors::of(cx);
        let simple_menu = |key: TabKey| -> TabMenuFn {
            let v = view_weak.clone();
            Box::new(move |m, w, cx| {
                simple_tab_menu(m, key.clone(), can_hide_tab, v.clone(), w, cx)
            })
        };

        // Collect tab specs while borrowing `models(cx).library` once instead of
        // cloning `UserData` on every render.
        let specs: Vec<ViewTabSpec> = {
            let lib = models(cx).library.read(cx);
            let user = &lib.user;
            visible
                .into_iter()
                .filter_map(|tab_key| {
                    let selected = active.as_ref() == Some(&tab_key);
                    if let Some(preset) = preset_for_tab(&tab_key) {
                        return Some(ViewTabSpec {
                            id: ElementId::Name(preset.id().into()),
                            debug_id: Some(preset.id().into()),
                            menu: simple_menu(tab_key.clone()),
                            tab_key,
                            label: preset.label(),
                            icon: preset.icon(),
                            tint: None,
                            selected,
                            selected_bg_alpha: 0.16,
                            selected_border_alpha: 0.65,
                            count: self.frame.chip_counts.preset(preset),
                            trailing: None,
                        });
                    }
                    match tab_key {
                        TabKey::Collection(id) => {
                            let cat = user.smart_categories.get(&id)?;
                            let is_simple = is_simple_tag_collection(cat);
                            let tint = irori_ui::categories::colour(cat.look.colour.as_deref(), cx);
                            let tone_fg =
                                legible(tint.unwrap_or(c.primary), &[c.bg], TEXT_CONTRAST, cx);
                            let icon = irori_ui::categories::icon_for(
                                &CategoryRef::Smart(id.clone()),
                                cat.look.icon.as_deref(),
                            );
                            let count = self.frame.chip_counts.collection(&id);
                            let col_menu = || {
                                let (mid, v) = (id.clone(), view_weak.clone());
                                move |m, w: &mut Window, cx: &mut Context<PopupMenu>| {
                                    collection_tab_menu(
                                        m,
                                        mid.clone(),
                                        is_simple,
                                        can_hide_tab,
                                        v.clone(),
                                        w,
                                        cx,
                                    )
                                }
                            };
                            let trailing = selected.then(|| {
                                let dbg_id = id.clone();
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
                                        .debug_selector(move || {
                                            format!("collection-tab-more:{dbg_id}")
                                        })
                                        .xsmall()
                                        .ghost()
                                        .rounded_full()
                                        .text_color(tone_fg)
                                        .icon(IconName::Ellipsis)
                                        .tooltip(t("library.views.tab_menu"))
                                        .dropdown_menu(col_menu()),
                                    )
                                    .into_any_element()
                            });
                            let tab_id: SharedString = format!("collection-tab:{id}").into();
                            Some(ViewTabSpec {
                                id: ElementId::Name(tab_id.clone()),
                                debug_id: Some(tab_id),
                                tab_key: TabKey::Collection(id.clone()),
                                label: cat.name.clone().into(),
                                icon,
                                tint,
                                selected,
                                selected_bg_alpha: 0.18,
                                selected_border_alpha: 0.68,
                                count: Some(count),
                                trailing,
                                menu: Box::new(col_menu()),
                            })
                        }
                        TabKey::ManualCollection(name) => {
                            if !user.categories.contains_key(&name) {
                                return None;
                            }
                            let tab_key = TabKey::ManualCollection(name.clone());
                            let count = self.frame.chip_counts.manual_collection(&name);
                            Some(manual_collection_tab_spec(
                                name,
                                count,
                                selected,
                                simple_menu(tab_key.clone()),
                                tab_key,
                                user,
                                cx,
                            ))
                        }
                        _ => None,
                    }
                })
                .collect()
        };

        let tabs: Vec<AnyElement> = specs
            .into_iter()
            .map(|spec| render_view_tab_pill(spec, Arc::clone(&col_tabs), cx))
            .collect();

        let tabs_strip = self.tab_strip(tabs, cx);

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
        let present = {
            let lib = models(cx).library.read(cx);
            crate::filter::present_systems(&lib.snapshot)
        };
        let c = UiColors::of(cx);
        let active_fg = legible(c.primary, &[c.bg], TEXT_CONTRAST, cx);
        let idle_bg = c.secondary.opacity(0.42);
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
                        el.bg(c.primary.opacity(0.16))
                            .border_color(c.primary.opacity(0.65))
                            .text_color(active_fg)
                            .font_semibold()
                    } else {
                        let hover_bg = irori_ui::surface::hover_wash(cx);
                        el.bg(idle_bg)
                            .border_color(c.hairline)
                            .text_color(c.muted)
                            .font_medium()
                            .hover(move |s| s.bg(hover_bg).text_color(c.fg))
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
            use irori_ui::store_ports::emulation::LaunchBoxStatus;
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
impl LibraryView {
    fn tab_strip(&mut self, tabs: Vec<AnyElement>, cx: &mut Context<Self>) -> gpui_kit::Div {
        let c = irori_ui::theme::UiColors::of(cx);
        let (can_scroll_left, can_scroll_right) = tabs_overflow_state(&self.tabs_scroll);
        self.tabs_overflow = (can_scroll_left, can_scroll_right);

        let watch_scroll = self.tabs_scroll.clone();
        let watch_view = cx.entity().downgrade();
        let overflow_watch = canvas(
            move |_, window, cx| {
                let next = tabs_overflow_state(&watch_scroll);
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

        let scroll_left_btn = can_scroll_left.then(|| render_tab_scroll_btn(false, c.muted, cx));
        let scroll_right_btn = can_scroll_right.then(|| render_tab_scroll_btn(true, c.muted, cx));

        h_flex()
            .rounded_full()
            .p_1()
            .border_1()
            .border_color(c.hairline)
            .bg(c.bg.opacity(0.72))
            .relative()
            .min_w_0()
            .flex_shrink(1.)
            .items_center()
            .gap_0p5()
            .overflow_hidden()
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
            .children(scroll_right_btn)
            .child(overflow_watch)
    }
}
