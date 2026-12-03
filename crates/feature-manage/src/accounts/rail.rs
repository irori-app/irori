//! Left-hand navigation rail renderers for Stores Hub.

use super::*;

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

    pub(super) fn render_store_rail_row(
        &self,
        card_data: &StoreCard,
        primary_store: Option<Runner>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let runner = card_data.runner;
        let section = classify_card(card_data);
        let is_selected = self.selected == Some(SourceSelection::Store(runner));
        let is_primary = primary_store == Some(runner) && section == AccountSection::Connected;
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
            .when(is_primary, |row| {
                row.child(
                    div()
                        .debug_selector(move || format!("rail-primary-star-{}", runner.id()))
                        .flex_shrink_0()
                        .child(Icon::new(IconName::Star).xsmall().text_color(accent)),
                )
            })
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
            })
            .into_any_element()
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
