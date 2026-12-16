//! The "Edit tabs" popover in the library's top tab bar.
//!
//! Lists every tab (built-in presets and dynamic collections) in their unified
//! order with GPUI native drag-and-drop reordering, coloured circular icon
//! halos, tactile Eye/EyeOff visibility pills (always keeping at least one tab
//! visible), and a compact overflow menu (`…`) for collection actions.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Selectable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, AppContext as _, Context, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    WeakEntity, Window, div, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, legible};

use super::LibraryView;
use super::look::separator;
use crate::chips::PresetChip;
use crate::dialogs::collection::{delete_collection_with_undo, open_collection_dialog};
use crate::views::{self, TabKey};

/// Floating drag preview while reordering tabs inside the "Edit tabs" popover.
#[derive(Clone)]
struct DraggedTab {
    key: TabKey,
    icon: IconName,
    tint: Option<Hsla>,
    label: SharedString,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let tone = self.tint.unwrap_or(theme.primary);
        let tone_fg = legible(tone, &[theme.popover], ICON_CONTRAST, cx);
        h_flex()
            .gap_2()
            .px_3()
            .py_1p5()
            .rounded_full()
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(tone.opacity(0.65))
            .shadow_md()
            .text_xs()
            .font_semibold()
            .child(Icon::new(self.icon).xsmall().text_color(tone_fg))
            .child(self.label.clone())
    }
}

fn tab_row_key(key: &TabKey) -> String {
    match key {
        TabKey::All => "all".into(),
        TabKey::Installed => "installed".into(),
        TabKey::Favorites => "favorites".into(),
        TabKey::Emulated => "emulated".into(),
        TabKey::RecentlyAdded => "recently-added".into(),
        TabKey::View(id) => format!("view-{id}"),
        TabKey::Collection(id) => format!("col-{id}"),
        TabKey::ManualCollection(name) => format!("manual-{name}"),
    }
}

impl LibraryView {
    /// The "Edit tabs" button and popover aligned at the right end of the tab strip.
    pub(super) fn render_tabs_manager_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let view: WeakEntity<LibraryView> = cx.entity().downgrade();
        let counts = self.frame.chip_counts.clone();
        let open = self.tabs_manager_open;
        let theme = cx.theme();
        let primary = theme.primary;
        let trigger_fg = legible(primary, &[theme.background], TEXT_CONTRAST, cx);
        let hairline = irori_ui::surface::hairline_color(cx);
        let trigger_idle_bg = theme.secondary.opacity(0.45);
        let muted = theme.muted_foreground;

        let trigger = Button::new("library-edit-tabs")
            .debug_selector(|| "library-edit-tabs-trigger".into())
            .small()
            .ghost()
            .rounded_full()
            .border_1()
            .selected(open)
            .icon(IconName::Pencil)
            .accessibility_label(t("library.tabs.edit"))
            .tooltip(t("library.tabs.edit_tooltip"))
            .when(open, |el| {
                el.bg(primary.opacity(0.16))
                    .border_color(primary.opacity(0.65))
                    .text_color(trigger_fg)
            })
            .when(!open, |el| {
                el.bg(trigger_idle_bg)
                    .border_color(hairline)
                    .text_color(muted)
            });

        let menu_open_valid = self.tabs_manager_menu_open.as_deref().is_some_and(|slug| {
            slug.strip_prefix("col-").is_some_and(|id| {
                models(cx)
                    .library
                    .read(cx)
                    .user
                    .smart_categories
                    .contains_key(id)
            })
        });

        Popover::new("library-edit-tabs-popover")
            .appearance(false)
            .anchor(Anchor::TopLeft)
            .open(open)
            .overlay_closable(!menu_open_valid)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if this.tabs_manager_open != *open {
                    this.tabs_manager_open = *open;
                    if !*open {
                        this.tabs_manager_menu_open = None;
                    }
                    cx.notify();
                }
            }))
            .trigger(trigger)
            .content(move |_, window, cx| {
                let saved_model = views::saved_views(cx);
                let saved = saved_model.read(cx).views().clone();
                let user = models(cx).library.read(cx).user.clone();
                let col_tabs = views::all_collection_tabs(&user);
                let resolved = saved.resolved_tabs_all(&col_tabs);
                let total = resolved.len();

                let theme = cx.theme();
                let fg = theme.foreground;
                let muted = theme.muted_foreground;
                let primary = theme.primary;
                let popover_bg = theme.popover;
                let accent_fg = legible(primary, &[popover_bg], TEXT_CONTRAST, cx);
                let hairline = irori_ui::surface::hairline_color(cx);
                let row_bg = theme.secondary.opacity(0.32);
                let row_hover = irori_ui::surface::hover_wash(cx);
                let halo_idle_bg = theme.secondary.opacity(0.65);
                let mono = theme.mono_font_family.clone();
                let visible = irori_ui::style::visible_bounds(window);
                let rem = window.rem_size();
                let max_h = (visible.size.height - rem * 14.).max(rem * 10.);

                let visible_count = resolved.iter().filter(|k| !saved.is_tab_hidden(k)).count();

                let rows: Vec<AnyElement> = resolved
                    .iter()
                    .enumerate()
                    .filter_map(|(ix, key)| {
                        let hidden = saved.is_tab_hidden(key);
                        let row_slug = tab_row_key(key);

                        let (icon, icon_color, label, count, pinned): (
                            IconName,
                            Option<Hsla>,
                            SharedString,
                            Option<usize>,
                            bool,
                        ) = match key {
                            TabKey::All => (
                                PresetChip::All.icon(),
                                None,
                                PresetChip::All.label(),
                                counts.preset(PresetChip::All),
                                false,
                            ),
                            TabKey::Installed => (
                                PresetChip::Installed.icon(),
                                None,
                                PresetChip::Installed.label(),
                                counts.preset(PresetChip::Installed),
                                false,
                            ),
                            TabKey::Favorites => (
                                PresetChip::Favourites.icon(),
                                None,
                                PresetChip::Favourites.label(),
                                counts.preset(PresetChip::Favourites),
                                false,
                            ),
                            TabKey::Emulated => (
                                PresetChip::Emulated.icon(),
                                None,
                                PresetChip::Emulated.label(),
                                counts.preset(PresetChip::Emulated),
                                false,
                            ),
                            TabKey::RecentlyAdded => (
                                PresetChip::RecentlyAdded.icon(),
                                None,
                                PresetChip::RecentlyAdded.label(),
                                counts.preset(PresetChip::RecentlyAdded),
                                false,
                            ),
                            TabKey::Collection(id) => {
                                let cat = user.smart_categories.get(id)?;
                                let tint =
                                    irori_ui::categories::colour(cat.look.colour.as_deref(), cx);
                                let icon = irori_ui::categories::icon_for(
                                    &irori_services::CategoryRef::Smart(id.clone()),
                                    cat.look.icon.as_deref(),
                                );
                                (
                                    icon,
                                    tint,
                                    cat.name.clone().into(),
                                    Some(counts.collection(id)),
                                    cat.look.pinned,
                                )
                            }
                            TabKey::ManualCollection(name) => {
                                if !user.categories.contains_key(name) {
                                    return None;
                                }
                                let cat_ref = irori_services::CategoryRef::Manual(name.clone());
                                let look = user.category_look(&cat_ref);
                                let tint = irori_ui::categories::colour(look.colour.as_deref(), cx);
                                let icon =
                                    irori_ui::categories::icon_for(&cat_ref, look.icon.as_deref());
                                (
                                    icon,
                                    tint,
                                    name.clone().into(),
                                    Some(counts.manual_collection(name)),
                                    look.pinned,
                                )
                            }
                            TabKey::View(_) => return None,
                        };

                        let dragged = DraggedTab {
                            key: key.clone(),
                            icon,
                            tint: icon_color,
                            label: label.clone(),
                        };
                        let drop_target = key.clone();
                        let drop_cols = col_tabs.clone();

                        let more_slot: Option<AnyElement> = if let TabKey::Collection(id) = key {
                            let pin_id = id.clone();
                            let edit_id = id.clone();
                            let del_id = id.clone();
                            let up_key = key.clone();
                            let up_cols = col_tabs.clone();
                            let down_key = key.clone();
                            let down_cols = col_tabs.clone();
                            let edit_view = view.clone();
                            let menu_view = view.clone();
                            let menu_slug = row_slug.clone();
                            let slug = row_slug.clone();
                            let del_row_slug = row_slug.clone();
                            let can_up = ix > 0;
                            let can_down = ix + 1 < total;
                            Some(
                                Button::new(SharedString::from(format!("tab-more-{row_slug}")))
                                    .debug_selector(move || format!("tab-more-{slug}"))
                                    .xsmall()
                                    .ghost()
                                    .rounded_full()
                                    .icon(IconName::Ellipsis)
                                    .tooltip(t("library.views.tab_menu"))
                                    .dropdown_menu_with_anchor(
                                        Anchor::TopRight,
                                        move |mut menu, _, _| {
                                            let pin_id = pin_id.clone();
                                            let edit_id = edit_id.clone();
                                            let del_id = del_id.clone();
                                            let up_key = up_key.clone();
                                            let up_cols = up_cols.clone();
                                            let down_key = down_key.clone();
                                            let down_cols = down_cols.clone();
                                            let edit_view = edit_view.clone();
                                            menu = menu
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
                                                    .on_click(move |_, _, cx| {
                                                        crate::set_category_pinned(
                                                            &irori_services::CategoryRef::Smart(
                                                                pin_id.clone(),
                                                            ),
                                                            !pinned,
                                                            cx,
                                                        );
                                                    }),
                                                )
                                                .item(
                                                    PopupMenuItem::new(t(
                                                        "library.collection.edit",
                                                    ))
                                                    .icon(Icon::new(IconName::Pencil))
                                                    .on_click(move |_, window, cx| {
                                                        edit_view
                                                            .update(cx, |this, cx| {
                                                                this.tabs_manager_open = false;
                                                                this.tabs_manager_menu_open = None;
                                                                cx.notify();
                                                            })
                                                            .ok();
                                                        open_collection_dialog(
                                                            Some(edit_id.clone()),
                                                            window,
                                                            cx,
                                                        );
                                                    }),
                                                );
                                            if can_up || can_down {
                                                menu = menu.separator();
                                                if can_up {
                                                    menu = menu.item(
                                                        PopupMenuItem::new(t(
                                                            "library.tabs.move_up",
                                                        ))
                                                        .icon(Icon::new(IconName::ChevronUp))
                                                        .on_click(move |_, _, cx| {
                                                            let cols = up_cols.clone();
                                                            let k = up_key.clone();
                                                            views::saved_views(cx).update(
                                                                cx,
                                                                |m, cx| {
                                                                    m.update(
                                                                        |v| {
                                                                            v.shift_tab_all(
                                                                                &k, -1, &cols,
                                                                            )
                                                                        },
                                                                        cx,
                                                                    )
                                                                },
                                                            );
                                                        }),
                                                    );
                                                }
                                                if can_down {
                                                    menu = menu.item(
                                                        PopupMenuItem::new(t(
                                                            "library.tabs.move_down",
                                                        ))
                                                        .icon(Icon::new(IconName::ChevronDown))
                                                        .on_click(move |_, _, cx| {
                                                            let cols = down_cols.clone();
                                                            let k = down_key.clone();
                                                            views::saved_views(cx).update(
                                                                cx,
                                                                |m, cx| {
                                                                    m.update(
                                                                        |v| {
                                                                            v.shift_tab_all(
                                                                                &k, 1, &cols,
                                                                            )
                                                                        },
                                                                        cx,
                                                                    )
                                                                },
                                                            );
                                                        }),
                                                    );
                                                }
                                            }
                                            let del_slug = del_row_slug.clone();
                                            menu.separator().item(
                                                PopupMenuItem::element(move |_, cx| {
                                                    let sel = format!("tab-more-delete-{del_slug}");
                                                    h_flex()
                                                        .debug_selector(move || sel.clone())
                                                        .items_center()
                                                        .text_color(cx.theme().danger)
                                                        .font_medium()
                                                        .child(t("library.views.delete"))
                                                })
                                                .icon(Icon::new(IconName::Trash))
                                                .on_click(move |_, window, cx| {
                                                    delete_collection_with_undo(
                                                        del_id.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                }),
                                            )
                                        },
                                    )
                                    .on_open_change(move |menu_open, _, cx| {
                                        let slug = menu_slug.clone();
                                        let _ = menu_view.update(cx, |this, cx| {
                                            if *menu_open {
                                                this.tabs_manager_menu_open = Some(slug);
                                            } else if this.tabs_manager_menu_open.as_deref()
                                                == Some(slug.as_str())
                                            {
                                                this.tabs_manager_menu_open = None;
                                            }
                                            cx.notify();
                                        });
                                    })
                                    .into_any_element(),
                            )
                        } else {
                            None
                        };

                        let is_last_visible = !hidden && visible_count <= 1;
                        let vis_key = key.clone();
                        let vis_view = view.clone();
                        let slug = row_slug.clone();
                        let vis_tooltip = if is_last_visible {
                            t("library.tabs.keep_one_visible")
                        } else if hidden {
                            t("library.tabs.show_all")
                        } else {
                            t("library.tabs.hide")
                        };
                        let eye_toggle = h_flex()
                            .id(SharedString::from(format!("tab-vis-{row_slug}")))
                            .debug_selector(move || format!("tab-vis-{slug}"))
                            .keyboard_focusable(cx)
                            .flex_none()
                            .size(rems(1.7))
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .border_1()
                            .when(is_last_visible, |el| el.opacity(0.4))
                            .when(!is_last_visible, |el| el.cursor_pointer())
                            .when(!hidden, |el| {
                                el.bg(primary.opacity(0.16))
                                    .border_color(primary.opacity(0.6))
                                    .text_color(accent_fg)
                            })
                            .when(hidden, |el| {
                                el.bg(theme.secondary.opacity(0.42))
                                    .border_color(hairline)
                                    .text_color(muted)
                                    .when(!is_last_visible, |el| {
                                        el.hover(move |s| s.bg(row_hover).text_color(fg))
                                    })
                            })
                            .tooltip(move |window, cx| {
                                Tooltip::new(vis_tooltip.clone()).build(window, cx)
                            })
                            .child(
                                Icon::new(if hidden {
                                    IconName::EyeOff
                                } else {
                                    IconName::Eye
                                })
                                .xsmall(),
                            )
                            .when(!is_last_visible, |el| {
                                el.on_click(move |_, window, cx| {
                                    let k = vis_key.clone();
                                    let next_hidden = !hidden;
                                    let _ = vis_view.update(cx, |this, cx| {
                                        this.set_tab_hidden_and_sync(
                                            &k,
                                            next_hidden,
                                            Some(window),
                                            cx,
                                        );
                                    });
                                })
                            });

                        let halo = {
                            let halo_fg = match icon_color {
                                Some(tint) if !hidden => {
                                    legible(tint, &[popover_bg], ICON_CONTRAST, cx)
                                }
                                _ if hidden => muted.opacity(0.6),
                                _ => fg,
                            };
                            let (h_bg, h_border) = match icon_color {
                                Some(tint) if !hidden => (tint.opacity(0.16), tint.opacity(0.42)),
                                _ => (halo_idle_bg, hairline),
                            };
                            h_flex()
                                .flex_none()
                                .size(rems(1.7))
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .bg(h_bg)
                                .border_1()
                                .border_color(h_border)
                                .child(Icon::new(icon).xsmall().text_color(halo_fg))
                        };

                        let visible_count_badge = count.filter(|&n| n > 0).map(|n| {
                            div()
                                .flex_none()
                                .px_1p5()
                                .py_0p5()
                                .rounded_full()
                                .bg(theme.secondary.opacity(0.55))
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(muted)
                                .child(n.to_string())
                        });

                        Some(
                            h_flex()
                                .id(SharedString::from(format!("tab-mgr-row-{row_slug}")))
                                .debug_selector(move || format!("tab-mgr-row-{row_slug}"))
                                .w_full()
                                .items_center()
                                .gap_2()
                                .px_2p5()
                                .py_1p5()
                                .rounded(rems(0.85))
                                .bg(row_bg)
                                .border_1()
                                .border_color(hairline)
                                .when(hidden, |el| el.opacity(0.65))
                                .hover(move |s| s.bg(row_hover))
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
                                    Icon::new(IconName::GripVertical)
                                        .xsmall()
                                        .flex_shrink_0()
                                        .text_color(muted.opacity(0.6)),
                                )
                                .child(halo)
                                .child(
                                    h_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .text_xs()
                                                .font_medium()
                                                .truncate()
                                                .text_color(if hidden { muted } else { fg })
                                                .child(label),
                                        )
                                        .children(visible_count_badge),
                                )
                                .child(
                                    h_flex()
                                        .flex_none()
                                        .items_center()
                                        .gap_1()
                                        .children(more_slot)
                                        .child(eye_toggle),
                                )
                                .into_any_element(),
                        )
                    })
                    .collect();

                let hidden_keys: Vec<TabKey> = resolved
                    .iter()
                    .filter(|k| saved.is_tab_hidden(k))
                    .cloned()
                    .collect();
                let show_all_cols = col_tabs.clone();
                let show_all_btn = (!hidden_keys.is_empty()).then(|| {
                    Button::new("edit-tabs-show-all")
                        .xsmall()
                        .outline()
                        .rounded_full()
                        .icon(IconName::Eye)
                        .label(t("library.tabs.show_all"))
                        .on_click(move |_, _, cx| {
                            let keys = hidden_keys.clone();
                            let cols = show_all_cols.clone();
                            views::saved_views(cx).update(cx, |m, cx| {
                                m.update(
                                    |v| {
                                        for k in &keys {
                                            v.set_tab_hidden_all(k, false, &cols);
                                        }
                                    },
                                    cx,
                                )
                            });
                        })
                });
                let new_col_view = view.clone();
                let new_collection_btn = Button::new("edit-tabs-new-collection")
                    .small()
                    .ghost()
                    .rounded_full()
                    .bg(primary.opacity(0.16))
                    .border_1()
                    .border_color(primary.opacity(0.55))
                    .text_color(accent_fg)
                    .font_semibold()
                    .icon(IconName::Plus)
                    .label(t("library.collection.new_button"))
                    .on_click(move |_, window, cx| {
                        new_col_view
                            .update(cx, |this, cx| {
                                this.tabs_manager_open = false;
                                this.tabs_manager_menu_open = None;
                                cx.notify();
                            })
                            .ok();
                        open_collection_dialog(None, window, cx);
                    });

                let header = h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(div().text_sm().font_bold().child(t("library.tabs.edit")))
                            .child(
                                div()
                                    .flex_none()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(theme.secondary.opacity(0.5))
                                    .border_1()
                                    .border_color(hairline)
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .text_color(muted)
                                    .child(t_args(
                                        "library.tabs.shown_count",
                                        &[("count", &visible_count.to_string())],
                                    )),
                            ),
                    )
                    .children(show_all_btn);

                irori_ui::surface::glass_panel(rem * 0.95, cx)
                    .id("library-edit-tabs-panel")
                    .debug_selector(|| "library-edit-tabs-panel".into())
                    .flex()
                    .flex_col()
                    .w(rems(25.5))
                    .p_3p5()
                    .gap_2p5()
                    .text_color(theme.popover_foreground)
                    .child(header)
                    .child(separator(cx))
                    .child(
                        v_flex().w_full().max_h(max_h).child(
                            v_flex().flex_1().overflow_hidden().child(
                                div().flex_1().overflow_hidden().child(
                                    v_flex()
                                        .id("library-edit-tabs-list")
                                        .size_full()
                                        .overflow_y_scrollbar()
                                        .pr_1()
                                        .gap_1p5()
                                        .children(rows),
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
                            .gap_2()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(Icon::new(IconName::GripVertical).xsmall())
                                    .child(t("library.tabs.drag_hint")),
                            )
                            .child(new_collection_btn),
                    )
            })
            .into_any_element()
    }
}

/// Default filter criteria for a tab before per-tab sort/group overrides.
pub(super) fn tab_default_filter(tab: &TabKey) -> crate::ViewFilter {
    match tab {
        TabKey::All | TabKey::View(_) => PresetChip::All.filter(),
        TabKey::Installed => PresetChip::Installed.filter(),
        TabKey::Favorites => PresetChip::Favourites.filter(),
        TabKey::Emulated => PresetChip::Emulated.filter(),
        TabKey::RecentlyAdded => PresetChip::RecentlyAdded.filter(),
        TabKey::Collection(id) => crate::chips::collection_filter(id),
        TabKey::ManualCollection(name) => crate::chips::manual_collection_filter(name),
    }
}
