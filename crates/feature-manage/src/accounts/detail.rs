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
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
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
        let hairline = hairline_color(cx);
        let accent = store_accent(runner, cx);
        let accent_icon = legible(
            accent,
            &[theme.background, theme.secondary],
            ICON_CONTRAST,
            cx,
        );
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

        let add_account_header = (!card_data.disabled
            && card_data.can_add
            && card_data.accounts.iter().any(|a| a.signed_in))
        .then(|| {
            Button::new("add-account")
                .debug_selector(|| "add-account".into())
                .small()
                .primary()
                .rounded_full()
                .icon(IconName::Plus)
                .label(t("manage.accounts.add_account"))
                .disabled(!self.online)
                .on_click(move |_, window, cx| open_account_login_dialog(runner, None, window, cx))
        });

        let caps = store_capability_tags(runner);
        let caps_row = (!caps.is_empty()).then(|| {
            h_flex()
                .flex_wrap()
                .items_center()
                .gap_1p5()
                .children(caps.into_iter().map(|cap| {
                    div()
                        .px_2p5()
                        .py_0p5()
                        .rounded_full()
                        .bg(theme.secondary)
                        .border_1()
                        .border_color(hairline)
                        .text_xs()
                        .text_color(muted)
                        .child(cap)
                }))
        });

        let hero = v_flex()
            .id(ElementId::Name(
                format!("store-detail-hero-{}", runner.id()).into(),
            ))
            .debug_selector(move || format!("store-detail-{}", runner.id()))
            .w_full()
            .gap_2p5()
            .pb_1()
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w(rems(14.))
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .w_10()
                                    .h_10()
                                    .rounded_full()
                                    .bg(if is_connected {
                                        accent.opacity(0.16)
                                    } else {
                                        theme.secondary
                                    })
                                    .border_1()
                                    .border_color(if is_connected {
                                        accent.opacity(0.45)
                                    } else {
                                        hairline
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(store_icon(runner).size(rems(1.3)).text_color(
                                        if is_connected { accent_icon } else { muted },
                                    )),
                            )
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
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
                                                d.debug_selector(|| "store-connected-steam".into())
                                            })
                                            .child(state_pill),
                                    )
                                    .child(info_tip(
                                        format!("store-blurb-{}", runner.id()),
                                        blurb,
                                        cx,
                                    )),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .children(open_store)
                            .children(add_account_header)
                            .child(primary_cta)
                            .children(turn_off),
                    ),
            )
            .children(caps_row);

        let psn_notice = (runner == Runner::Psn).then(|| {
            h_flex()
                .id("psn-unofficial-api-notice")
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
                        .child(t("manage.accounts.psn_notice")),
                )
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
            let accounts_card = self.render_accounts_panel(card_data, &app, window, cx);
            return v_flex()
                .w_full()
                .gap_4()
                .child(hero)
                .children(psn_notice)
                .child(accounts_card)
                .into_any_element();
        }

        // Non-Steam stores: flat vertically stacked sections matching Less is More
        // (Accounts -> store-specific Integration & Tools -> Installation).
        let accounts_card = self.render_accounts_panel(card_data, &app, window, cx);
        let store_extras = self.render_store_extras(runner, &app, cx);
        let folder_card = self.render_install_folder_card(runner, &app, cx);

        v_flex()
            .w_full()
            .gap_5()
            .child(hero)
            .child(accounts_card)
            .children(store_extras)
            .child(folder_card)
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
        let (muted, warning, radius, radius_lg, bg, secondary) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.warning,
                theme.radius,
                theme.radius_lg,
                theme.background,
                theme.secondary,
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
                .px_3()
                .py_3()
                .rounded(radius)
                .bg(bg)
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

        #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
        let mut container = v_flex()
            .w_full()
            .overflow_hidden()
            .rounded(radius_lg)
            .border_1()
            .border_color(irori_ui::surface::hairline_color(cx))
            .bg(secondary)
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

        v_flex()
            .w_full()
            .gap_2()
            .child(section_heading(t("manage.accounts.section.accounts"), cx))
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
        v_flex()
            .id(ElementId::Name(
                format!("store-install-folder-{}", runner.id()).into(),
            ))
            .debug_selector(move || format!("store-install-folder-{}", runner.id()))
            .w_full()
            .gap_2()
            .child(section_heading(
                t("manage.accounts.folder.install_title"),
                cx,
            ))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_3p5()
                    .py_3()
                    .rounded(theme.radius_lg)
                    .border_1()
                    .border_color(irori_ui::surface::hairline_color(cx))
                    .bg(theme.secondary)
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
mod extras;
mod importer;
mod steam;
mod steam_bottle;
mod steam_bottle_create;

pub(super) fn section_heading(label: SharedString, cx: &gpui_kit::App) -> gpui_kit::Div {
    div()
        .px_0p5()
        .text_xs()
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(label)
}

fn store_capability_tags(runner: Runner) -> Vec<SharedString> {
    match runner {
        Runner::Steam => vec![
            t("manage.accounts.cap.multi_account"),
            t("manage.accounts.cap.cloud_saves"),
            t("manage.accounts.cap.achievements"),
            t("manage.accounts.cap.friends"),
            t("manage.accounts.cap.workshop"),
        ],
        Runner::Legendary => vec![
            t("manage.accounts.cap.multi_account"),
            t("manage.accounts.cap.cloud_saves"),
            t("manage.accounts.cap.achievements"),
            t("manage.accounts.cap.epic_overlay"),
        ],
        Runner::Gog => vec![
            t("manage.accounts.cap.multi_account"),
            t("manage.accounts.cap.drm_free"),
            t("manage.accounts.cap.cloud_saves"),
            t("manage.accounts.cap.achievements"),
        ],
        Runner::Xbox => vec![
            t("manage.accounts.cap.game_pass"),
            t("manage.accounts.cap.achievements"),
            t("manage.accounts.cap.friends"),
            t("manage.accounts.cap.pc_offline"),
        ],
        Runner::Nile => vec![
            t("manage.accounts.cap.multi_account"),
            t("manage.accounts.cap.prime_gaming"),
        ],
        Runner::Itch => vec![
            t("manage.accounts.cap.multi_account"),
            t("manage.accounts.cap.indies"),
            t("manage.accounts.cap.installers"),
        ],
        Runner::Zoom => vec![
            t("manage.accounts.cap.multi_account"),
            t("manage.accounts.cap.drm_free"),
            t("manage.accounts.cap.classics"),
        ],
        Runner::Psn => vec![
            t("manage.accounts.cap.read_only"),
            t("manage.accounts.cap.ps_consoles"),
            t("manage.accounts.cap.playtime"),
        ],
        _ => Vec::new(),
    }
}
