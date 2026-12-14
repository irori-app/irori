//! Left-hand navigation rail renderers for Stores Hub.

use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use irori_ui::style::{
    ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, legible, max_h_scroll,
};
use irori_ui::surface::{
    elevation_shadow, hairline_color, hairline_strong, hover_wash, popover_frame,
};

use super::*;

/// Floating drag preview while reordering connected stores in the left rail.
#[derive(Clone)]
struct DraggedStore {
    runner: Runner,
    name: SharedString,
}

impl Render for DraggedStore {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .gap_2()
            .px_3()
            .py_1p5()
            .rounded_full()
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(hairline_strong(cx))
            .shadow(elevation_shadow(cx))
            .text_sm()
            .font_medium()
            .items_center()
            .child(
                Icon::new(IconName::GripVertical)
                    .xsmall()
                    .text_color(theme.muted_foreground),
            )
            .child(store_icon(self.runner).small().text_color(theme.foreground))
            .child(self.name.clone())
    }
}

/// Circular icon medallion used in left rail rows.
pub(super) fn rail_icon_halo(
    icon: Icon,
    active_tone: Option<gpui_kit::Hsla>,
    cx: &gpui_kit::App,
) -> gpui_kit::Div {
    let theme = cx.theme();
    let (bg, fg) = match active_tone {
        Some(tone) => (
            tone.opacity(0.16),
            legible(tone, &[theme.group_box, theme.secondary], ICON_CONTRAST, cx),
        ),
        None => (theme.muted.opacity(0.5), theme.muted_foreground),
    };
    div()
        .size(rems(1.65))
        .rounded_full()
        .bg(bg)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .child(icon.xsmall().text_color(fg))
}

/// Reorder metadata for a connected store row when 2 or more stores are active.
#[derive(Clone, Copy)]
pub(super) struct ConnectedReorderCtx {
    pub(super) index: usize,
    pub(super) total: usize,
    pub(super) has_custom: bool,
}

impl AccountsView {
    pub(super) fn render_rail_heading(label: SharedString, cx: &Context<Self>) -> AnyElement {
        div()
            .px_2p5()
            .pt_2()
            .pb_1()
            .text_xs()
            .font_semibold()
            .text_color(cx.theme().muted_foreground)
            .child(label)
            .into_any_element()
    }

    pub(super) fn render_connected_rail_heading(
        &self,
        has_custom: bool,
        can_reorder: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        h_flex()
            .w_full()
            .px_2p5()
            .pt_2()
            .pb_1()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(muted)
                    .child(t("manage.accounts.section.connected")),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .when(can_reorder && has_custom, |row| {
                        row.child(
                            Button::new("stores-priority-reset")
                                .debug_selector(|| "stores-priority-reset".into())
                                .xsmall()
                                .ghost()
                                .rounded_full()
                                .icon(IconName::RotateCcw)
                                .label(t("manage.accounts.priority.reset"))
                                .tooltip(t("manage.accounts.priority.reset_tip"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.reset_store_priority(cx);
                                })),
                        )
                    })
                    .when(can_reorder, |row| {
                        row.child(
                            div()
                                .debug_selector(|| "stores-priority-hint".into())
                                .child(crate::common::info_tip(
                                    "stores-priority-hint",
                                    t("manage.accounts.priority.hint"),
                                    cx,
                                )),
                        )
                    }),
            )
            .into_any_element()
    }

    pub(super) fn render_store_rail_row(
        &self,
        card_data: &StoreCard,
        reorder: Option<ConnectedReorderCtx>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let runner = card_data.runner;
        let section = classify_card(card_data);
        let is_selected = self.selected == Some(SourceSelection::Store(runner));
        let is_connected = section == AccountSection::Connected;
        let has_expired =
            card_data.expired.is_some() || card_data.accounts.iter().any(|a| a.expired.is_some());
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let accent = theme.primary;

        let status_dot_color = if has_expired {
            Some(theme.warning)
        } else if is_connected {
            if card_data.accounts.iter().any(|a| a.signed_in) || card_data.xbox_live_connected {
                Some(theme.success)
            } else {
                Some(theme.info)
            }
        } else {
            None
        };

        let row_bg = if is_selected {
            accent.opacity(0.16)
        } else {
            gpui_kit::transparent_black()
        };
        let row_hover = if is_selected {
            accent.opacity(0.22)
        } else {
            hover_wash(cx)
        };
        let row_border = if is_selected {
            accent.opacity(0.55)
        } else {
            gpui_kit::transparent_black()
        };
        let active_fg = legible(
            accent,
            &[theme.group_box, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );
        let label_fg = if is_selected {
            active_fg
        } else if card_data.disabled {
            muted
        } else {
            theme.foreground
        };
        let halo_tone = (is_connected || is_selected).then(|| model::store_accent(runner, cx));

        let id = format!("account-{}", runner.id());
        let row = h_flex()
            .id(ElementId::Name(id.clone().into()))
            .debug_selector(move || id.clone())
            .keyboard_focusable(cx)
            .w_full()
            .items_center()
            .gap_2()
            .px_2p5()
            .py_1p5()
            .rounded_full()
            .bg(row_bg)
            .border_1()
            .border_color(row_border)
            .cursor_pointer()
            .hover(move |s| s.bg(row_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_source(SourceSelection::Store(runner), cx);
            }))
            .when(reorder.is_some(), |row| {
                row.child(
                    Icon::new(IconName::GripVertical)
                        .xsmall()
                        .flex_shrink_0()
                        .text_color(muted.opacity(0.6)),
                )
            })
            .child(rail_icon_halo(store_icon(runner), halo_tone, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .when(is_selected, |d| d.font_semibold())
                    .when(!is_selected && is_connected, |d| d.font_medium())
                    .text_color(label_fg)
                    .truncate()
                    .child(runner.store_name()),
            )
            .when_some(status_dot_color, |row, dot| {
                row.child(div().w_1p5().h_1p5().rounded_full().bg(dot).flex_shrink_0())
            })
            .when(is_connected && card_data.games > 0, |row| {
                row.child(
                    div()
                        .text_xs()
                        .text_color(if is_selected { active_fg } else { muted })
                        .flex_shrink_0()
                        .child(card_data.games.to_string()),
                )
            });

        if let Some(ctx) = reorder {
            let dragged = DraggedStore {
                runner,
                name: SharedString::from(runner.store_name()),
            };
            let view = cx.entity().downgrade();
            row.on_drag(dragged, |d, _, _, cx| cx.new(|_| d.clone()))
                .drag_over::<DraggedStore>(|style, _, _, cx| style.bg(cx.theme().drop_target))
                .on_drop(cx.listener(move |this, d: &DraggedStore, _, cx| {
                    this.drop_connected_store(d.runner, runner, cx);
                }))
                .context_menu(move |mut menu, _, cx| {
                    let theme = cx.theme();
                    let info_color = legible(theme.info, &[theme.popover], ICON_CONTRAST, cx);
                    let primary_color = legible(theme.primary, &[theme.popover], ICON_CONTRAST, cx);
                    let warning_color = legible(theme.warning, &[theme.popover], ICON_CONTRAST, cx);
                    if ctx.index > 0 {
                        let up_view = view.clone();
                        menu = menu.item(
                            PopupMenuItem::new(t("manage.accounts.priority.move_up"))
                                .icon(Icon::new(IconName::ChevronUp).text_color(info_color))
                                .on_click(move |_, _, cx| {
                                    let _ = up_view.update(cx, |this, cx| {
                                        this.shift_connected_store(runner, -1, cx);
                                    });
                                }),
                        );
                    }
                    if ctx.index + 1 < ctx.total {
                        let down_view = view.clone();
                        menu = menu.item(
                            PopupMenuItem::new(t("manage.accounts.priority.move_down"))
                                .icon(Icon::new(IconName::ChevronDown).text_color(info_color))
                                .on_click(move |_, _, cx| {
                                    let _ = down_view.update(cx, |this, cx| {
                                        this.shift_connected_store(runner, 1, cx);
                                    });
                                }),
                        );
                    }
                    if ctx.index > 0 {
                        let top_view = view.clone();
                        menu = menu.item(
                            PopupMenuItem::new(t("manage.accounts.priority.move_top"))
                                .icon(Icon::new(IconName::ArrowUp).text_color(primary_color))
                                .on_click(move |_, _, cx| {
                                    let _ = top_view.update(cx, |this, cx| {
                                        this.move_connected_store_to_top(runner, cx);
                                    });
                                }),
                        );
                    }
                    if ctx.has_custom {
                        let reset_view = view.clone();
                        menu = menu.separator().item(
                            PopupMenuItem::new(t("manage.accounts.priority.reset"))
                                .icon(Icon::new(IconName::RotateCcw).text_color(warning_color))
                                .on_click(move |_, _, cx| {
                                    let _ = reset_view.update(cx, |this, cx| {
                                        this.reset_store_priority(cx);
                                    });
                                }),
                        );
                    }
                    menu
                })
                .into_any_element()
        } else {
            row.into_any_element()
        }
    }

    pub(super) fn render_importer_rail_row(
        &self,
        launcher: ExternalLauncher,
        detected: bool,
        auto_sync: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_selected = self.selected == Some(SourceSelection::Importer(launcher));
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let accent = theme.primary;
        let success = theme.success;

        let row_bg = if is_selected {
            accent.opacity(0.16)
        } else {
            gpui_kit::transparent_black()
        };
        let row_hover = if is_selected {
            accent.opacity(0.22)
        } else {
            hover_wash(cx)
        };
        let row_border = if is_selected {
            accent.opacity(0.55)
        } else {
            gpui_kit::transparent_black()
        };
        let active_fg = legible(
            accent,
            &[theme.group_box, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );
        let success_fg = legible(
            success,
            &[theme.group_box, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );

        let id = format!("importer-rail-{}", launcher.id());
        h_flex()
            .id(ElementId::Name(id.clone().into()))
            .debug_selector(move || id.clone())
            .keyboard_focusable(cx)
            .w_full()
            .items_center()
            .gap_2()
            .px_2p5()
            .py_1p5()
            .rounded_full()
            .bg(row_bg)
            .border_1()
            .border_color(row_border)
            .cursor_pointer()
            .hover(move |s| s.bg(row_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_source(SourceSelection::Importer(launcher), cx);
            }))
            .child(rail_icon_halo(
                launcher.icon(),
                (detected || is_selected).then_some(accent),
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .when(is_selected, |d| d.font_semibold())
                    .when(!is_selected && detected, |d| d.font_medium())
                    .text_color(if is_selected {
                        active_fg
                    } else if detected {
                        theme.foreground
                    } else {
                        muted
                    })
                    .truncate()
                    .child(launcher.short_name()),
            )
            .when(detected && auto_sync, |row| {
                row.child(
                    div()
                        .px_1p5()
                        .py_0p5()
                        .rounded_full()
                        .bg(success.opacity(0.16))
                        .border_1()
                        .border_color(success.opacity(0.45))
                        .text_xs()
                        .font_semibold()
                        .text_color(success_fg)
                        .flex_shrink_0()
                        .child(t("manage.accounts.rail.auto_badge")),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_wine_launcher_rail_row(
        &self,
        status: &irori_launchers::LauncherStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = status.launcher;
        let is_selected = self.selected == Some(SourceSelection::WineLauncher(kind));
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let accent = theme.primary;

        let row_bg = if is_selected {
            accent.opacity(0.16)
        } else {
            gpui_kit::transparent_black()
        };
        let row_hover = if is_selected {
            accent.opacity(0.22)
        } else {
            hover_wash(cx)
        };
        let row_border = if is_selected {
            accent.opacity(0.55)
        } else {
            gpui_kit::transparent_black()
        };
        let active_fg = legible(
            accent,
            &[theme.group_box, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );

        let icon = StoreLogo::of_launcher(kind.id())
            .map(StoreLogo::icon)
            .unwrap_or_else(|| Icon::new(IconName::Rocket));
        let id = format!("wine-launcher-rail-{}", kind.id());
        h_flex()
            .id(ElementId::Name(id.clone().into()))
            .debug_selector(move || id.clone())
            .keyboard_focusable(cx)
            .w_full()
            .items_center()
            .gap_2()
            .px_2p5()
            .py_1p5()
            .rounded_full()
            .bg(row_bg)
            .border_1()
            .border_color(row_border)
            .cursor_pointer()
            .hover(move |s| s.bg(row_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_source(SourceSelection::WineLauncher(kind), cx);
            }))
            .child(rail_icon_halo(
                icon,
                (status.installed || is_selected).then_some(accent),
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .when(is_selected, |d| d.font_semibold())
                    .when(!is_selected && status.installed, |d| d.font_medium())
                    .text_color(if is_selected {
                        active_fg
                    } else if status.installed {
                        theme.foreground
                    } else {
                        muted
                    })
                    .truncate()
                    .child(kind.display_name()),
            )
            .when(status.installed, |row| {
                row.child(
                    div()
                        .w_1p5()
                        .h_1p5()
                        .rounded_full()
                        .bg(theme.success)
                        .flex_shrink_0(),
                )
            })
            .when(status.games > 0, |row| {
                row.child(
                    div()
                        .text_xs()
                        .text_color(if is_selected { active_fg } else { muted })
                        .flex_shrink_0()
                        .child(status.games.to_string()),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_hidden_rail_popover(
        &self,
        inactive_cards: &[StoreCard],
        romm_inactive: bool,
        undetected_importers: &[ExternalLauncher],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hidden_count =
            inactive_cards.len() + usize::from(romm_inactive) + undetected_importers.len();
        let romm_selected = self.selected == Some(SourceSelection::Romm);
        let open = self.hidden_open;
        let muted = cx.theme().muted_foreground;
        let hairline = hairline_color(cx);
        let view = cx.entity().downgrade();
        let pop_inactive: Vec<(Runner, SharedString, bool)> = inactive_cards
            .iter()
            .map(|c| {
                (
                    c.runner,
                    SharedString::from(c.runner.store_name()),
                    self.selected == Some(SourceSelection::Store(c.runner)),
                )
            })
            .collect();
        let pop_importers: Vec<(ExternalLauncher, bool)> = undetected_importers
            .iter()
            .map(|&l| (l, self.selected == Some(SourceSelection::Importer(l))))
            .collect();
        let trigger_label = t_args(
            "manage.accounts.rail.hidden_toggle",
            &[("count", &hidden_count.to_string())],
        );
        let trigger_icon = if open {
            IconName::ChevronDown
        } else {
            IconName::ChevronUp
        };
        div()
            .w_full()
            .border_t_1()
            .border_color(hairline)
            .p_1p5()
            .child(
                Popover::new("stores-hidden-popover")
                    .anchor(gpui_kit::Anchor::BottomLeft)
                    .appearance(false)
                    .open(open)
                    .on_open_change(cx.listener(|this, next: &bool, _, cx| {
                        if this.hidden_open != *next {
                            this.hidden_open = *next;
                            cx.notify();
                        }
                    }))
                    .trigger(
                        Button::new("stores-hidden-toggle")
                            .debug_selector(|| "stores-hidden-toggle".into())
                            .ghost()
                            .small()
                            .rounded_full()
                            .w_full()
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_medium()
                                            .text_color(muted)
                                            .truncate()
                                            .child(trigger_label),
                                    )
                                    .child(Icon::new(trigger_icon).xsmall().text_color(muted)),
                            ),
                    )
                    .content(move |_, window, cx| {
                        let theme = cx.theme();
                        let pop_muted = theme.muted_foreground;
                        let pop_fg = theme.foreground;
                        let pop_accent = theme.primary;
                        let pop_active_fg = legible(
                            pop_accent,
                            &[theme.popover, theme.secondary],
                            TEXT_CONTRAST,
                            cx,
                        );
                        let pop_active_icon = legible(
                            pop_accent,
                            &[theme.popover, theme.secondary],
                            ICON_CONTRAST,
                            cx,
                        );
                        let pop_hover = hover_wash(cx);
                        let pop_hairline = hairline_color(cx);
                        let rem = window.rem_size();
                        let max_h = (irori_ui::style::visible_size(window).height - rem * 8.)
                            .min(rem * 24.)
                            .max(rem * 10.);
                        let has_inactive = !pop_inactive.is_empty() || romm_inactive;
                        let has_both = has_inactive && !pop_importers.is_empty();
                        let build_row =
                            |id: String,
                             icon: Icon,
                             label: SharedString,
                             selected: bool,
                             selection: SourceSelection| {
                                let view = view.clone();
                                let active_bg = pop_accent.opacity(0.16);
                                let active_border = pop_accent.opacity(0.55);
                                let active_hover = pop_accent.opacity(0.22);
                                h_flex()
                                    .id(ElementId::Name(id.clone().into()))
                                    .debug_selector(move || id.clone())
                                    .keyboard_focusable(cx)
                                    .w_full()
                                    .items_center()
                                    .gap_2()
                                    .px_2p5()
                                    .py_1p5()
                                    .rounded_full()
                                    .border_1()
                                    .cursor_pointer()
                                    .when(selected, |r| {
                                        r.bg(active_bg)
                                            .border_color(active_border)
                                            .hover(move |s| s.bg(active_hover))
                                    })
                                    .when(!selected, |r| {
                                        r.bg(gpui_kit::transparent_black())
                                            .border_color(gpui_kit::transparent_black())
                                            .hover(move |s| s.bg(pop_hover).text_color(pop_fg))
                                    })
                                    .on_click(move |_, _, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            this.select_source(selection, cx);
                                        });
                                    })
                                    .child(
                                        div()
                                            .size(rems(1.45))
                                            .rounded_full()
                                            .bg(if selected {
                                                pop_accent.opacity(0.18)
                                            } else {
                                                theme.muted.opacity(0.55)
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .flex_shrink_0()
                                            .child(icon.xsmall().text_color(if selected {
                                                pop_active_icon
                                            } else {
                                                pop_muted
                                            })),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_xs()
                                            .when(selected, |d| d.font_semibold())
                                            .when(!selected, |d| d.font_medium())
                                            .text_color(if selected {
                                                pop_active_fg
                                            } else {
                                                pop_muted
                                            })
                                            .truncate()
                                            .child(label),
                                    )
                            };
                        let mut store_rows: Vec<_> = pop_inactive
                            .iter()
                            .map(|(runner, name, selected)| {
                                build_row(
                                    format!("account-{}", runner.id()),
                                    store_icon(*runner),
                                    name.clone(),
                                    *selected,
                                    SourceSelection::Store(*runner),
                                )
                            })
                            .collect();
                        if romm_inactive {
                            store_rows.push(build_row(
                                "account-romm".to_string(),
                                StoreLogo::Romm.icon(),
                                t("manage.romm.name"),
                                romm_selected,
                                SourceSelection::Romm,
                            ));
                        }
                        let importer_rows: Vec<_> = pop_importers
                            .iter()
                            .map(|(launcher, selected)| {
                                build_row(
                                    format!("importer-rail-{}", launcher.id()),
                                    launcher.icon(),
                                    launcher.short_name().into(),
                                    *selected,
                                    SourceSelection::Importer(*launcher),
                                )
                            })
                            .collect();
                        popover_frame(
                            max_h_scroll(
                                "stores-hidden-popover-scroll",
                                max_h,
                                v_flex()
                                    .w_full()
                                    .gap_1()
                                    .when(has_inactive, |col| {
                                        col.child(
                                            div()
                                                .px_2()
                                                .pt_0p5()
                                                .pb_0p5()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(pop_muted)
                                                .child(t("manage.accounts.section.inactive")),
                                        )
                                        .children(store_rows)
                                    })
                                    .when(has_both, |col| {
                                        col.child(
                                            div()
                                                .my_1()
                                                .h(gpui_kit::px(1.))
                                                .w_full()
                                                .bg(pop_hairline),
                                        )
                                    })
                                    .when(!pop_importers.is_empty(), |col| {
                                        col.child(
                                            div()
                                                .debug_selector(|| {
                                                    "stores-undetected-importers-heading".into()
                                                })
                                                .px_2()
                                                .pt_0p5()
                                                .pb_0p5()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(pop_muted)
                                                .child(t(
                                                    "manage.accounts.section.importers_undetected",
                                                )),
                                        )
                                        .children(importer_rows)
                                    }),
                            )
                            .w(rems(RAIL_WIDTH_REM - 1.5)),
                            cx,
                        )
                    }),
            )
            .into_any_element()
    }
}
