//! Store-specific settings cards (Epic tools, GOG Galaxy, Game Jolt, and Battle.net).

use gpui_kit::component::Disableable as _;
use gpui_kit::{App, SharedString};
use irori_ui::components::divided_stack;
use irori_ui::manage_common::info_tip;

use crate::common::{segmented_pill, segmented_track};

use super::super::widgets::{card_header, card_title, inner_box, toggle_row};
use super::*;

const BATTLENET_REGIONS: [&str; 4] = ["us", "eu", "kr", "tw"];

pub(crate) fn normalize_battlenet_region(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "eu" => "eu",
        "kr" => "kr",
        "tw" => "tw",
        _ => "us",
    }
}

/// Pick the signed-in Battle.net account slot to authorize: prefer the user's
/// configured default account (`store_default_accounts["battlenet"]`), else the
/// first signed-in slot, else `main` when a non-local user is present.
pub(crate) fn preferred_battlenet_slot(
    card_data: &StoreCard,
    app: &irori_settings_schema::AppSettings,
) -> Option<String> {
    let explicit_default = app
        .store_default_accounts
        .get(Runner::BattleNet.id())
        .map(String::as_str);
    explicit_default
        .and_then(|default_id| {
            card_data
                .accounts
                .iter()
                .find(|a| a.signed_in && a.account_id == default_id)
                .map(|a| a.slot.clone())
        })
        .or_else(|| {
            card_data
                .accounts
                .iter()
                .find(|a| a.signed_in)
                .map(|a| a.slot.clone())
        })
        .or_else(|| {
            (!card_data.local && card_data.user.is_some())
                .then(|| irori_core::MAIN_ACCOUNT.to_string())
        })
}

fn settings_card(
    id: &'static str,
    title: SharedString,
    rows: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    card(cx)
        .id(id)
        .debug_selector(move || id.into())
        .w_full()
        .p_4()
        .gap_3()
        .child(card_header(card_title(title, None, cx), None))
        .child(inner_box(cx).flex_none().child(divided_stack(rows, cx)))
        .into_any_element()
}

fn gamejolt_toggle(
    ids: (&'static str, &'static str),
    copy: (SharedString, SharedString),
    checked: bool,
    refresh: bool,
    apply: fn(&mut irori_settings_schema::AppSettings, bool),
    cx: &App,
) -> AnyElement {
    toggle_row(
        ids,
        copy,
        checked,
        (false, false),
        Box::new(move |val, _, cx| {
            let on = *val;
            backend_op(cx, move |b| {
                b.settings.update_app(|s| apply(s, on));
                if refresh {
                    let b = b.clone();
                    b.clone().spawn(async move {
                        let _ = b.refresh_store(&Runner::GameJolt, false).await;
                    });
                }
            });
        }),
        cx,
    )
}

impl AccountsView {
    /// Store-specific settings and tool cards shown inside a store's detail page
    /// (Epic EOS overlay + EGL sync; GOG Galaxy Comet + online status;
    /// Battle.net region + opt-in login services).
    pub(super) fn render_store_extras(
        &self,
        card_data: &StoreCard,
        app: &irori_settings_schema::AppSettings,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        match card_data.runner {
            Runner::Legendary => match (self.eos_overlay.clone(), self.egl_sync.clone()) {
                (Some(eos), Some(egl)) => vec![eos.into_any_element(), egl.into_any_element()],
                _ => Vec::new(),
            },
            Runner::Gog => vec![self.render_gog_settings_card(app, cx)],
            Runner::GameJolt => vec![self.render_gamejolt_settings_card(app, cx)],
            Runner::BattleNet => vec![self.render_battlenet_settings_card(card_data, app, cx)],
            _ => Vec::new(),
        }
    }

    fn render_gog_settings_card(
        &self,
        app: &irori_settings_schema::AppSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut rows = vec![
            toggle_row(
                ("gog-comet-switch", "gog-comet-tip"),
                (t("manage.gog.comet.label"), t("manage.gog.comet.tip")),
                app.comet_support,
                (false, false),
                Box::new(|val, _, cx| {
                    let on = *val;
                    backend_op(cx, move |b| b.settings.update_app(|s| s.comet_support = on));
                }),
                cx,
            ),
            toggle_row(
                ("gog-presence-switch", "gog-presence-tip"),
                (t("manage.gog.presence.label"), t("manage.gog.presence.tip")),
                !app.disable_gog_presence,
                (false, false),
                Box::new(|val, _, cx| {
                    let disable = !*val;
                    backend_op(cx, move |b| {
                        b.settings.update_app(|s| s.disable_gog_presence = disable);
                    });
                }),
                cx,
            ),
        ];
        if cfg!(windows) {
            rows.push(toggle_row(
                ("gog-galaxy-launch-switch", "gog-galaxy-launch-tip"),
                (
                    t("manage.gog.galaxy_launch.label"),
                    t("manage.gog.galaxy_launch.tip"),
                ),
                app.gog_launch_via_galaxy,
                (false, false),
                Box::new(|val, _, cx| {
                    let on = *val;
                    backend_op(cx, move |b| {
                        b.settings.update_app(|s| s.gog_launch_via_galaxy = on);
                    });
                }),
                cx,
            ));
        }
        settings_card(
            "store-gog-settings",
            t("manage.gog.section_title"),
            rows,
            cx,
        )
    }

    fn render_gamejolt_settings_card(
        &self,
        app: &irori_settings_schema::AppSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows = vec![
            gamejolt_toggle(
                ("gamejolt-followed-switch", "gamejolt-followed-tip"),
                (
                    t("manage.gamejolt.followed.label"),
                    t("manage.gamejolt.followed.tip"),
                ),
                app.game_jolt_include_followed,
                true,
                |s, on| s.game_jolt_include_followed = on,
                cx,
            ),
            gamejolt_toggle(
                ("gamejolt-playlists-switch", "gamejolt-playlists-tip"),
                (
                    t("manage.gamejolt.playlists.label"),
                    t("manage.gamejolt.playlists.tip"),
                ),
                app.game_jolt_include_playlists,
                true,
                |s, on| s.game_jolt_include_playlists = on,
                cx,
            ),
            gamejolt_toggle(
                ("gamejolt-browser-only-switch", "gamejolt-browser-only-tip"),
                (
                    t("manage.gamejolt.browser_only.label"),
                    t("manage.gamejolt.browser_only.tip"),
                ),
                app.game_jolt_show_browser_only,
                false,
                |s, on| s.game_jolt_show_browser_only = on,
                cx,
            ),
        ];
        settings_card(
            "store-gamejolt-settings",
            t("manage.gamejolt.section_title"),
            rows,
            cx,
        )
    }

    fn render_battlenet_settings_card(
        &self,
        card_data: &StoreCard,
        app: &irori_settings_schema::AppSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let signed_in_slot = preferred_battlenet_slot(card_data, app);
        let authorized = app.battlenet_services
            && irori_ui::backend(cx)
                .store(&Runner::BattleNet)
                .is_some_and(|s| s.auto_login_authorized());
        let rows = vec![
            Self::render_battlenet_region_row(app, cx),
            self.render_battlenet_services_row(signed_in_slot, app, authorized, cx),
            Self::render_battlenet_friends_row(app, authorized, cx),
            Self::render_battlenet_local_row(cx),
        ];
        settings_card(
            "store-battlenet-settings",
            t("manage.battlenet.section_title"),
            rows,
            cx,
        )
    }

    fn render_battlenet_region_row(
        app: &irori_settings_schema::AppSettings,
        cx: &App,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let current = normalize_battlenet_region(&app.battlenet_region);
        let region_label = |code: &str| match code {
            "eu" => t("manage.battlenet.region.eu"),
            "kr" => t("manage.battlenet.region.kr"),
            "tw" => t("manage.battlenet.region.tw"),
            _ => t("manage.battlenet.region.us"),
        };
        let pills = BATTLENET_REGIONS.iter().map(|&code| {
            let selected = code == current;
            let id: SharedString = format!("battlenet-region-{code}").into();
            let sel = id.clone();
            segmented_pill(id, selected, c.primary, cx)
                .debug_selector(move || sel.to_string())
                .px_2p5()
                .text_xs()
                .child(region_label(code))
                .on_click(move |_, _, cx| {
                    if selected {
                        return;
                    }
                    let next = code.to_string();
                    backend_op(cx, move |b| {
                        b.settings.update_app(|s| s.battlenet_region = next.clone());
                        let b = b.clone();
                        b.clone().spawn(async move {
                            if let Err(e) = b.refresh_store(&Runner::BattleNet, false).await {
                                tracing::warn!("refreshing Battle.net after region change: {e:#}");
                            }
                        });
                    });
                })
        });
        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3p5()
            .py_3()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .child(t("manage.battlenet.region.label")),
                    )
                    .child(info_tip(
                        "battlenet-region-tip",
                        t("manage.battlenet.region.tip"),
                        cx,
                    )),
            )
            .child(
                segmented_track(cx)
                    .id("battlenet-region-selector")
                    .debug_selector(|| "battlenet-region-selector".into())
                    .flex_wrap()
                    .children(pills),
            )
            .into_any_element()
    }

    fn render_battlenet_local_row(cx: &App) -> AnyElement {
        let scan_btn = CapsuleBtn {
            debug_id: Some("battlenet-scan-local".into()),
            size: Size::Small,
            icon: Some(IconName::RefreshCw),
            on_click: Some(Box::new(|_, window, cx| {
                let Some(port) = irori_ui::store_ports::battlenet_port(cx) else {
                    return;
                };
                let task = irori_ui::run(cx, async move { port.rescan_local().await });
                window
                    .spawn(cx, async move |cx| {
                        let res = task.await;
                        if let Err(e) = cx.update(|window, cx| match res {
                            Ok(true) => {
                                irori_ui::models::refresh_library(false, cx);
                                irori_ui::toast::notify_success(
                                    t("manage.battlenet.local.scan_found"),
                                    window,
                                    cx,
                                );
                            }
                            Ok(false) => {
                                irori_ui::toast::notify_success(
                                    t("manage.battlenet.local.scan_none"),
                                    window,
                                    cx,
                                );
                            }
                            Err(e) => {
                                irori_ui::toast::notify_error(
                                    t("manage.battlenet.local.scan_failed"),
                                    &e,
                                    window,
                                    cx,
                                );
                            }
                        }) {
                            tracing::debug!("Battle.net local scan view closed: {e:#}");
                        }
                    })
                    .detach();
            })),
            ..CapsuleBtn::outline("battlenet-scan-local", t("manage.battlenet.local.scan"))
        };
        let adopt_btn = CapsuleBtn {
            debug_id: Some("battlenet-adopt-prefix".into()),
            size: Size::Small,
            icon: Some(IconName::FolderOpen),
            on_click: Some(Box::new(|_, window, cx| {
                let Some(port) = irori_ui::store_ports::battlenet_port(cx) else {
                    return;
                };
                let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some(t("manage.battlenet.local.adopt_prompt")),
                });
                window
                    .spawn(cx, async move |cx| {
                        let Some(prefix) = rx
                            .await
                            .ok()
                            .and_then(Result::ok)
                            .flatten()
                            .and_then(|paths: Vec<PathBuf>| paths.into_iter().next())
                        else {
                            return;
                        };
                        let task = cx
                            .update(|_, cx| {
                                irori_ui::run(cx, async move { port.adopt_prefix(prefix).await })
                            })
                            .ok();
                        let Some(task) = task else {
                            return;
                        };
                        let res = task.await;
                        if let Err(e) = cx.update(|window, cx| match res {
                            Ok(0) => {
                                irori_ui::toast::notify_success(
                                    t("manage.battlenet.local.adopt_none"),
                                    window,
                                    cx,
                                );
                            }
                            Ok(1) => {
                                irori_ui::models::refresh_library(false, cx);
                                irori_ui::toast::notify_success(
                                    t("manage.battlenet.local.adopt_done_one"),
                                    window,
                                    cx,
                                );
                            }
                            Ok(count) => {
                                irori_ui::models::refresh_library(false, cx);
                                irori_ui::toast::notify_success(
                                    t_args(
                                        "manage.battlenet.local.adopt_done_other",
                                        &[("count", &count.to_string())],
                                    ),
                                    window,
                                    cx,
                                );
                            }
                            Err(e) => {
                                irori_ui::toast::notify_error(
                                    t("manage.battlenet.local.adopt_failed"),
                                    &e,
                                    window,
                                    cx,
                                );
                            }
                        }) {
                            tracing::debug!("Battle.net prefix adopt view closed: {e:#}");
                        }
                    })
                    .detach();
            })),
            ..CapsuleBtn::outline("battlenet-adopt-prefix", t("manage.battlenet.local.adopt"))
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
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .child(t("manage.battlenet.local.label")),
                    )
                    .child(info_tip(
                        "battlenet-local-tip",
                        t("manage.battlenet.local.tip"),
                        cx,
                    )),
            )
            .child(
                h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .flex_shrink_0()
                    .child(scan_btn)
                    .child(adopt_btn),
            )
            .into_any_element()
    }

    fn render_battlenet_services_row(
        &self,
        signed_in_slot: Option<String>,
        app: &irori_settings_schema::AppSettings,
        authorized: bool,
        cx: &App,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let radius = cx.theme().radius;
        let enabled = app.battlenet_services;
        let online = self.online;
        let toggle_slot = signed_in_slot.clone();
        let authorize_slot = signed_in_slot;

        let switch_el = div()
            .debug_selector(|| "battlenet-services-switch".into())
            .flex_shrink_0()
            .child(
                Switch::new("battlenet-services-switch")
                    .checked(enabled)
                    .on_click(move |val, window, cx| {
                        let on = *val;
                        backend_op(cx, move |b| {
                            b.settings.update_app(|s| {
                                s.battlenet_services = on;
                                if !on {
                                    s.battlenet_friends = false;
                                }
                            });
                        });
                        if on && online && toggle_slot.is_some() {
                            crate::login::open_battlenet_services_login_dialog(
                                toggle_slot.clone(),
                                window,
                                cx,
                            );
                        }
                    }),
            );

        let warning = h_flex()
            .id("battlenet-services-warning")
            .debug_selector(|| "battlenet-services-warning".into())
            .w_full()
            .items_start()
            .gap_2()
            .p_2p5()
            .rounded(radius)
            .bg(c.warning.opacity(0.08))
            .border_1()
            .border_color(c.warning.opacity(0.32))
            .child(icon_halo(
                IconName::TriangleAlert,
                c.warning,
                rems(1.35),
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(c.muted)
                    .child(t("manage.battlenet.services.warning")),
            );

        let authorize_row = enabled.then(|| {
            let btn_label = if authorized {
                t("manage.battlenet.services.reauthorize")
            } else {
                t("manage.battlenet.services.authorize")
            };
            let btn = CapsuleBtn {
                debug_id: Some("battlenet-services-authorize".into()),
                size: Size::Small,
                icon: Some(IconName::KeyRound),
                disabled: !online,
                on_click: Some(Box::new(move |_, window, cx| {
                    crate::login::open_battlenet_services_login_dialog(
                        authorize_slot.clone(),
                        window,
                        cx,
                    );
                })),
                ..if authorized {
                    CapsuleBtn::ghost("battlenet-services-authorize", btn_label)
                } else {
                    CapsuleBtn::outline("battlenet-services-authorize", btn_label)
                }
            };
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(if authorized {
                    div()
                        .debug_selector(|| "battlenet-services-authorized".into())
                        .child(status_pill(
                            t("manage.battlenet.services.authorized"),
                            StatusTone::Connected,
                            cx,
                        ))
                        .into_any_element()
                } else {
                    div().into_any_element()
                })
                .child(btn)
                .into_any_element()
        });

        v_flex()
            .w_full()
            .gap_2p5()
            .px_3p5()
            .py_3()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .child(t("manage.battlenet.services.label")),
                            )
                            .child(info_tip(
                                "battlenet-services-tip",
                                t("manage.battlenet.services.tip"),
                                cx,
                            )),
                    )
                    .child(switch_el),
            )
            .child(warning)
            .when_some(authorize_row, |col, row| col.child(row))
            .into_any_element()
    }

    fn render_battlenet_friends_row(
        app: &irori_settings_schema::AppSettings,
        authorized: bool,
        cx: &App,
    ) -> AnyElement {
        let services_on = app.battlenet_services;
        let checked = services_on && app.battlenet_friends;
        let can_open_friends = checked && authorized;

        let switch_inner = div()
            .debug_selector(|| "battlenet-friends-switch".into())
            .flex_shrink_0()
            .child(
                Switch::new("battlenet-friends-switch")
                    .checked(checked)
                    .disabled(!services_on)
                    .on_click(move |val, _, cx| {
                        let on = *val;
                        backend_op(cx, move |b| {
                            b.settings.update_app(|s| s.battlenet_friends = on);
                        });
                    }),
            )
            .into_any_element();
        let switch_el = if services_on {
            switch_inner
        } else {
            tip_wrap(
                "battlenet-friends-disabled-tip".into(),
                t("manage.battlenet.friends.tip"),
                switch_inner,
            )
        };

        let open_friends_btn = can_open_friends.then(|| {
            CapsuleBtn {
                debug_id: Some("battlenet-open-friends".into()),
                size: Size::Small,
                icon: Some(IconName::Users),
                on_click: Some(Box::new(|_, window, cx| {
                    irori_ui::hooks::open_friends_dialog(
                        irori_ui::hooks::FriendsSourceKind::BattleNet,
                        window,
                        cx,
                    )
                })),
                ..CapsuleBtn::outline("battlenet-open-friends", t("manage.battlenet.friends.open"))
            }
            .into_any_element()
        });

        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3p5()
            .py_3()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .child(t("manage.battlenet.friends.label")),
                    )
                    .child(info_tip(
                        "battlenet-friends-tip",
                        t("manage.battlenet.friends.tip"),
                        cx,
                    )),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .children(open_friends_btn)
                    .child(switch_el),
            )
            .into_any_element()
    }
}
