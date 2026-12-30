//! Right-hand Obsidian Studio detail canvas for the Stores Hub:
//! atmospheric brand hero banner, multi-account management (issue #479),
//! per-store install/data folders, Steam unified sources, and external
//! launcher auto-sync controls.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::Runner;
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, PillTone, divided_stack, status_banner};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;

use crate::common::{backend_op, plain_tooltip};
use crate::login::{open_account_login_dialog, open_login_dialog};
use crate::stores::website_url_and_blurb;

use super::AccountsView;
use super::importers::ExternalLauncher;
use super::model::*;
use super::widgets::{
    FolderCardProps, card, card_header, card_title, inner_box, inner_row, render_folder_card,
    tip_wrap,
};

impl AccountsView {
    /// Render the right-hand detail canvas for the selected store.
    pub(super) fn render_store_detail(
        &self,
        card_data: &StoreCard,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let runner = card_data.runner.clone();
        let is_connected = classify_card(card_data) == AccountSection::Connected;
        let c = UiColors::of(cx);
        let app = models(cx).settings.read(cx).app.clone();

        #[cfg(target_os = "linux")]
        let xbox_live_expired = runner == Runner::Xbox && self.xbox_live.expired.is_some();
        #[cfg(not(target_os = "linux"))]
        let xbox_live_expired = false;

        let any_expired = card_data.expired.is_some()
            || card_data.accounts.iter().any(|a| a.expired.is_some())
            || xbox_live_expired;
        let account_signed_in = card_data.accounts.iter().any(|a| a.signed_in)
            || (!card_data.local && card_data.user.is_some());
        let steam_local_found = card_data.local_library_available();
        let optional_local =
            !card_data.local && runner.has_optional_account() && is_connected && !account_signed_in;

        let is_extension = matches!(runner, Runner::Extension(_));
        let display_name = store_display_name(&runner, cx);
        let state_pill = store_state_pill(
            card_data,
            any_expired,
            account_signed_in,
            steam_local_found,
            optional_local,
            cx,
        );

        let steam_connected = runner == Runner::Steam && (steam_local_found || account_signed_in);

        let blurb = if is_extension {
            t("manage.accounts.extension_blurb")
        } else {
            website_url_and_blurb(runner.clone())
                .map(|(_, b)| b)
                .unwrap_or_else(|| t("manage.accounts.steam_available_hint"))
        };

        let open_store = if is_extension {
            Some(Self::manage_addon_button(&runner))
        } else {
            render_storefront_buttons(runner.clone(), StorefrontStyle::Full, cx)
        };
        let disconnecting = self.disconnecting.contains(&runner) || self.disconnecting_all;
        let primary_cta = self.render_primary_cta(card_data, is_connected, disconnecting, cx);

        let turn_off = (!card_data.disabled)
            .then(|| Self::turn_off_button(runner.clone()))
            .flatten();

        let has_full_steam_library = account_signed_in
            || card_data
                .steam_client
                .as_ref()
                .is_some_and(|cl| cl.read_at.is_some());
        let sync_action =
            (runner == Runner::Steam && is_connected && !card_data.disabled).then(|| {
                let syncing = self.syncing_steam_playtime
                    || self
                        .refreshing
                        .contains(&(runner.clone(), STORE_WIDE.into()))
                    || self.syncing_all;
                tip_wrap(
                    "steam-sync-playtime-tip".into(),
                    t("manage.steam.playtime_sync.tooltip"),
                    CapsuleBtn {
                        debug_id: Some("steam-sync-playtime".into()),
                        icon: Some(IconName::Clock),
                        loading: syncing,
                        disabled: syncing,
                        on_click: Some(Box::new(cx.listener(move |this, _, window, cx| {
                            this.sync_steam_playtime(has_full_steam_library, window, cx)
                        }))),
                        ..CapsuleBtn::outline(
                            "steam-sync-playtime",
                            t("manage.steam.playtime_sync.button"),
                        )
                    }
                    .into_any_element(),
                )
            });

        let priority_rank = is_connected.then(|| {
            let eff = app.ui.effective_store_priority();
            store_priority_rank(&eff, runner.clone())
        });
        let hero = hero::render_store_hero(
            hero::StoreHeroProps {
                runner: runner.clone(),
                display_name: display_name.clone(),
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
            self.preview
                .latest
                .as_ref()
                .filter(|_| is_connected && !card_data.disabled),
            cx,
        );

        let unofficial_api_notice = store_notice(&runner, cx);

        if card_data.disabled {
            return v_flex()
                .w_full()
                .gap_4()
                .child(hero)
                .children(unofficial_api_notice)
                .child(
                    card(cx)
                        .p_4()
                        .child(div().text_sm().text_color(c.muted).child(t_args(
                            "manage.accounts.turned_off",
                            &[("store", display_name.as_ref())],
                        ))),
                )
                .into_any_element();
        }

        if runner == Runner::Steam {
            return v_flex()
                .w_full()
                .gap_4()
                .child(hero)
                .child(self.render_steam_detail_body(card_data, &app, window, cx))
                .into_any_element();
        }

        let library = v_flex()
            .w_full()
            .gap_4()
            .child(self.render_accounts_panel(card_data, &app, window, cx))
            .when(is_connected, |col| {
                col.children(self.shelf_panel(window, cx))
            });
        let body = if runner.is_read_only() {
            library.into_any_element()
        } else {
            let settings = v_flex()
                .w_full()
                .gap_4()
                .child(self.render_install_folder_card(runner.clone(), &app, cx))
                .children(self.render_store_extras(card_data, &app, cx));
            super::widgets::source_columns(library, settings).into_any_element()
        };
        v_flex()
            .w_full()
            .gap_4()
            .child(hero)
            .children(unofficial_api_notice)
            .child(body)
            .into_any_element()
    }

    fn manage_addon_button(runner: &Runner) -> AnyElement {
        CapsuleBtn {
            debug_id: Some(format!("manage-addon-{}", runner.id()).into()),
            icon: Some(IconName::Puzzle),
            label: Some(t("manage.accounts.manage_addon")),
            on_click: Some(Box::new(|_, _, cx| {
                irori_ui::nav::navigate(irori_ui::nav::Route::Settings("addons".into()), cx);
            })),
            ..CapsuleBtn::new(
                ElementId::Name(format!("manage-addon-{}", runner.id()).into()),
                CapsuleBtnVariant::Outline,
            )
        }
        .into_any_element()
    }

    fn render_primary_cta(
        &self,
        card_data: &StoreCard,
        is_connected: bool,
        disconnecting: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let runner = card_data.runner.clone();
        if card_data.disabled {
            let r = runner.clone();
            CapsuleBtn {
                label: Some(t("manage.accounts.turn_on")),
                on_click: Some(Box::new(move |_, _, cx| {
                    let r = r.clone();
                    backend_op(cx, move |b| {
                        b.settings.update_app(|s| set_store_enabled(s, &r, true))
                    })
                })),
                ..CapsuleBtn::new(
                    ElementId::Name(format!("enable-{}", runner.id()).into()),
                    CapsuleBtnVariant::Primary,
                )
            }
            .into_any_element()
        } else if matches!(runner, Runner::Extension(_)) && card_data.local {
            let r = runner.clone();
            let refreshing = self
                .refreshing
                .contains(&(runner.clone(), STORE_WIDE.into()))
                || self.syncing_all;
            CapsuleBtn {
                debug_id: Some(format!("refresh-{}", runner.id()).into()),
                icon: Some(IconName::RefreshCw),
                label: Some(t("manage.accounts.refresh")),
                loading: refreshing,
                disabled: refreshing,
                on_click: Some(Box::new(cx.listener(move |this, _, window, cx| {
                    this.refresh(r.clone(), STORE_WIDE.into(), window, cx)
                }))),
                ..CapsuleBtn::new(
                    ElementId::Name(format!("refresh-{}", runner.id()).into()),
                    CapsuleBtnVariant::Primary,
                )
            }
            .into_any_element()
        } else if is_connected {
            let (id, r): (SharedString, Runner) =
                (format!("disconnect-{}", runner.id()).into(), runner.clone());
            CapsuleBtn {
                debug_id: Some(id.clone()),
                icon: Some(IconName::Unlink),
                label: Some(t("manage.accounts.disconnect")),
                loading: disconnecting,
                disabled: disconnecting,
                on_click: Some(Box::new(cx.listener(move |this, _, window, cx| {
                    this.confirm_disconnect(r.clone(), window, cx)
                }))),
                ..CapsuleBtn::new(ElementId::Name(id), CapsuleBtnVariant::Ghost)
            }
            .into_any_element()
        } else if runner == Runner::Steam {
            CapsuleBtn {
                debug_id: Some("connect-steam".into()),
                icon: Some(IconName::LogIn),
                on_click: Some(Box::new(|_, window, cx| {
                    connect_steam_one_click(window, cx)
                })),
                ..CapsuleBtn::primary("connect-steam", t("manage.accounts.connect"))
            }
            .into_any_element()
        } else {
            let remembered_slot = (card_data.accounts.len() == 1
                && !card_data.accounts[0].signed_in)
                .then(|| card_data.accounts[0].slot.clone());
            let r = runner.clone();
            CapsuleBtn {
                icon: Some(IconName::LogIn),
                disabled: !self.online,
                on_click: Some(Box::new(move |_, window, cx| match &remembered_slot {
                    Some(slot) => {
                        open_account_login_dialog(r.clone(), Some(slot.clone()), window, cx)
                    }
                    None => open_login_dialog(r.clone(), window, cx),
                })),
                ..CapsuleBtn::primary("login", t("manage.accounts.connect"))
            }
            .into_any_element()
        }
    }

    fn render_accounts_panel(
        &self,
        card_data: &StoreCard,
        app: &irori_settings_schema::AppSettings,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(not(target_os = "linux"))]
        let _ = window;
        let runner = card_data.runner.clone();
        let c = UiColors::of(cx);
        let radius = rems(crate::accounts::widgets::INSET_RADIUS_REM);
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

        let disconnected_installed: usize = card_data
            .accounts
            .iter()
            .filter(|a| !a.signed_in)
            .map(|a| a.installed)
            .sum();

        let connect_btn = |id: &'static str| {
            let login_runner = runner.clone();
            CapsuleBtn {
                icon: Some(IconName::LogIn),
                disabled: !self.online,
                on_click: Some(Box::new(move |_, window, cx| {
                    open_login_dialog(login_runner.clone(), window, cx)
                })),
                ..CapsuleBtn::outline(id, t("manage.accounts.connect"))
            }
        };

        let body: AnyElement = if !card_data.accounts.is_empty() {
            let mut rows: Vec<AnyElement> = card_data
                .accounts
                .iter()
                .map(|account| {
                    let is_default = effective_default == Some(account.account_id.as_str());
                    self.render_account(runner.clone(), account, several, is_default, None, cx)
                })
                .collect();
            if several {
                let accounts_label = t_args(
                    "manage.accounts.accounts_count_other",
                    &[("count", &card_data.accounts.len().to_string())],
                );
                let total_games: usize = card_data.accounts.iter().map(|a| a.games).sum();
                let games_label = match total_games {
                    1 => t("manage.accounts.games_one"),
                    n => t_args("manage.accounts.games_other", &[("count", &n.to_string())]),
                };
                rows.push(
                    div()
                        .px_3p5()
                        .py_2()
                        .text_xs()
                        .text_color(c.muted)
                        .child(t_args(
                            "manage.accounts.accounts_summary",
                            &[("accounts", &accounts_label), ("games", &games_label)],
                        ))
                        .into_any_element(),
                );
            }
            divided_stack(rows, cx)
        } else if let Some(reason) = &card_data.expired {
            v_flex()
                .gap_1p5()
                .p_3()
                .rounded(radius)
                .bg(c.warning.opacity(0.08))
                .border_1()
                .border_color(c.warning.opacity(0.32))
                .child(
                    h_flex()
                        .gap_2p5()
                        .items_center()
                        .child(icon_halo(IconName::TriangleAlert, c.warning, rems(1.5), cx))
                        .child(div().flex_1().min_w_0().text_sm().child({
                            let store = irori_ui::i18n::runner_name(&runner);
                            t_args("manage.accounts.expired_hint", &[("store", store.as_str())])
                        })),
                )
                .when(!reason.is_empty(), |col| {
                    col.child(div().text_xs().text_color(c.muted).child(reason.clone()))
                })
                .into_any_element()
        } else if runner == Runner::Xbox && cfg!(target_os = "linux") {
            inner_row(cx)
                .px_3()
                .py_2p5()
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
                                .text_color(c.muted)
                                .child(t("manage.stores.blurb.xbox")),
                        ),
                )
                .child(connect_btn("xbox-store-connect"))
                .into_any_element()
        } else {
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
                .px_3p5()
                .py_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(c.muted)
                        .child(prompt),
                )
                .child(connect_btn("panel-login"))
                .into_any_element()
        };

        #[cfg(target_os = "linux")]
        let container = self.account_rows(card_data, body, window, cx);
        #[cfg(not(target_os = "linux"))]
        let container = inner_box(cx).flex_none().child(body);

        let add_account_btn = (!card_data.disabled
            && card_data.can_add
            && (!card_data.accounts.is_empty()
                || classify_card(card_data) == AccountSection::Connected))
            .then(|| {
                let add_runner = runner.clone();
                CapsuleBtn {
                    debug_id: Some("add-account".into()),
                    size: Size::Small,
                    icon: Some(IconName::Plus),
                    disabled: !self.online,
                    on_click: Some(Box::new(move |_, window, cx| {
                        open_account_login_dialog(add_runner.clone(), None, window, cx)
                    })),
                    ..CapsuleBtn::outline("add-account", t("manage.accounts.add_account"))
                }
                .into_any_element()
            });

        card(cx)
            .id(ElementId::Name(
                format!("accounts-card-{}", runner.id()).into(),
            ))
            .w_full()
            .debug_selector(move || format!("accounts-card-{}", runner.id()))
            .p_4()
            .gap_3()
            .child(card_header(
                card_title(t("manage.accounts.section.accounts"), None, cx),
                add_account_btn,
            ))
            .child(container)
            .into_any_element()
    }

    #[cfg(target_os = "linux")]
    fn account_rows(
        &self,
        card_data: &StoreCard,
        body: AnyElement,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let mut rows = vec![body];
        if card_data.runner == Runner::Xbox {
            if let Some(live_row) = self.render_xbox_live_row(cx) {
                rows.push(div().p_3().child(live_row).into_any_element());
            }
            if classify_card(card_data) == AccountSection::Connected {
                rows.push(
                    div()
                        .p_3()
                        .child(self.render_xbox_market_row(window, cx))
                        .into_any_element(),
                );
            }
        }
        inner_box(cx).flex_none().child(divided_stack(rows, cx))
    }

    fn render_install_folder_card(
        &self,
        runner: Runner,
        app: &irori_settings_schema::AppSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let folder = PathBuf::from(app.install_folder(&runner));
        let is_custom = app.has_custom_install_folder(&runner);
        let display_name = store_display_name(&runner, cx);
        let subtitle = if is_custom {
            t_args(
                "manage.accounts.folder.custom_source",
                &[("store", display_name.as_ref())],
            )
        } else {
            t("manage.accounts.folder.default_source")
        };
        let id: SharedString = format!("store-install-folder-{}", runner.id()).into();
        let change_runner = runner.clone();
        let reset_runner = runner.clone();
        render_folder_card(
            FolderCardProps {
                id: id.clone(),
                debug_id: Some(id),
                title: t("manage.accounts.folder.install_title"),
                display_path: shorten_home_path(&folder),
                subtitle,
                reveal_path: folder,
                open_id: format!("folder-open-{}", runner.id()).into(),
                change_id: format!("folder-change-{}", runner.id()).into(),
                reset_id: is_custom.then(|| format!("folder-reset-{}", runner.id()).into()),
                on_change: Box::new(cx.listener(move |this, _, window, cx| {
                    this.pick_install_folder(change_runner.clone(), window, cx);
                })),
                on_reset: is_custom.then(|| {
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.reset_install_folder(reset_runner.clone(), cx);
                    })) as irori_ui::components::RowClickFn
                }),
                medium_actions: false,
            },
            cx,
        )
    }
}

fn store_state_pill(
    card_data: &StoreCard,
    any_expired: bool,
    account_signed_in: bool,
    steam_local_found: bool,
    optional_local: bool,
    cx: &gpui_kit::App,
) -> gpui_kit::Div {
    if card_data.disabled {
        status_pill(t("manage.accounts.state.turned_off"), StatusTone::Muted, cx)
    } else if any_expired {
        status_pill(t("manage.accounts.state.expired"), StatusTone::Warning, cx)
    } else if account_signed_in
        || card_data.xbox_live_connected
        || (!card_data.local && card_data.user.is_some())
    {
        status_pill(
            t("manage.accounts.state.signed_in"),
            StatusTone::Connected,
            cx,
        )
    } else if matches!(card_data.runner, Runner::Extension(_)) && card_data.local {
        status_pill(
            t("manage.accounts.state.extension_active"),
            StatusTone::Connected,
            cx,
        )
    } else if steam_local_found || optional_local {
        status_pill(t("manage.accounts.state.local"), StatusTone::Local, cx)
    } else if card_data.local && card_data.steam_local {
        status_pill(t("manage.accounts.state.not_found"), StatusTone::Muted, cx)
    } else {
        status_pill(
            t("manage.accounts.state.disconnected"),
            StatusTone::Muted,
            cx,
        )
    }
}

fn store_notice(runner: &Runner, cx: &gpui_kit::App) -> Option<AnyElement> {
    match runner {
        Runner::Psn => Some(("psn-unofficial-api-notice", t("manage.accounts.psn_notice"))),
        Runner::GameJolt => Some((
            "gamejolt-unofficial-api-notice",
            t("manage.accounts.gamejolt_notice"),
        )),
        Runner::BattleNet => {
            let app = &models(cx).settings.read(cx).app;
            let text = if app.battlenet_services && app.battlenet_friends {
                t("manage.accounts.battlenet_services_friends_notice")
            } else if app.battlenet_services {
                t("manage.accounts.battlenet_services_notice")
            } else {
                t("manage.accounts.battlenet_notice")
            };
            Some(("battlenet-account-safety-notice", text))
        }
        _ => None,
    }
    .map(|(id, text)| {
        div()
            .debug_selector(move || id.into())
            .child(status_banner(
                id.into(),
                IconName::Info,
                PillTone::Info,
                text,
                None,
                cx,
            ))
            .into_any_element()
    })
}

pub(super) mod aurelia;
pub(crate) mod aurelia_login;
pub(super) mod aurelia_session;
pub(super) mod extras;
pub(super) mod hero;
mod importer;
mod steam;
mod steam_bottle;
mod steam_bottle_create;
