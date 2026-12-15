//! Right-hand Obsidian Studio detail canvas for the Stores Hub:
//! atmospheric brand hero banner, multi-account management (issue #479),
//! per-store install/data folders, Steam unified sources, and external
//! launcher auto-sync controls.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::Runner;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, icon_halo};

use crate::common::{backend_op, card, info_tip, plain_tooltip};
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
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let runner = card_data.runner;
        let section = classify_card(card_data);
        let is_connected = section == AccountSection::Connected;
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let info_color = theme.info;
        let info_fg = legible(
            info_color,
            &[theme.background, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );
        let app = models(cx).settings.read(cx).app.clone();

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

        let open_store = render_storefront_buttons(runner, StorefrontStyle::Full, cx);

        let disconnecting = self.disconnecting.contains(&runner) || self.disconnecting_all;
        let primary_cta: AnyElement = if card_data.disabled {
            Button::new(ElementId::Name(format!("enable-{}", runner.id()).into()))
                .small()
                .primary()
                .rounded_full()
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
                .rounded_full()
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
                .rounded_full()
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
                .rounded_full()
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

        let has_full_steam_library = account_signed_in
            || card_data
                .steam_client
                .as_ref()
                .is_some_and(|c| c.read_at.is_some());
        let sync_action =
            (runner == Runner::Steam && is_connected && !card_data.disabled).then(|| {
                let syncing = self.syncing_steam_playtime
                    || self.refreshing.contains(&(runner, STORE_WIDE.to_string()))
                    || self.syncing_all;
                div()
                    .id("steam-sync-playtime-tip")
                    .tooltip(|window, cx| {
                        plain_tooltip(t("manage.steam.playtime_sync.tooltip"), window, cx)
                    })
                    .child(
                        Button::new("steam-sync-playtime")
                            .debug_selector(|| "steam-sync-playtime".into())
                            .small()
                            .outline()
                            .rounded_full()
                            .icon(IconName::Clock)
                            .label(t("manage.steam.playtime_sync.button"))
                            .loading(syncing)
                            .disabled(syncing)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.sync_steam_playtime(has_full_steam_library, window, cx)
                            })),
                    )
                    .into_any_element()
            });

        let priority_rank = is_connected.then(|| {
            let eff = app.ui.effective_store_priority();
            store_priority_rank(&eff, runner)
        });
        let hero = hero::render_store_hero(
            hero::StoreHeroProps {
                runner,
                is_connected,
                steam_connected,
                state_pill,
                blurb,
                sync_action,
                open_store,
                primary_cta,
                turn_off,
                games: card_data.games,
                installed: card_data.installed,
                accounts_count: card_data.accounts.len(),
                priority_rank,
            },
            cx,
        );

        let unofficial_api_notice = match runner {
            Runner::Psn => Some(("psn-unofficial-api-notice", t("manage.accounts.psn_notice"))),
            Runner::GameJolt => Some((
                "gamejolt-unofficial-api-notice",
                t("manage.accounts.gamejolt_notice"),
            )),
            _ => None,
        }
        .map(|(id, text)| {
            h_flex()
                .id(id)
                .w_full()
                .items_center()
                .gap_2p5()
                .px_3()
                .py_2()
                .rounded(theme.radius_lg)
                .bg(info_color.opacity(0.10))
                .border_1()
                .border_color(info_color.opacity(0.32))
                .child(icon_halo(IconName::Info, info_color, rems(1.5), cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(info_fg)
                        .child(text),
                )
                .into_any_element()
        });

        if card_data.disabled {
            return v_flex()
                .w_full()
                .gap_4()
                .child(hero)
                .children(unofficial_api_notice)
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
            let accounts_card = self.render_accounts_panel(card_data, &app, window, cx);
            return v_flex()
                .w_full()
                .gap_4()
                .child(hero)
                .children(unofficial_api_notice)
                .child(accounts_card)
                .into_any_element();
        }

        // Non-Steam stores: symmetrical 2x2 Bento grid when 4 cards exist (Epic),
        // or equal-height adaptive row for 2-3 cards (GOG, Amazon, Itch, etc.).
        let accounts_card = self.render_accounts_panel(card_data, &app, window, cx);
        let store_extras = self.render_store_extras(runner, &app, cx);
        let folder_card = self.render_install_folder_card(runner, &app, cx);

        let bento: AnyElement = if store_extras.len() == 2 {
            let mut extras = store_extras.into_iter();
            let first_extra = extras.next();
            let second_extra = extras.next();
            v_flex()
                .w_full()
                .gap_4()
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_stretch()
                        .gap_4()
                        .child(div().flex_1().min_w(rems(22.)).child(accounts_card))
                        .child(div().flex_1().min_w(rems(22.)).child(folder_card)),
                )
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_stretch()
                        .gap_4()
                        .children(first_extra.map(|el| div().flex_1().min_w(rems(22.)).child(el)))
                        .children(second_extra.map(|el| div().flex_1().min_w(rems(22.)).child(el))),
                )
                .into_any_element()
        } else {
            h_flex()
                .w_full()
                .flex_wrap()
                .items_stretch()
                .gap_4()
                .child(div().flex_1().min_w(rems(21.)).child(accounts_card))
                .children(
                    store_extras
                        .into_iter()
                        .map(|el| div().flex_1().min_w(rems(20.)).child(el)),
                )
                .child(div().flex_1().min_w(rems(20.)).child(folder_card))
                .into_any_element()
        };

        v_flex()
            .w_full()
            .gap_4()
            .child(hero)
            .children(unofficial_api_notice)
            .child(bento)
            .into_any_element()
    }

    fn render_accounts_panel(
        &self,
        card_data: &StoreCard,
        app: &irori_core::AppSettings,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(not(target_os = "linux"))]
        let _ = window;
        let runner = card_data.runner;
        let (muted, warning, radius, bg) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.warning,
                theme.radius,
                theme.background,
            )
        };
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
            let mut list = v_flex();
            for (idx, account) in card_data.accounts.iter().enumerate() {
                if idx > 0 {
                    list = list.child(irori_ui::surface::hairline(cx));
                }
                let is_default = effective_default == Some(account.account_id.as_str());
                list =
                    list.child(self.render_account(runner, account, several, is_default, None, cx));
            }
            list.when_some(multi_summary, |col, summary| {
                col.child(irori_ui::surface::hairline(cx))
                    .child(div().px_3p5().py_2().child(summary))
            })
            .into_any_element()
        } else if let Some(reason) = &card_data.expired {
            v_flex()
                .gap_1p5()
                .p_3()
                .rounded(radius)
                .bg(warning.opacity(0.08))
                .border_1()
                .border_color(warning.opacity(0.32))
                .child(
                    h_flex()
                        .gap_2p5()
                        .items_center()
                        .child(icon_halo(IconName::TriangleAlert, warning, rems(1.5), cx))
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
                .rounded_full()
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
                .rounded(radius)
                .bg(bg)
                .border_1()
                .border_color(hairline_color(cx))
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
                .rounded_full()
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
                .flex_1()
                .px_3p5()
                .py_3()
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

        #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
        let mut container = v_flex()
            .w_full()
            .flex_1()
            .overflow_hidden()
            .rounded(radius)
            .border_1()
            .border_color(irori_ui::surface::hairline_color(cx))
            .bg(bg)
            .child(body);

        #[cfg(target_os = "linux")]
        if runner == Runner::Xbox {
            if let Some(live_row) = self.render_xbox_live_row(cx) {
                container = container
                    .child(irori_ui::surface::hairline(cx))
                    .child(div().p_3().child(live_row));
            }
            if classify_card(card_data) == AccountSection::Connected {
                container = container
                    .child(irori_ui::surface::hairline(cx))
                    .child(div().p_3().child(self.render_xbox_market_row(window, cx)));
            }
        }

        let add_account_btn = (!card_data.disabled
            && card_data.can_add
            && (!card_data.accounts.is_empty()
                || classify_card(card_data) == AccountSection::Connected))
            .then(|| {
                Button::new("add-account")
                    .debug_selector(|| "add-account".into())
                    .xsmall()
                    .outline()
                    .rounded_full()
                    .icon(IconName::Plus)
                    .label(t("manage.accounts.add_account"))
                    .disabled(!self.online)
                    .on_click(move |_, window, cx| {
                        open_account_login_dialog(runner, None, window, cx)
                    })
            });

        card(cx)
            .id(ElementId::Name(
                format!("accounts-card-{}", runner.id()).into(),
            ))
            .h_full()
            .p_4()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .min_h(rems(1.6))
                    .flex_wrap()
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
            .child(container)
            .into_any_element()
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
            .h_full()
            .p_4()
            .gap_3()
            .child(
                h_flex().w_full().min_h(rems(1.6)).items_center().child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(muted)
                        .child(t("manage.accounts.folder.install_title")),
                ),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_1()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_3p5()
                    .py_3()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(irori_ui::surface::hairline_color(cx))
                    .bg(theme.background)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(rems(12.))
                            .gap_0p5()
                            .child(div().text_sm().font_medium().truncate().child(display_path))
                            .child(div().text_xs().text_color(muted).child(subtitle)),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
                            .child(
                                Button::new(ElementId::Name(
                                    format!("folder-open-{}", runner.id()).into(),
                                ))
                                .small()
                                .ghost()
                                .rounded_full()
                                .icon(IconName::FolderOpen)
                                .tooltip(t("manage.accounts.folder.open"))
                                .accessibility_label(t("manage.accounts.folder.open"))
                                .on_click(move |_, _, cx| cx.reveal_path(&folder_for_open)),
                            )
                            .child(
                                Button::new(ElementId::Name(
                                    format!("folder-change-{}", runner.id()).into(),
                                ))
                                .small()
                                .outline()
                                .rounded_full()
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
                                    .rounded_full()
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
            .into_any_element()
    }
}

pub(super) mod aurelia;
pub(crate) mod aurelia_login;
pub(super) mod aurelia_session;
mod extras;
mod hero;
mod importer;
mod steam;
mod steam_bottle;
mod steam_bottle_create;
