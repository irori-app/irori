//! The "Edit tabs" popover in the library's top tab bar.
//!
//! Lists every tab (built-in presets and dynamic collections) in their unified
//! order with GPUI native drag-and-drop reordering, aligned ↑/↓ controls,
//! visibility toggles (always keeping at least one tab visible), and a compact
//! overflow menu (`…`) for collection actions.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, AppContext as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    WeakEntity, Window, div, rems,
};
use irori_ui::i18n::t;
use irori_ui::models;

use super::LibraryView;
use super::look::separator;
use crate::chips::PresetChip;
use crate::dialogs::collection::{delete_collection_with_undo, open_collection_dialog};
use crate::views::{self, TabKey};

/// Floating drag preview while reordering tabs inside the "Edit tabs" popover.
#[derive(Clone)]
struct DraggedTab {
    key: TabKey,
    label: SharedString,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .gap_2()
            .px_3()
            .py_1()
            .rounded(theme.radius)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .shadow_md()
            .text_sm()
            .child(Icon::new(IconName::GripVertical).small())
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
    }
}

impl LibraryView {
    /// The "Edit tabs" button and popover aligned at the right end of the tab strip.
    pub(super) fn render_tabs_manager_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let view: WeakEntity<LibraryView> = cx.entity().downgrade();
        let counts = self.frame.chip_counts.clone();
        let open = self.tabs_manager_open;

        Popover::new("library-edit-tabs-popover")
            .appearance(false)
            .anchor(Anchor::TopLeft)
            .open(open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if this.tabs_manager_open != *open {
                    this.tabs_manager_open = *open;
                    cx.notify();
                }
            }))
            .trigger(
                Button::new("library-edit-tabs")
                    .debug_selector(|| "library-edit-tabs-trigger".into())
                    .small()
                    .outline()
                    .rounded_full()
                    .icon(IconName::Pencil)
                    .accessibility_label(t("library.tabs.edit"))
                    .tooltip(t("library.tabs.edit_tooltip")),
            )
            .content(move |_, window, cx| {
                let saved_model = views::saved_views(cx);
                let saved = saved_model.read(cx).views().clone();
                let user = models(cx).library.read(cx).user.clone();
                let smart_ids = views::smart_collection_ids(&user);
                let resolved = saved.resolved_tabs(&smart_ids);
                let total = resolved.len();

                let theme = cx.theme();
                let fg = theme.foreground;
                let muted = theme.muted_foreground;
                let border = theme.border;
                let hover_bg = theme.secondary.opacity(0.55);
                let radius = theme.radius;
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
                            Option<gpui_kit::Hsla>,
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
                            TabKey::View(_) => return None,
                        };

                        let dragged = DraggedTab {
                            key: key.clone(),
                            label: label.clone(),
                        };
                        let drop_target = key.clone();
                        let drop_smart = smart_ids.clone();
                        let up_key = key.clone();
                        let up_smart = smart_ids.clone();
                        let down_key = key.clone();
                        let down_smart = smart_ids.clone();

                        // Fixed-width collection menu slot (`…`) so every row's
                        // ↑/↓ arrows and right-aligned Switch form clean vertical columns.
                        let more_slot: AnyElement = if let TabKey::Collection(id) = key {
                            let pin_id = id.clone();
                            let edit_id = id.clone();
                            let del_id = id.clone();
                            let edit_view = view.clone();
                            let slug = row_slug.clone();
                            h_flex()
                                .w(rems(1.5))
                                .flex_none()
                                .justify_center()
                                .child(
                                    Button::new(SharedString::from(format!("tab-more-{row_slug}")))
                                        .debug_selector(move || format!("tab-more-{slug}"))
                                        .xsmall()
                                        .ghost()
                                        .rounded_full()
                                        .icon(IconName::Ellipsis)
                                        .tooltip(t("library.views.tab_menu"))
                                        .dropdown_menu(move |menu, _, _| {
                                            let pin_id = pin_id.clone();
                                            let edit_id = edit_id.clone();
                                            let del_id = del_id.clone();
                                            let edit_view = edit_view.clone();
                                            menu.item(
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
                                                PopupMenuItem::new(t("library.collection.edit"))
                                                    .icon(Icon::new(IconName::Pencil))
                                                    .on_click(move |_, window, cx| {
                                                        edit_view
                                                            .update(cx, |this, cx| {
                                                                this.tabs_manager_open = false;
                                                                cx.notify();
                                                            })
                                                            .ok();
                                                        open_collection_dialog(
                                                            Some(edit_id.clone()),
                                                            window,
                                                            cx,
                                                        );
                                                    }),
                                            )
                                            .separator()
                                            .item(
                                                PopupMenuItem::new(t("library.views.delete"))
                                                    .icon(Icon::new(IconName::Trash))
                                                    .on_click(move |_, window, cx| {
                                                        delete_collection_with_undo(
                                                            del_id.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    }),
                                            )
                                        }),
                                )
                                .into_any_element()
                        } else {
                            div().w(rems(1.5)).flex_none().into_any_element()
                        };

                        let reorder_slot = h_flex()
                            .flex_none()
                            .items_center()
                            .gap_0p5()
                            .child(
                                Button::new(SharedString::from(format!("tab-up-{row_slug}")))
                                    .xsmall()
                                    .ghost()
                                    .rounded_full()
                                    .icon(IconName::ChevronUp)
                                    .disabled(ix == 0)
                                    .tooltip(t("library.tabs.move_up"))
                                    .on_click(move |_, _, cx| {
                                        let smart = up_smart.clone();
                                        let k = up_key.clone();
                                        views::saved_views(cx).update(cx, |m, cx| {
                                            m.update(|v| v.shift_tab(&k, -1, &smart), cx)
                                        });
                                    }),
                            )
                            .child(
                                Button::new(SharedString::from(format!("tab-down-{row_slug}")))
                                    .xsmall()
                                    .ghost()
                                    .rounded_full()
                                    .icon(IconName::ChevronDown)
                                    .disabled(ix + 1 >= total)
                                    .tooltip(t("library.tabs.move_down"))
                                    .on_click(move |_, _, cx| {
                                        let smart = down_smart.clone();
                                        let k = down_key.clone();
                                        views::saved_views(cx).update(cx, |m, cx| {
                                            m.update(|v| v.shift_tab(&k, 1, &smart), cx)
                                        });
                                    }),
                            );

                        let is_last_visible = !hidden && visible_count <= 1;
                        let vis_key = key.clone();
                        let vis_view = view.clone();
                        let slug = row_slug.clone();
                        let switch_slot = div()
                            .id(SharedString::from(format!("tab-vis-wrap-{row_slug}")))
                            .debug_selector(move || format!("tab-vis-{slug}"))
                            .pl_1()
                            .flex_none()
                            .when(is_last_visible, |el| {
                                el.tooltip(|window, cx| {
                                    Tooltip::new(t("library.tabs.keep_one_visible"))
                                        .build(window, cx)
                                })
                            })
                            .child(
                                Switch::new(SharedString::from(format!("tab-vis-{row_slug}")))
                                    .small()
                                    .checked(!hidden)
                                    .disabled(is_last_visible)
                                    .on_click(move |checked: &bool, window, cx| {
                                        let k = vis_key.clone();
                                        let next_hidden = !*checked;
                                        let _ = vis_view.update(cx, |this, cx| {
                                            this.set_tab_hidden_and_sync(
                                                &k,
                                                next_hidden,
                                                Some(window),
                                                cx,
                                            );
                                        });
                                    }),
                            );

                        let mono = theme.mono_font_family.clone();
                        Some(
                            h_flex()
                                .id(SharedString::from(format!("tab-mgr-row-{row_slug}")))
                                .debug_selector(move || format!("tab-mgr-row-{row_slug}"))
                                .w_full()
                                .items_center()
                                .gap_2()
                                .px_2()
                                .py_1p5()
                                .rounded(radius)
                                .when(ix > 0, |el| {
                                    el.border_t_1().border_color(border.opacity(0.35))
                                })
                                .hover(move |s| s.bg(hover_bg))
                                .on_drag(dragged, |d, _, _, cx| cx.new(|_| d.clone()))
                                .drag_over::<DraggedTab>(|style, _, _, cx| {
                                    style.bg(cx.theme().drop_target)
                                })
                                .on_drop(move |d: &DraggedTab, _, cx| {
                                    let from = d.key.clone();
                                    let to = drop_target.clone();
                                    let smart = drop_smart.clone();
                                    views::saved_views(cx).update(cx, |m, cx| {
                                        m.update(|v| v.move_tab(&from, &to, &smart), cx)
                                    });
                                })
                                .child(
                                    Icon::new(IconName::GripVertical)
                                        .xsmall()
                                        .flex_shrink_0()
                                        .text_color(muted.opacity(0.75)),
                                )
                                .child(Icon::new(icon).xsmall().flex_shrink_0().text_color(
                                    if hidden {
                                        muted.opacity(0.6)
                                    } else {
                                        icon_color.unwrap_or(fg)
                                    },
                                ))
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
                                        .when_some(count, |el, n| {
                                            el.child(
                                                div()
                                                    .flex_none()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(theme.secondary.opacity(0.55))
                                                    .font_family(mono.clone())
                                                    .text_xs()
                                                    .text_color(muted)
                                                    .child(n.to_string()),
                                            )
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .flex_none()
                                        .items_center()
                                        .gap_1()
                                        .child(more_slot)
                                        .child(reorder_slot)
                                        .child(switch_slot),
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
                let show_all_smart = smart_ids.clone();
                let show_all_btn = (!hidden_keys.is_empty()).then(|| {
                    Button::new("edit-tabs-show-all")
                        .xsmall()
                        .ghost()
                        .icon(IconName::Eye)
                        .label(t("library.tabs.show_all"))
                        .on_click(move |_, _, cx| {
                            let keys = hidden_keys.clone();
                            let smart = show_all_smart.clone();
                            views::saved_views(cx).update(cx, |m, cx| {
                                m.update(
                                    |v| {
                                        for k in &keys {
                                            v.set_tab_hidden(k, false, &smart);
                                        }
                                    },
                                    cx,
                                )
                            });
                        })
                });
                let has_show_all = show_all_btn.is_some();
                let new_col_view = view.clone();
                let is_dark = theme.mode.is_dark();
                let list_card_bg = theme.secondary.opacity(if is_dark { 0.30 } else { 0.55 });
                let list_card_border = irori_ui::surface::hairline_color(cx);
                let accent_fg = irori_ui::style::legible(
                    theme.primary,
                    &[theme.popover],
                    irori_ui::style::TEXT_CONTRAST,
                    cx,
                );
                let new_collection_btn = Button::new("edit-tabs-new-collection")
                    .small()
                    .ghost()
                    .rounded_full()
                    .when(!has_show_all, |b| b.w_full())
                    .bg(theme.primary.opacity(0.16))
                    .border_1()
                    .border_color(theme.primary.opacity(0.38))
                    .text_color(accent_fg)
                    .font_semibold()
                    .icon(IconName::Plus)
                    .label(t("library.collection.new_button"))
                    .on_click(move |_, window, cx| {
                        new_col_view
                            .update(cx, |this, cx| {
                                this.tabs_manager_open = false;
                                cx.notify();
                            })
                            .ok();
                        open_collection_dialog(None, window, cx);
                    });
                irori_ui::surface::glass_panel(rem * 0.95, cx)
                    .id("library-edit-tabs-panel")
                    .debug_selector(|| "library-edit-tabs-panel".into())
                    .flex()
                    .flex_col()
                    .w(rems(25.5))
                    .p_3p5()
                    .gap_2p5()
                    .text_color(theme.popover_foreground)
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(div().text_sm().font_bold().child(t("library.tabs.edit")))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(t("library.tabs.edit_hint")),
                            ),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .max_h(max_h)
                            .p_1()
                            .rounded(rems(0.7))
                            .bg(list_card_bg)
                            .border_1()
                            .border_color(list_card_border)
                            .child(
                                v_flex().flex_1().overflow_hidden().child(
                                    div().flex_1().overflow_hidden().child(
                                        v_flex()
                                            .id("library-edit-tabs-list")
                                            .size_full()
                                            .overflow_y_scrollbar()
                                            .pr_1()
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
                            .children(show_all_btn)
                            .child(
                                div()
                                    .when(!has_show_all, |d| d.w_full())
                                    .child(new_collection_btn),
                            ),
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
    }
}
