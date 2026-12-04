//! Right-hand Obsidian Studio detail canvas for the Stores Hub:
//! atmospheric brand hero banner, 1-click primary store star (issue #484),
//! multi-account management (issue #479), per-store install/data folders,
//! Steam unified sources, and external launcher auto-sync controls.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::Runner;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use crate::common::{PILL, backend_op, card, info_tip, plain_tooltip};
use crate::login::{open_account_login_dialog, open_login_dialog};
use crate::stores::website_url_and_blurb;

use super::AccountsView;
use super::importers::ExternalLauncher;
use super::model::*;

impl AccountsView {
    /// Render the right-hand detail canvas for the selected store.
    pub(super) fn render_store_detail(
        &self,
        card_data: &StoreCard,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let runner = card_data.runner;
        let section = classify_card(card_data);
        let is_connected = section == AccountSection::Connected;
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let hairline = irori_ui::surface::hairline_color(cx);
        let accent = store_accent(runner, cx);
        let app = models(cx).settings.read(cx).app.clone();
        let is_primary = app.ui.primary_store == Some(runner);

        #[cfg(target_os = "linux")]
        let xbox_live_expired = runner == Runner::Xbox && self.xbox_live.expired.is_some();
        #[cfg(not(target_os = "linux"))]
        let xbox_live_expired = false;

        let any_expired = card_data.expired.is_some()
            || card_data.accounts.iter().any(|a| a.expired.is_some())
            || xbox_live_expired;
        let account_signed_in = card_data.accounts.iter().any(|a| a.signed_in);
        let steam_local_found = card_data.local && card_data.user.is_some();

        let state_pill = if card_data.disabled {
            status_pill(t("manage.accounts.state.turned_off"), StatusTone::Muted, cx)
        } else if any_expired {
            status_pill(t("manage.accounts.state.expired"), StatusTone::Warning, cx)
        } else if account_signed_in || card_data.xbox_live_connected {
            status_pill(
                t("manage.accounts.state.signed_in"),
                StatusTone::Connected,
                cx,
            )
        } else if steam_local_found {
            status_pill(t("manage.accounts.state.local"), StatusTone::Local, cx)
        } else if card_data.local && card_data.steam_local {
            status_pill(t("manage.accounts.state.not_found"), StatusTone::Muted, cx)
        } else {
            status_pill(
                t("manage.accounts.state.disconnected"),
                StatusTone::Muted,
                cx,
            )
        };

        let steam_connected = runner == Runner::Steam
            && (steam_local_found
                || account_signed_in
                || card_data
                    .steam_client
                    .as_ref()
                    .is_some_and(|c| c.steam_found && c.read_at.is_some()));

        let blurb = website_url_and_blurb(runner)
            .map(|(_, b)| b)
            .unwrap_or_else(|| t("manage.accounts.steam_available_hint"));

        // Issue #484: 1-click Primary Store star on connected stores (excluding Sideload/Emulation).
        let primary_star = (is_connected && supports_primary_store(runner)).then(|| {
            let star_id = format!("primary-store-{}", runner.id());
            let tip = if is_primary {
                t("manage.accounts.primary_store.tooltip_active")
            } else {
                t("manage.accounts.primary_store.tooltip")
            };
            let label = if is_primary {
                t("manage.accounts.primary_store.active")
            } else {
                t("manage.accounts.primary_store.set")
            };
            div()
                .id(ElementId::Name(format!("{star_id}-tip").into()))
                .tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
                .child(
                    Button::new(ElementId::Name(star_id.clone().into()))
                        .debug_selector(move || star_id.clone())
                        .small()
                        .rounded(PILL)
                        .when(is_primary, |b| b.primary())
                        .when(!is_primary, |b| b.outline())
                        .icon(IconName::Star)
                        .label(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_primary_store(runner, cx);
                        })),
                )
                .into_any_element()
        });

        let open_store = render_storefront_buttons(runner, StorefrontStyle::Full, cx);

        let disconnecting = self.disconnecting.contains(&runner) || self.disconnecting_all;
        let primary_cta: AnyElement = if card_data.disabled {
            Button::new(ElementId::Name(format!("enable-{}", runner.id()).into()))
                .small()
                .primary()
                .rounded(PILL)
                .label(t("manage.accounts.turn_on"))
                .on_click(move |_, _, cx| {
                    backend_op(cx, move |b| {
                        b.settings
                            .update_app(|s| set_store_enabled(s, runner, true))
                    })
                })
                .into_any_element()
        } else if is_connected {
            let disconnect_id = format!("disconnect-{}", runner.id());
            Button::new(ElementId::Name(disconnect_id.clone().into()))
                .debug_selector(move || disconnect_id.clone())
                .small()
                .ghost()
                .rounded(PILL)
                .icon(IconName::Unlink)
                .label(t("manage.accounts.disconnect"))
                .loading(disconnecting)
                .disabled(disconnecting)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.confirm_disconnect(runner, window, cx)
                }))
                .into_any_element()
        } else if runner == Runner::Steam {
            Button::new("connect-steam")
                .debug_selector(|| "connect-steam".into())
                .small()
                .primary()
                .rounded(PILL)
                .icon(IconName::LogIn)
                .label(t("manage.accounts.connect"))
                .on_click(|_, window, cx| connect_steam_one_click(window, cx))
                .into_any_element()
        } else {
            let remembered_slot: Option<String> = (card_data.accounts.len() == 1
                && !card_data.accounts[0].signed_in)
                .then(|| card_data.accounts[0].slot.clone());
            Button::new("login")
                .small()
                .primary()
                .rounded(PILL)
                .icon(IconName::LogIn)
                .label(t("manage.accounts.connect"))
                .disabled(!self.online)
                .on_click(move |_, window, cx| {
                    if let Some(slot) = remembered_slot.clone() {
                        open_account_login_dialog(runner, Some(slot), window, cx);
                    } else {
                        open_login_dialog(runner, window, cx);
                    }
                })
                .into_any_element()
        };

        let turn_off = (!card_data.disabled)
            .then(|| Self::turn_off_button(runner))
            .flatten();

        // KPI mini-strip inside the hero banner for connected stores.
        let kpi_strip = is_connected.then(|| {
            let accounts_count = card_data.accounts.iter().filter(|a| a.signed_in).count();
            h_flex()
                .flex_wrap()
                .gap_3()
                .pt_3()
                .mt_1()
                .border_t_1()
                .border_color(hairline)
                .child(kpi_pill(
                    t("manage.accounts.kpi.games"),
                    card_data.games.to_string(),
                    cx,
                ))
                .when(!runner.is_read_only(), |row| {
                    row.child(kpi_pill(
                        t("manage.accounts.kpi.installed"),
                        card_data.installed.to_string(),
                        cx,
                    ))
                })
                .when(accounts_count > 0, |row| {
                    row.child(kpi_pill(
                        t("manage.accounts.kpi.accounts"),
                        accounts_count.to_string(),
                        cx,
                    ))
                })
        });

        let hero = div()
            .id(ElementId::Name(
                format!("store-detail-hero-{}", runner.id()).into(),
            ))
            .debug_selector(move || format!("store-detail-{}", runner.id()))
            .relative()
            .overflow_hidden()
            .w_full()
            .rounded(rems(1.0))
            .border_1()
            .border_color(if is_connected {
                accent.opacity(0.28)
            } else {
                hairline
            })
            .bg(theme.group_box)
            .shadow(irori_ui::surface::elevation_shadow(cx))
            .p_5()
            // Subtle top brand wash accent bar
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(rems(0.2))
                    .bg(if is_connected {
                        accent.opacity(0.55)
                    } else {
                        hairline
                    }),
            )
            // Oversized low-opacity watermark SVG on the right
            .child(
                div()
                    .absolute()
                    .right(rems(-1.2))
                    .top(rems(-1.5))
                    .text_color(accent.opacity(0.055))
                    .child(store_icon(runner).size(rems(9.5))),
            )
            .child(
                v_flex()
                    .relative()
                    .gap_3()
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w(rems(16.))
                                    .items_center()
                                    .gap_3p5()
                                    .child(
                                        div()
                                            .w(rems(3.5))
                                            .h(rems(3.5))
                                            .rounded(rems(0.85))
                                            .bg(if is_connected {
                                                accent.opacity(0.14)
                                            } else {
                                                theme.background
                                            })
                                            .border_1()
                                            .border_color(if is_connected {
                                                accent.opacity(0.32)
                                            } else {
                                                hairline
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .flex_shrink_0()
                                            .child(store_icon(runner).size(rems(1.75)).text_color(
                                                if is_connected {
                                                    theme.foreground
                                                } else {
                                                    muted
                                                },
                                            )),
                                    )
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_1()
                                            .child(
                                                h_flex()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(
                                                        div()
                                                            .text_xl()
                                                            .font_bold()
                                                            .truncate()
                                                            .child(runner.store_name()),
                                                    )
                                                    .child(
                                                        div()
                                                            .when(steam_connected, |d| {
                                                                d.debug_selector(|| {
                                                                    "store-connected-steam".into()
                                                                })
                                                            })
                                                            .child(state_pill),
                                                    ),
                                            )
                                            .child(div().text_sm().text_color(muted).child(blurb)),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .flex_shrink_0()
                                    .children(primary_star)
                                    .children(open_store)
                                    .child(primary_cta)
                                    .children(turn_off),
                            ),
                    )
                    .children(kpi_strip),
            );

        let psn_notice = (runner == Runner::Psn).then(|| {
            Alert::info("psn-unofficial-api-notice", t("manage.accounts.psn_notice"))
                .into_any_element()
        });

        if card_data.disabled {
            return v_flex()
                .w_full()
                .gap_4()
                .child(hero)
                .children(psn_notice)
                .child(
                    card(cx)
                        .p_4()
                        .child(div().text_sm().text_color(muted).child(t_args(
                            "manage.accounts.turned_off",
                            &[("store", runner.store_name())],
                        ))),
                )
                .into_any_element();
        }

        if runner == Runner::Steam {
            return v_flex()
                .w_full()
                .gap_4()
                .child(hero)
                .child(self.render_steam_detail_body(card_data, &app, cx))
                .into_any_element();
        }

        if runner.is_read_only() {
            let accounts_card = self.render_accounts_panel(card_data, &app, cx);
            return v_flex()
                .w_full()
                .gap_4()
                .child(hero)
                .children(psn_notice)
                .child(accounts_card)
                .into_any_element();
        }

        // Non-Steam stores: paired Accounts card + Install folder card, plus
        // any store-specific settings/tools cards below.
        let accounts_card = self.render_accounts_panel(card_data, &app, cx);
        let folder_card = self.render_install_folder_card(runner, &app, cx);
        let store_extras = self.render_store_extras(runner, &app, cx);

        v_flex()
            .w_full()
            .gap_4()
            .child(hero)
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_start()
                    .gap_4()
                    .child(div().flex_1().min_w(rems(20.)).child(accounts_card))
                    .child(div().flex_1().min_w(rems(17.)).child(folder_card)),
            )
            .children(store_extras)
            .into_any_element()
    }

    fn render_accounts_panel(
        &self,
        card_data: &StoreCard,
        app: &irori_core::AppSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let runner = card_data.runner;
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let warning = theme.warning;
        let several = card_data.accounts.len() > 1;
        let explicit_default = app
            .store_default_accounts
            .get(runner.id())
            .map(String::as_str);
        let first_signed_in = card_data
            .accounts
            .iter()
            .find(|a| a.signed_in)
            .map(|a| a.account_id.as_str());
        let effective_default = explicit_default.or(first_signed_in);

        let multi_summary = (card_data.accounts.len() > 1).then(|| {
            let accounts_label = t_args(
                "manage.accounts.accounts_count_other",
                &[("count", &card_data.accounts.len().to_string())],
            );
            let total_games: usize = card_data.accounts.iter().map(|a| a.games).sum();
            let games_label = match total_games {
                1 => t("manage.accounts.games_one"),
                n => t_args("manage.accounts.games_other", &[("count", &n.to_string())]),
            };
            div()
                .text_xs()
                .text_color(muted)
                .child(t_args(
                    "manage.accounts.accounts_summary",
                    &[("accounts", &accounts_label), ("games", &games_label)],
                ))
                .into_any_element()
        });

        let disconnected_installed: usize = card_data
            .accounts
            .iter()
            .filter(|a| !a.signed_in)
            .map(|a| a.installed)
            .sum();

        let body: AnyElement = if !card_data.accounts.is_empty() {
            v_flex()
                .gap_2()
                .children(card_data.accounts.iter().map(|account| {
                    let is_default = effective_default == Some(account.account_id.as_str());
                    self.render_account(runner, account, several, is_default, None, cx)
                }))
                .children(multi_summary)
                .into_any_element()
        } else if let Some(reason) = &card_data.expired {
            v_flex()
                .gap_1p5()
                .p_3()
                .rounded(theme.radius)
                .bg(theme.background)
                .border_1()
                .border_color(warning)
                .child(
                    h_flex()
                        .gap_2()
                        .items_start()
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .small()
                                .text_color(warning),
                        )
                        .child(div().flex_1().min_w_0().text_sm().child(t_args(
                            "manage.accounts.expired_hint",
                            &[("store", runner.store_name())],
                        ))),
                )
                .when(!reason.is_empty(), |col| {
                    col.child(div().text_xs().text_color(muted).child(reason.clone()))
                })
                .into_any_element()
        } else if runner == Runner::Xbox && cfg!(target_os = "linux") {
            let connect_btn = Button::new("xbox-store-connect")
                .small()
                .outline()
                .rounded(PILL)
                .icon(IconName::LogIn)
                .label(t("manage.accounts.connect"))
                .disabled(!self.online)
                .on_click(move |_, window, cx| open_login_dialog(runner, window, cx));
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .px_3()
                .py_2p5()
                .rounded(theme.radius)
                .bg(theme.background)
                .border_1()
                .border_color(irori_ui::surface::hairline_color(cx))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .child(t("manage.accounts.xbox_store_title")),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(t("manage.stores.blurb.xbox")),
                        ),
                )
                .child(connect_btn)
                .into_any_element()
        } else {
            let connect_btn = Button::new("panel-login")
                .small()
                .outline()
                .rounded(PILL)
                .icon(IconName::LogIn)
                .label(t("manage.accounts.connect"))
                .disabled(!self.online)
                .on_click(move |_, window, cx| open_login_dialog(runner, window, cx));
            let prompt = match disconnected_installed {
                1 => t("manage.accounts.disconnected_installed_one"),
                n if n > 1 => t_args(
                    "manage.accounts.disconnected_installed_other",
                    &[("count", &n.to_string())],
                ),
                _ => t("manage.accounts.available_hint"),
            };
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .px_3()
                .py_3()
                .rounded(theme.radius)
                .bg(theme.background)
                .border_1()
                .border_color(irori_ui::surface::hairline_color(cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(muted)
                        .child(prompt),
                )
                .child(connect_btn)
                .into_any_element()
        };

        let add_account_btn = (card_data.can_add && card_data.accounts.iter().any(|a| a.signed_in))
            .then(|| {
                Button::new("add-account")
                    .debug_selector(|| "add-account".into())
                    .small()
                    .outline()
                    .rounded(PILL)
                    .icon(IconName::Plus)
                    .label(t("manage.accounts.add_account"))
                    .disabled(!self.online)
                    .on_click(move |_, window, cx| {
                        open_account_login_dialog(runner, None, window, cx)
                    })
            });

        #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
        let mut panel = card(cx)
            .p_4()
            .gap_3()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(t("manage.accounts.section.accounts")),
                    )
                    .children(add_account_btn),
            )
            .child(body);

        #[cfg(target_os = "linux")]
        if runner == Runner::Xbox {
            if let Some(live_row) = self.render_xbox_live_row(cx) {
                panel = panel.child(live_row);
            }
            if classify_card(card_data) == AccountSection::Connected {
                panel = panel.child(self.render_xbox_market_row(cx));
            }
        }

        panel.into_any_element()
    }

    fn render_install_folder_card(
        &self,
        runner: Runner,
        app: &irori_core::AppSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let folder = PathBuf::from(app.install_folder(runner));
        let is_custom = app.has_custom_install_folder(runner);
        let display_path = shorten_home_path(&folder);
        let subtitle = if is_custom {
            t_args(
                "manage.accounts.folder.custom_source",
                &[("store", runner.store_name())],
            )
        } else {
            t("manage.accounts.folder.default_source")
        };

        let folder_for_open = folder.clone();
        card(cx)
            .id(ElementId::Name(
                format!("store-install-folder-{}", runner.id()).into(),
            ))
            .debug_selector(move || format!("store-install-folder-{}", runner.id()))
            .p_4()
            .gap_3()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(t("manage.accounts.folder.install_title")),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Button::new(ElementId::Name(
                                    format!("folder-open-{}", runner.id()).into(),
                                ))
                                .small()
                                .outline()
                                .rounded(PILL)
                                .icon(IconName::FolderOpen)
                                .label(t("manage.accounts.folder.open"))
                                .on_click(move |_, _, cx| cx.reveal_path(&folder_for_open)),
                            )
                            .child(
                                Button::new(ElementId::Name(
                                    format!("folder-change-{}", runner.id()).into(),
                                ))
                                .small()
                                .outline()
                                .rounded(PILL)
                                .label(t("manage.accounts.folder.change"))
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.pick_install_folder(runner, window, cx);
                                    },
                                )),
                            )
                            .when(is_custom, |row| {
                                row.child(
                                    Button::new(ElementId::Name(
                                        format!("folder-reset-{}", runner.id()).into(),
                                    ))
                                    .small()
                                    .ghost()
                                    .rounded(PILL)
                                    .label(t("manage.accounts.folder.reset"))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.reset_install_folder(runner, cx);
                                        },
                                    )),
                                )
                            }),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2p5()
                    .px_3()
                    .py_2p5()
                    .rounded(theme.radius)
                    .bg(theme.background)
                    .border_1()
                    .border_color(irori_ui::surface::hairline_color(cx))
                    .child(
                        Icon::new(IconName::FolderOpen)
                            .small()
                            .text_color(muted)
                            .flex_shrink_0(),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(div().text_sm().font_medium().truncate().child(display_path))
                            .child(div().text_xs().text_color(muted).child(subtitle)),
                    ),
            )
            .into_any_element()
    }
}

mod extras;
mod importer;
mod steam;

fn kpi_pill(label: SharedString, value: String, cx: &gpui_kit::App) -> gpui_kit::Div {
    let theme = cx.theme();
    h_flex()
        .items_center()
        .gap_2()
        .px_3()
        .py_1()
        .rounded_full()
        .bg(theme.background)
        .border_1()
        .border_color(irori_ui::surface::hairline_color(cx))
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label),
        )
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(theme.foreground)
                .child(value),
        )
}
