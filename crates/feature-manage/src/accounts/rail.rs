//! Left-hand navigation rail renderers for Stores Hub.

use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, Sizable as _, Size};
use irori_ui::components::{CapsuleBtn, Pill, PillTone, pill_div};
use irori_ui::style::{ICON_CONTRAST, legible, max_h_scroll};
use irori_ui::surface::{elevation_shadow, hairline_color, hairline_strong, popover_frame};
use irori_ui::theme::UiColors;

use super::model::{store_display_name, store_icon_for};
use super::widgets::{RailRowProps, rail_row};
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
            .child(
                store_icon_for(&self.runner, cx)
                    .small()
                    .text_color(theme.foreground),
            )
            .child(self.name.clone())
    }
}

/// Hide uninstalled `LauncherKind::BattleNet` from "Other launchers" so new
/// users don't see Battle.net twice now that the native store lives in "Add a
/// store", while keeping it visible when installed, hosting games, or active.
pub(super) fn show_wine_launcher_in_rail(
    status: &irori_ui::store_ports::launchers::LauncherStatus,
    selected: Option<&SourceSelection>,
) -> bool {
    if status.launcher == irori_ui::store_ports::launchers::LauncherKind::BattleNet {
        status.installed
            || status.games > 0
            || selected == Some(&SourceSelection::WineLauncher(status.launcher))
    } else {
        true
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
                    .text_color(cx.theme().muted_foreground)
                    .child(t("manage.accounts.section.connected")),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .when(can_reorder && has_custom, |row| {
                        row.child(CapsuleBtn {
                            debug_id: Some("stores-priority-reset".into()),
                            size: Size::Small,
                            icon: Some(IconName::RotateCcw),
                            tooltip: Some(t("manage.accounts.priority.reset_tip")),
                            on_click: Some(Box::new(cx.listener(|this, _, _, cx| {
                                this.reset_store_priority(cx);
                            }))),
                            ..CapsuleBtn::ghost(
                                "stores-priority-reset",
                                t("manage.accounts.priority.reset"),
                            )
                        })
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
        let runner = card_data.runner.clone();
        let is_selected = self.selected == Some(SourceSelection::Store(runner.clone()));
        let is_connected = classify_card(card_data) == AccountSection::Connected;
        let has_expired =
            card_data.expired.is_some() || card_data.accounts.iter().any(|a| a.expired.is_some());
        let c = UiColors::of(cx);

        let dot = if has_expired {
            Some(c.warning)
        } else if is_connected {
            if card_data.accounts.iter().any(|a| a.signed_in)
                || (!card_data.local && card_data.user.is_some())
                || card_data.xbox_live_connected
            {
                Some(c.success)
            } else {
                Some(c.info)
            }
        } else {
            None
        };

        let display_name = store_display_name(&runner, cx);
        let row = rail_row(
            RailRowProps {
                id: format!("account-{}", runner.id()).into(),
                icon: store_icon_for(&runner, cx),
                halo_tone: (is_connected || is_selected)
                    .then(|| model::store_accent(runner.clone(), cx)),
                label: display_name.clone(),
                selected: is_selected,
                active: is_connected,
                muted_label: card_data.disabled,
                leading: reorder.map(|_| {
                    Icon::new(IconName::GripVertical)
                        .xsmall()
                        .flex_shrink_0()
                        .text_color(c.muted.opacity(0.6))
                        .into_any_element()
                }),
                dot,
                count: is_connected.then_some(card_data.games),
                trailing: (runner == Runner::BattleNet && !is_connected).then(|| {
                    pill_div(
                        t("manage.accounts.badge.experimental"),
                        PillTone::Warning,
                        None,
                        false,
                        cx,
                    )
                    .debug_selector(|| "account-rail-experimental-battlenet".into())
                    .into_any_element()
                }),
                on_click: {
                    let click_runner = runner.clone();
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.select_source(SourceSelection::Store(click_runner.clone()), cx);
                    }))
                },
            },
            cx,
        );

        let Some(ctx) = reorder else {
            return row.into_any_element();
        };

        let dragged = DraggedStore {
            runner: runner.clone(),
            name: display_name,
        };
        let view = cx.entity().downgrade();
        let drop_runner = runner.clone();
        row.on_drag(dragged, |d, _, _, cx| cx.new(|_| d.clone()))
            .drag_over::<DraggedStore>(|style, _, _, cx| style.bg(cx.theme().drop_target))
            .on_drop(cx.listener(move |this, d: &DraggedStore, _, cx| {
                this.drop_connected_store(d.runner.clone(), drop_runner.clone(), cx);
            }))
            .context_menu(move |mut menu, _, cx| {
                let theme = cx.theme();
                let info_c = legible(theme.info, &[theme.popover], ICON_CONTRAST, cx);
                let primary_c = legible(theme.primary, &[theme.popover], ICON_CONTRAST, cx);
                let warn_c = legible(theme.warning, &[theme.popover], ICON_CONTRAST, cx);
                if ctx.index > 0 {
                    let v = view.clone();
                    let r = runner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(t("manage.accounts.priority.move_up"))
                            .icon(Icon::new(IconName::ChevronUp).text_color(info_c))
                            .on_click(move |_, _, cx| {
                                let _ = v.update(cx, |this, cx| {
                                    this.shift_connected_store(r.clone(), -1, cx);
                                });
                            }),
                    );
                }
                if ctx.index + 1 < ctx.total {
                    let v = view.clone();
                    let r = runner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(t("manage.accounts.priority.move_down"))
                            .icon(Icon::new(IconName::ChevronDown).text_color(info_c))
                            .on_click(move |_, _, cx| {
                                let _ = v.update(cx, |this, cx| {
                                    this.shift_connected_store(r.clone(), 1, cx);
                                });
                            }),
                    );
                }
                if ctx.index > 0 {
                    let v = view.clone();
                    let r = runner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(t("manage.accounts.priority.move_top"))
                            .icon(Icon::new(IconName::ArrowUp).text_color(primary_c))
                            .on_click(move |_, _, cx| {
                                let _ = v.update(cx, |this, cx| {
                                    this.move_connected_store_to_top(r.clone(), cx);
                                });
                            }),
                    );
                }
                if ctx.has_custom {
                    let v = view.clone();
                    menu = menu.separator().item(
                        PopupMenuItem::new(t("manage.accounts.priority.reset"))
                            .icon(Icon::new(IconName::RotateCcw).text_color(warn_c))
                            .on_click(move |_, _, cx| {
                                let _ = v.update(cx, |this, cx| {
                                    this.reset_store_priority(cx);
                                });
                            }),
                    );
                }
                menu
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
        let accent = cx.theme().primary;
        rail_row(
            RailRowProps {
                id: format!("importer-rail-{}", launcher.id()).into(),
                icon: launcher.icon(),
                halo_tone: (detected || is_selected).then_some(accent),
                label: launcher.short_name().into(),
                selected: is_selected,
                active: detected,
                muted_label: !detected,
                leading: None,
                dot: None,
                count: None,
                trailing: (detected && auto_sync).then(|| {
                    Pill::tonal(t("manage.accounts.rail.auto_badge"), PillTone::Success)
                        .into_any_element()
                }),
                on_click: Box::new(cx.listener(move |this, _, _, cx| {
                    this.select_source(SourceSelection::Importer(launcher), cx);
                })),
            },
            cx,
        )
        .into_any_element()
    }

    pub(super) fn render_wine_launcher_rail_row(
        &self,
        status: &irori_ui::store_ports::launchers::LauncherStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = status.launcher;
        let is_selected = self.selected == Some(SourceSelection::WineLauncher(kind));
        let c = UiColors::of(cx);
        let icon = StoreLogo::of_launcher(kind.id())
            .map(StoreLogo::icon)
            .unwrap_or_else(|| Icon::new(IconName::Rocket));
        rail_row(
            RailRowProps {
                id: format!("wine-launcher-rail-{}", kind.id()).into(),
                icon,
                halo_tone: (status.installed || is_selected).then_some(c.primary),
                label: kind.display_name().into(),
                selected: is_selected,
                active: status.installed,
                muted_label: !status.installed,
                leading: None,
                dot: status.installed.then_some(c.success),
                count: Some(status.games),
                trailing: None,
                on_click: Box::new(cx.listener(move |this, _, _, cx| {
                    this.select_source(SourceSelection::WineLauncher(kind), cx);
                })),
            },
            cx,
        )
        .into_any_element()
    }

    pub(super) fn render_xbox_app_rail_row(
        &self,
        status: irori_ui::store_ports::launchers::XboxStatus,
        account: &irori_ui::store_ports::launchers::XboxAccountStatus,
        third_party_enabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_selected = self.selected == Some(SourceSelection::XboxApp);
        let c = UiColors::of(cx);
        let active = (third_party_enabled && (status.games > 0 || status.app_installed))
            || account.gamertag.is_some();
        let dot = if account.expired.is_some() {
            Some(c.warning)
        } else if active {
            Some(c.success)
        } else {
            None
        };
        let count = (third_party_enabled && status.games > 0).then_some(status.games);
        rail_row(
            RailRowProps {
                id: "launcher-rail-xbox".into(),
                icon: store_icon(&Runner::Xbox),
                halo_tone: (active || is_selected).then_some(c.success),
                label: irori_ui::store_ports::launchers::XBOX_APP.into(),
                selected: is_selected,
                active,
                muted_label: !active && !status.app_installed,
                leading: None,
                dot,
                count,
                trailing: None,
                on_click: Box::new(cx.listener(|this, _, _, cx| {
                    this.select_source(SourceSelection::XboxApp, cx);
                })),
            },
            cx,
        )
        .into_any_element()
    }

    pub(super) fn render_launchers_rail_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let wine_statuses: Vec<irori_ui::store_ports::launchers::LauncherStatus> = self
            .launchers
            .as_ref()
            .map(|l| l.read(cx).statuses().to_vec())
            .unwrap_or_default();
        let mut rows: Vec<AnyElement> = wine_statuses
            .iter()
            .filter(|s| show_wine_launcher_in_rail(s, self.selected.as_ref()))
            .map(|s| self.render_wine_launcher_rail_row(s, cx))
            .collect();
        if !cfg!(target_os = "linux")
            && let Some((status, account, third_party_enabled)) =
                self.launchers.as_ref().and_then(|launchers| {
                    let third_party_enabled =
                        models(cx).settings.read(cx).app.third_party_launchers;
                    let section = launchers.read(cx);
                    section.xbox_status().map(|status| {
                        (
                            status,
                            section.xbox_account_status().clone(),
                            third_party_enabled,
                        )
                    })
                })
        {
            rows.push(self.render_xbox_app_rail_row(status, &account, third_party_enabled, cx));
        }
        rows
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
        let c = UiColors::of(cx);
        let view = cx.entity().downgrade();
        let pop_inactive: Vec<(Runner, SharedString, bool)> = inactive_cards
            .iter()
            .map(|c| {
                (
                    c.runner.clone(),
                    SharedString::from(c.runner.store_name().to_string()),
                    self.selected == Some(SourceSelection::Store(c.runner.clone())),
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
            .border_color(c.hairline)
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
                                            .text_color(c.muted)
                                            .truncate()
                                            .child(trigger_label),
                                    )
                                    .child(Icon::new(trigger_icon).xsmall().text_color(c.muted)),
                            ),
                    )
                    .content(move |_, window, cx| {
                        let pop_c = UiColors::of(cx);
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
                                rail_row(
                                    RailRowProps {
                                        id: id.into(),
                                        icon,
                                        halo_tone: selected.then_some(pop_c.primary),
                                        label,
                                        selected,
                                        active: false,
                                        muted_label: true,
                                        leading: None,
                                        dot: None,
                                        count: None,
                                        trailing: None,
                                        on_click: Box::new(move |_, _, cx| {
                                            let _ = view.update(cx, |this, cx| {
                                                this.select_source(selection.clone(), cx);
                                            });
                                        }),
                                    },
                                    cx,
                                )
                            };
                        let mut store_rows: Vec<_> = pop_inactive
                            .iter()
                            .map(|(runner, name, selected)| {
                                build_row(
                                    format!("account-{}", runner.id()),
                                    store_icon(runner),
                                    name.clone(),
                                    *selected,
                                    SourceSelection::Store(runner.clone()),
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
                        let heading = |text: SharedString| {
                            div()
                                .px_2()
                                .py_0p5()
                                .text_xs()
                                .font_semibold()
                                .text_color(pop_c.muted)
                                .child(text)
                        };
                        popover_frame(
                            max_h_scroll(
                                "stores-hidden-popover-scroll",
                                max_h,
                                v_flex()
                                    .w_full()
                                    .gap_1()
                                    .when(has_inactive, |col| {
                                        col.child(heading(t("manage.accounts.section.inactive")))
                                            .children(store_rows)
                                    })
                                    .when(has_both, |col| {
                                        col.child(
                                            div()
                                                .my_1()
                                                .h(gpui_kit::px(1.))
                                                .w_full()
                                                .bg(hairline_color(cx)),
                                        )
                                    })
                                    .when(!pop_importers.is_empty(), |col| {
                                        col.child(
                                            heading(t(
                                                "manage.accounts.section.importers_undetected",
                                            ))
                                            .debug_selector(|| {
                                                "stores-undetected-importers-heading".into()
                                            }),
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
