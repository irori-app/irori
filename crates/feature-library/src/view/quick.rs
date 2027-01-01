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
    AnyElement, App, AppContext as _, Context, ElementId, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, canvas, div, point, px, rems, transparent_black,
};
use irori_services::CategoryRef;
use irori_settings_schema::settings::LibraryControl as Key;
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;
use irori_ui_dialogs::library_toolbar as bar;
use std::sync::Arc;

use super::LibraryView;
use super::tabs_manager::{DraggedTab, collection_tab_menu, preset_for_tab, simple_tab_menu};
use crate::chips::{self, PresetChip};
use crate::dialogs::collection::{is_simple_tag_collection, open_collection_dialog};
use crate::filter::ViewFilter;
use crate::views::{self, TabKey};

pub(crate) fn studio_tabs(cx: &mut App) -> bar::TabList {
    let saved = views::saved_views(cx);
    let user = &models(cx).library.read(cx).user;
    saved
        .read(cx)
        .views()
        .visible_tabs_with_emulated(&views::all_collection_tabs(user), true)
        .into_iter()
        .filter_map(|k| {
            let (i, l) = super::tabs_manager::tab_icon_and_label(&k, user)?;
            Some((k, i, l))
        })
        .collect()
}

#[derive(Default)]
pub(super) struct RomSetup {
    platforms: Vec<String>,
    pending: std::collections::BTreeSet<String>,
    checked: Option<std::time::Instant>,
}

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
    layout: &irori_settings_schema::settings::LibraryToolbar,
    col_tabs: Arc<Vec<TabKey>>,
    include_emulated: bool,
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

    let slot = layout.get(&Key::Tab(spec.tab_key.clone()));
    let height = slot.and_then(|p| p.height_rem()).unwrap_or(1.75);
    let click_key = spec.tab_key;
    let menu_fn = spec.menu;
    let has_trailing = spec.trailing.is_some();

    let pill = h_flex()
        .id(spec.id.clone())
        .when_some(spec.debug_id, |el, dbg| {
            el.debug_selector(move || dbg.to_string())
        })
        .relative()
        .keyboard_focusable(cx)
        .flex_shrink_0()
        .h(rems(height))
        .when_some(slot.and_then(|p| p.width_rem()), |el, w| {
            el.w(rems(w)).justify_center().overflow_hidden()
        })
        .when_else(has_trailing, |el| el.pl_2p5().pr_1p5(), |el| el.px_2p5())
        .gap_1p5()
        .items_center()
        .rounded_full()
        .border_1()
        .cursor_pointer()
        .text_xs()
        .when(height >= 2.5, |el| el.text_base())
        .map(|el| {
            if spec.selected {
                el.border_color(tone.opacity(spec.selected_border_alpha))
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
            let layout = &models(cx).settings.read(cx).app.ui.library_toolbar;
            if let Some(next) = layout.move_tab(&from, &to) {
                super::persist_ui(cx, move |ui| ui.library_toolbar = next);
                return;
            }
            let cols = Arc::clone(&col_tabs);
            views::saved_views(cx).update(cx, |m, cx| {
                m.update(
                    |v| v.move_tab_with_emulated(&from, &to, &cols, include_emulated),
                    cx,
                )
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
                .when(height >= 2.5, |el| el.large())
                .when_some(icon_color, |el, colour| el.text_color(colour)),
        )
        .aria_label(spec.label.clone())
        .when(slot.is_none_or(|p| p.show_text()), |d| {
            d.child(div().min_w_0().truncate().child(spec.label))
                .children(count_el)
        })
        .children(spec.trailing)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.apply_tab(click_key.clone(), Some(window), cx)
        }))
        .context_menu(move |menu, window, cx| menu_fn(menu, window, cx));
    irori_ui::motion::selection_fill(
        spec.id,
        pill,
        spec.selected,
        tone.opacity(spec.selected_bg_alpha),
    )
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
    /// Whether the built-in `Emulated` tab is eligible to appear in the tab
    /// strip (emulated games exist in the library or the user is viewing them).
    pub(super) fn has_emulated_tab(&self, filter: &ViewFilter) -> bool {
        let emulated_count = self
            .frame
            .chip_counts
            .preset(PresetChip::Emulated)
            .unwrap_or(0);
        emulated_count > 0
            || filter.store == irori_services::StoreFilter::Store(irori_core::Runner::Emulation)
    }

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
        let include_emulated = self.has_emulated_tab(self.filters.read(cx).filter());
        let changed = views::saved_views(cx).update(cx, |m, cx| {
            let mut ok = false;
            m.update(
                |v| {
                    ok = v.set_tab_hidden_with_emulated(key, hidden, &col_tabs, include_emulated);
                },
                cx,
            );
            ok
        });
        if changed && hidden && self.active_tab.as_ref() == Some(key) {
            let next = views::saved_views(cx)
                .read(cx)
                .views()
                .visible_tabs_with_emulated(&col_tabs, include_emulated)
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

    pub(super) fn view_pills(&self, filter: &ViewFilter, cx: &mut Context<Self>) -> bar::Controls {
        if !self.ui_prefs.library_quick_controls {
            return Vec::new();
        }
        let col_tabs = Arc::new(views::all_collection_tabs(
            &models(cx).library.read(cx).user,
        ));
        let include_emulated = self.has_emulated_tab(filter);
        let visible = {
            let saved_handle = views::saved_views(cx);
            saved_handle
                .read(cx)
                .views()
                .visible_tabs_with_emulated(&col_tabs, include_emulated)
        };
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
                            // Reserve the xsmall menu slot even when inactive. Switching
                            // collections must not move the next pointer target.
                            let trailing = Some(if !selected {
                                div().size_5().flex_shrink_0().into_any_element()
                            } else {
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

        specs
            .into_iter()
            .map(|spec| {
                (
                    Key::Tab(spec.tab_key.clone()),
                    render_view_tab_pill(
                        spec,
                        &self.ui_prefs.library_toolbar,
                        Arc::clone(&col_tabs),
                        include_emulated,
                        cx,
                    ),
                )
            })
            .collect()
    }

    pub(super) fn render_view_tabs(
        &mut self,
        filter: &ViewFilter,
        left_extras: AnyElement,
        trailing: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tabs = self
            .view_pills(filter, cx)
            .into_iter()
            .map(|(_, v)| v)
            .collect();
        let tabs_strip = self.tab_strip(tabs, cx);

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
                    .child(left_extras),
            )
            .child(trailing)
            .into_any_element()
    }

    pub(super) fn tab_strip(
        &mut self,
        tabs: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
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
mod emulation;
