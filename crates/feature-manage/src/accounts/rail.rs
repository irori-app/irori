//! Left-hand navigation rail renderers for Stores Hub.

use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};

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
            .rounded(theme.radius)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .shadow_md()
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
            accent.opacity(0.12)
        } else {
            gpui_kit::transparent_black()
        };
        let row_hover = if is_selected {
            accent.opacity(0.16)
        } else {
            theme.muted.opacity(0.45)
        };
        let row_border = if is_selected {
            accent.opacity(0.32)
        } else {
            gpui_kit::transparent_black()
        };

        let id = format!("account-{}", runner.id());
        let row = h_flex()
            .id(ElementId::Name(id.clone().into()))
            .debug_selector(move || id.clone())
            .relative()
            .w_full()
            .items_center()
            .gap_2()
            .px_2p5()
            .py_2()
            .rounded(theme.radius)
            .bg(row_bg)
            .border_1()
            .border_color(row_border)
            .cursor_pointer()
            .hover(move |s| s.bg(row_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_source(SourceSelection::Store(runner), cx);
            }))
            .when(is_selected, |row| {
                row.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_1p5()
                        .bottom_1p5()
                        .w(rems(0.18))
                        .rounded_full()
                        .bg(accent),
                )
            })
            .when(reorder.is_some(), |row| {
                row.child(
                    Icon::new(IconName::GripVertical)
                        .xsmall()
                        .flex_shrink_0()
                        .text_color(muted.opacity(0.6)),
                )
            })
            .child(
                div()
                    .w_7()
                    .h_7()
                    .rounded(rems(0.45))
                    .bg(if is_connected {
                        accent.opacity(0.12)
                    } else {
                        theme.background
                    })
                    .border_1()
                    .border_color(if is_connected {
                        accent.opacity(0.24)
                    } else {
                        irori_ui::surface::hairline_color(cx)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .child(store_icon(runner).small().text_color(if is_connected {
                        theme.foreground
                    } else {
                        muted
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .when(is_selected || is_connected, |d| d.font_medium())
                    .text_color(if card_data.disabled {
                        muted
                    } else {
                        theme.foreground
                    })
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
                        .text_color(muted)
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
                .context_menu(move |mut menu, _, _| {
                    if ctx.index > 0 {
                        let up_view = view.clone();
                        menu = menu.item(
                            PopupMenuItem::new(t("manage.accounts.priority.move_up"))
                                .icon(IconName::ChevronUp)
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
                                .icon(IconName::ChevronDown)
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
                                .icon(IconName::ArrowUp)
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
                                .icon(IconName::RotateCcw)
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

        let row_bg = if is_selected {
            accent.opacity(0.12)
        } else {
            gpui_kit::transparent_black()
        };
        let row_hover = if is_selected {
            accent.opacity(0.16)
        } else {
            theme.muted.opacity(0.45)
        };
        let row_border = if is_selected {
            accent.opacity(0.32)
        } else {
            gpui_kit::transparent_black()
        };

        let id = format!("importer-rail-{}", launcher.id());
        h_flex()
            .id(ElementId::Name(id.clone().into()))
            .debug_selector(move || id.clone())
            .relative()
            .w_full()
            .items_center()
            .gap_2p5()
            .px_2p5()
            .py_2()
            .rounded(theme.radius)
            .bg(row_bg)
            .border_1()
            .border_color(row_border)
            .cursor_pointer()
            .hover(move |s| s.bg(row_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_source(SourceSelection::Importer(launcher), cx);
            }))
            .when(is_selected, |row| {
                row.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_1p5()
                        .bottom_1p5()
                        .w(rems(0.18))
                        .rounded_full()
                        .bg(accent),
                )
            })
            .child(
                div()
                    .w_7()
                    .h_7()
                    .rounded(rems(0.45))
                    .bg(if detected {
                        accent.opacity(0.10)
                    } else {
                        theme.background
                    })
                    .border_1()
                    .border_color(irori_ui::surface::hairline_color(cx))
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .child(launcher.icon().small().text_color(if detected {
                        theme.foreground
                    } else {
                        muted
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .when(is_selected || detected, |d| d.font_medium())
                    .text_color(if detected { theme.foreground } else { muted })
                    .truncate()
                    .child(launcher.short_name()),
            )
            .when(detected && auto_sync, |row| {
                row.child(
                    div()
                        .px_1p5()
                        .py_0p5()
                        .rounded_full()
                        .bg(theme.success.opacity(0.12))
                        .border_1()
                        .border_color(theme.success.opacity(0.24))
                        .text_xs()
                        .font_medium()
                        .text_color(theme.success)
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
            accent.opacity(0.12)
        } else {
            gpui_kit::transparent_black()
        };
        let row_hover = if is_selected {
            accent.opacity(0.16)
        } else {
            theme.muted.opacity(0.45)
        };
        let row_border = if is_selected {
            accent.opacity(0.32)
        } else {
            gpui_kit::transparent_black()
        };

        let icon = StoreLogo::of_launcher(kind.id())
            .map(StoreLogo::icon)
            .unwrap_or_else(|| Icon::new(IconName::Rocket));
        let id = format!("wine-launcher-rail-{}", kind.id());
        h_flex()
            .id(ElementId::Name(id.clone().into()))
            .debug_selector(move || id.clone())
            .relative()
            .w_full()
            .items_center()
            .gap_2p5()
            .px_2p5()
            .py_2()
            .rounded(theme.radius)
            .bg(row_bg)
            .border_1()
            .border_color(row_border)
            .cursor_pointer()
            .hover(move |s| s.bg(row_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_source(SourceSelection::WineLauncher(kind), cx);
            }))
            .when(is_selected, |row| {
                row.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_1p5()
                        .bottom_1p5()
                        .w(rems(0.18))
                        .rounded_full()
                        .bg(accent),
                )
            })
            .child(
                div()
                    .w_7()
                    .h_7()
                    .rounded(rems(0.45))
                    .bg(if status.installed {
                        accent.opacity(0.10)
                    } else {
                        theme.background
                    })
                    .border_1()
                    .border_color(irori_ui::surface::hairline_color(cx))
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .child(icon.small().text_color(if status.installed {
                        theme.foreground
                    } else {
                        muted
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .when(is_selected || status.installed, |d| d.font_medium())
                    .text_color(if status.installed {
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
                        .text_color(muted)
                        .flex_shrink_0()
                        .child(status.games.to_string()),
                )
            })
            .into_any_element()
    }
}
