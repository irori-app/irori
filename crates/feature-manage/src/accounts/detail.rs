//! Right-hand Obsidian Studio detail canvas for the Stores Hub:
//! atmospheric brand hero banner, 1-click primary store star (issue #484),
//! multi-account management (issue #479), per-store install/data folders,
//! Steam unified sources, and external launcher auto-sync controls.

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
                .child(kpi_pill(
                    t("manage.accounts.kpi.installed"),
                    card_data.installed.to_string(),
                    cx,
                ))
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

        if card_data.disabled {
            return v_flex()
                .w_full()
                .gap_4()
                .child(hero)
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

    /// Store-specific settings and tool cards shown inside a store's detail page
    /// (Epic EOS overlay + EGL sync; GOG Galaxy Comet + online status).
    fn render_store_extras(
        &self,
        runner: Runner,
        app: &irori_core::AppSettings,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        match runner {
            Runner::Legendary => {
                let (eos, egl) = (self.eos_overlay.clone()?, self.egl_sync.clone()?);
                Some(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_stretch()
                        .gap_4()
                        .child(div().flex_1().min_w(rems(20.)).child(eos))
                        .child(div().flex_1().min_w(rems(20.)).child(egl))
                        .into_any_element(),
                )
            }
            Runner::Gog => Some(self.render_gog_settings_card(app, cx)),
            _ => None,
        }
    }

    fn render_gog_settings_card(
        &self,
        app: &irori_core::AppSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let comet_on = app.comet_support;
        let presence_on = !app.disable_gog_presence;
        card(cx)
            .id("store-gog-settings")
            .debug_selector(|| "store-gog-settings".into())
            .overflow_hidden()
            .p_4()
            .gap_3()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(muted)
                    .child(t("manage.gog.section_title")),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(rems(14.))
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .child(t("manage.gog.comet.label")),
                                    )
                                    .child(info_tip(
                                        "gog-comet-tip",
                                        t("manage.gog.comet.tip"),
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(t("manage.gog.comet.help")),
                            ),
                    )
                    .child(
                        Switch::new("gog-comet-switch")
                            .checked(comet_on)
                            .on_click(|checked: &bool, _, cx| {
                                let on = *checked;
                                backend_op(cx, move |b| {
                                    b.settings.update_app(|s| s.comet_support = on);
                                });
                            }),
                    ),
            )
            .child(irori_ui::surface::hairline(cx))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(rems(14.))
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .child(t("manage.gog.presence.label")),
                                    )
                                    .child(info_tip(
                                        "gog-presence-tip",
                                        t("manage.gog.presence.tip"),
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(t("manage.gog.presence.help")),
                            ),
                    )
                    .child(
                        Switch::new("gog-presence-switch")
                            .checked(presence_on)
                            .on_click(|checked: &bool, _, cx| {
                                let disable = !*checked;
                                backend_op(cx, move |b| {
                                    b.settings.update_app(|s| s.disable_gog_presence = disable);
                                });
                            }),
                    ),
            )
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
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.pick_install_folder(runner, window, cx);
                                })),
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
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.reset_install_folder(runner, cx);
                                    })),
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

    fn render_steam_detail_body(
        &self,
        card_data: &StoreCard,
        app: &irori_core::AppSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (muted, radius, bg, info_color, muted_bg) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.radius,
                theme.background,
                theme.info,
                theme.muted.opacity(0.45),
            )
        };
        let border = irori_ui::surface::hairline_color(cx);
        let runner = Runner::Steam;
        let found = card_data.user.is_some();
        let refreshing =
            self.refreshing.contains(&(runner, STORE_WIDE.to_string())) || self.syncing_all;
        let steam_store = crate::steam_library::steam_store(cx);
        let steam_dir: PathBuf = steam_store
            .as_ref()
            .map(|s| s.steam_dir_path())
            .unwrap_or_else(|| irori_runtime::locations::steam_path(app));
        let remembered: HashSet<String> = steam_store
            .as_ref()
            .map(|s| s.local_remembered_steamids())
            .unwrap_or_default();

        // Paired Steam Accounts card (multi-account #479!) + Steam Folder card.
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

        let steam_accounts_body: AnyElement = if !card_data.accounts.is_empty() {
            v_flex()
                .gap_2()
                .children(card_data.accounts.iter().map(|account| {
                    let is_default = effective_default == Some(account.account_id.as_str());
                    let auto_switch = several.then(|| remembered.contains(&account.account_id));
                    self.render_account(runner, account, several, is_default, auto_switch, cx)
                }))
                .into_any_element()
        } else {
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
                .border_color(border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(muted)
                        .child(t_args(
                            "manage.accounts.optional_login_hint",
                            &[("store", runner.store_name())],
                        )),
                )
                .child(
                    Button::new("steam-account-login")
                        .small()
                        .outline()
                        .rounded(PILL)
                        .icon(IconName::LogIn)
                        .label(t("manage.accounts.login"))
                        .disabled(!self.online)
                        .on_click(|_, window, cx| open_login_dialog(Runner::Steam, window, cx)),
                )
                .into_any_element()
        };

        let add_steam_account_btn =
            (card_data.can_add && !card_data.accounts.is_empty()).then(|| {
                Button::new("add-account")
                    .debug_selector(|| "add-account".into())
                    .small()
                    .outline()
                    .rounded(PILL)
                    .icon(IconName::Plus)
                    .label(t("manage.accounts.add_account"))
                    .disabled(!self.online)
                    .on_click(|_, window, cx| {
                        open_account_login_dialog(Runner::Steam, None, window, cx)
                    })
            });

        let steam_optional_summary = (!card_data.accounts.is_empty()).then(|| {
            let total: usize = card_data.accounts.iter().map(|a| a.games).sum();
            let text = match total {
                1 => t("manage.accounts.optional_games_one"),
                n => t_args(
                    "manage.accounts.optional_games_other",
                    &[("count", &n.to_string())],
                ),
            };
            div().text_xs().text_color(muted).child(text)
        });

        let steam_accounts_card = card(cx)
            .p_4()
            .gap_3()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(muted)
                                    .child(t("manage.accounts.steam_account_title")),
                            )
                            .child(info_tip(
                                "steam-account-tip",
                                t("manage.accounts.steam_account_tip"),
                                cx,
                            )),
                    )
                    .children(add_steam_account_btn),
            )
            .child(steam_accounts_body)
            .children(steam_optional_summary);

        let steam_dir_for_open = steam_dir.clone();
        let steam_folder_card = card(cx)
            .id("store-install-folder-steam")
            .debug_selector(|| "store-install-folder-steam".into())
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
                            .child(t("manage.accounts.folder.steam_title")),
                    )
                    .child(
                        Button::new("steam-folder-open")
                            .small()
                            .outline()
                            .rounded(PILL)
                            .icon(IconName::FolderOpen)
                            .label(t("manage.accounts.folder.open"))
                            .on_click(move |_, _, cx| cx.reveal_path(&steam_dir_for_open)),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2p5()
                    .px_3()
                    .py_2p5()
                    .rounded(radius)
                    .bg(bg)
                    .border_1()
                    .border_color(border)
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
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .truncate()
                                    .child(shorten_home_path(&steam_dir)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(t("manage.accounts.folder.steam_source")),
                            ),
                    ),
            );

        // Local installs source row + hidden chip + Steam client library row.
        let local_count_label = found.then(|| match card_data.installed {
            1 => t("manage.accounts.installed_one"),
            n => t_args(
                "manage.accounts.installed_other",
                &[("count", &n.to_string())],
            ),
        });
        let local_subtitle = if found {
            t_args(
                "manage.accounts.local_hint",
                &[("store", runner.store_name())],
            )
        } else {
            t_args(
                "manage.accounts.local_missing",
                &[("store", runner.store_name())],
            )
        };
        let hidden_chip = card_data.steam_hidden.clone().map(|full_text| {
            let chip_label = card_data
                .steam_hidden_chip
                .clone()
                .unwrap_or_else(|| t("manage.steam_hidden.chip_unknown"));
            div()
                .id(ElementId::Name("steam-hidden-note".into()))
                .debug_selector(|| "steam-hidden-note".into())
                .tooltip(move |window, cx| plain_tooltip(full_text.clone(), window, cx))
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .px_2p5()
                        .py_1()
                        .rounded_full()
                        .bg(muted_bg)
                        .border_1()
                        .border_color(border)
                        .text_xs()
                        .text_color(muted)
                        .child(Icon::new(IconName::Info).xsmall())
                        .child(chip_label),
                )
        });

        let local_row = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3p5()
            .py_3()
            .rounded(radius)
            .bg(bg)
            .border_1()
            .border_color(border)
            .child(
                h_flex()
                    .flex_1()
                    .min_w(rems(16.))
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .w_8()
                            .h_8()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(radius)
                            .bg(if found {
                                info_color.opacity(0.12)
                            } else {
                                muted_bg
                            })
                            .border_1()
                            .border_color(if found {
                                info_color.opacity(0.24)
                            } else {
                                border
                            })
                            .flex_shrink_0()
                            .child(Icon::new(IconName::HardDrive).small().text_color(if found {
                                info_color
                            } else {
                                muted
                            })),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .child(t("manage.accounts.local_source_title")),
                                    )
                                    .when_some(local_count_label, |row, count| {
                                        row.child(
                                            div()
                                                .text_xs()
                                                .font_medium()
                                                .text_color(info_color)
                                                .child(count),
                                        )
                                    }),
                            )
                            .child(div().text_xs().text_color(muted).child(local_subtitle)),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .children(hidden_chip)
                    .child(
                        div()
                            .id(ElementId::Name(
                                format!("rescan-tip-{}", runner.id()).into(),
                            ))
                            .tooltip(move |window, cx| {
                                plain_tooltip(t("manage.accounts.rescan_tooltip"), window, cx)
                            })
                            .child(
                                Button::new("rescan")
                                    .small()
                                    .outline()
                                    .rounded(PILL)
                                    .icon(IconName::RefreshCw)
                                    .label(t("manage.accounts.rescan"))
                                    .loading(refreshing)
                                    .disabled(refreshing)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.refresh(runner, STORE_WIDE.to_string(), window, cx)
                                    })),
                            ),
                    ),
            );

        let reading = self.steam_ops.read(cx).reading;
        let client_row = card_data
            .steam_client
            .as_ref()
            .filter(|s| s.steam_found)
            .map(|s| crate::steam_library::render_section(s, reading, cx));

        v_flex()
            .w_full()
            .gap_4()
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_start()
                    .gap_4()
                    .child(div().flex_1().min_w(rems(20.)).child(steam_accounts_card))
                    .child(div().flex_1().min_w(rems(17.)).child(steam_folder_card)),
            )
            .child(
                card(cx)
                    .p_4()
                    .gap_2p5()
                    .children(card_data.steam_waiting.clone().map(|text| {
                        h_flex()
                            .debug_selector(|| "steam-shortcuts-waiting".into())
                            .gap_2()
                            .min_w_0()
                            .text_xs()
                            .text_color(muted)
                            .child(Icon::new(IconName::Clock).xsmall())
                            .child(div().min_w_0().child(text))
                    }))
                    .child(local_row)
                    .children(client_row),
            )
            .into_any_element()
    }

    /// Render the right-hand detail canvas for an external launcher importer.
    pub(super) fn render_importer_detail(
        &self,
        launcher: ExternalLauncher,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let hairline = irori_ui::surface::hairline_color(cx);
        let accent = theme.primary;
        let probe = self.importers.get(&launcher).cloned().unwrap_or_default();
        let app = models(cx).settings.read(cx).app.clone();
        let auto_sync = launcher.auto_sync_enabled(&app);
        let importing = self.importing.contains(&launcher);

        let state_pill = if probe.detected {
            status_pill(
                t("manage.importers.state.detected"),
                StatusTone::Connected,
                cx,
            )
        } else {
            status_pill(t("manage.importers.state.not_found"), StatusTone::Muted, cx)
        };

        let import_btn_id = format!("importer-run-{}", launcher.id());
        let import_btn = Button::new(ElementId::Name(import_btn_id.clone().into()))
            .debug_selector(move || import_btn_id.clone())
            .small()
            .primary()
            .rounded(PILL)
            .icon(IconName::Download)
            .label(if importing {
                t("manage.importers.importing")
            } else {
                t("manage.importers.import_now")
            })
            .loading(importing)
            .disabled(!probe.detected || importing)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.run_importer(launcher, window, cx);
            }));

        let hero =
            div()
                .id(ElementId::Name(
                    format!("importer-detail-hero-{}", launcher.id()).into(),
                ))
                .debug_selector(move || format!("importer-detail-{}", launcher.id()))
                .relative()
                .overflow_hidden()
                .w_full()
                .rounded(rems(1.0))
                .border_1()
                .border_color(if probe.detected {
                    accent.opacity(0.28)
                } else {
                    hairline
                })
                .bg(theme.group_box)
                .shadow(irori_ui::surface::elevation_shadow(cx))
                .p_5()
                .child(div().absolute().top_0().left_0().right_0().h(rems(0.2)).bg(
                    if probe.detected {
                        accent.opacity(0.55)
                    } else {
                        hairline
                    },
                ))
                .child(
                    div()
                        .absolute()
                        .right(rems(-1.2))
                        .top(rems(-1.5))
                        .text_color(accent.opacity(0.055))
                        .child(launcher.icon().size(rems(9.5))),
                )
                .child(
                    h_flex()
                        .relative()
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
                                        .bg(if probe.detected {
                                            accent.opacity(0.14)
                                        } else {
                                            theme.background
                                        })
                                        .border_1()
                                        .border_color(if probe.detected {
                                            accent.opacity(0.32)
                                        } else {
                                            hairline
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .flex_shrink_0()
                                        .child(launcher.icon().size(rems(1.75)).text_color(
                                            if probe.detected {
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
                                                        .child(launcher.display_name()),
                                                )
                                                .child(state_pill),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .text_color(muted)
                                                .child(launcher.blurb()),
                                        ),
                                ),
                        )
                        .child(import_btn),
                );

        let sync_switch_id = format!("importer-autosync-{}", launcher.id());
        let auto_sync_card = card(cx)
            .p_4()
            .gap_3()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(t("manage.importers.auto_sync_title")),
                    )
                    .when(launcher.supports_auto_sync(), |row| {
                        row.child(
                            div().debug_selector(move || sync_switch_id.clone()).child(
                                Switch::new(ElementId::Name(
                                    format!("importer-autosync-sw-{}", launcher.id()).into(),
                                ))
                                .checked(auto_sync)
                                .disabled(!probe.detected)
                                .on_click(cx.listener(
                                    move |this, checked: &bool, _, cx| {
                                        this.toggle_importer_auto_sync(launcher, *checked, cx);
                                    },
                                )),
                            ),
                        )
                    }),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(if launcher.supports_auto_sync() {
                        t("manage.importers.auto_sync_hint")
                    } else {
                        t("manage.importers.auto_sync_unsupported")
                    }),
            );

        let path_text = probe
            .path
            .as_ref()
            .map(|p| shorten_home_path(p))
            .unwrap_or_else(|| t("manage.accounts.folder.not_detected").to_string());
        let open_dir_btn = probe.path.clone().map(|dir| {
            Button::new(ElementId::Name(
                format!("importer-folder-open-{}", launcher.id()).into(),
            ))
            .small()
            .outline()
            .rounded(PILL)
            .icon(IconName::FolderOpen)
            .label(t("manage.accounts.folder.open"))
            .on_click(move |_, _, cx| cx.reveal_path(&dir))
        });

        let data_folder_card = card(cx)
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
                            .child(t("manage.accounts.folder.data_title")),
                    )
                    .children(open_dir_btn),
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
                    .border_color(hairline)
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
                            .child(div().text_sm().font_medium().truncate().child(path_text))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(t("manage.accounts.folder.data_source")),
                            ),
                    ),
            );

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
                    .child(div().flex_1().min_w(rems(19.)).child(auto_sync_card))
                    .child(div().flex_1().min_w(rems(18.)).child(data_folder_card)),
            )
            .into_any_element()
    }
}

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
