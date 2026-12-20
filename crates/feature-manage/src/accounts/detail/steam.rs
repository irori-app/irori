//! Steam store detail panel body.

use std::time::Duration;

use gpui_kit::{App, Focusable as _};
use irori_ui::backend;
use irori_ui::components::Pill;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::hover_wash;

use crate::common::{
    capsule_input, info_tip, notify_error, notify_info, notify_success, notify_warning,
};

use super::super::widgets::{card_header, card_title, inner_box, inner_row, tip_wrap, toggle_row};
use super::*;

fn steam_info_box(
    leading: AnyElement,
    body: AnyElement,
    trailing: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    inner_row(cx)
        .flex_1()
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2p5()
                .child(leading)
                .child(body),
        )
        .when_some(trailing, |row, el| {
            row.child(div().flex_shrink_0().child(el))
        })
        .into_any_element()
}

/// Debounce delay for persisting typed Steam client flags before blur/Enter.
const STEAM_ARGS_SAVE_DEBOUNCE: Duration = Duration::from_millis(400);

impl AccountsView {
    pub(in crate::accounts) fn sync_steam_client_args(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .steam_client_args
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            return;
        }
        let current = models(cx).settings.read(cx).app.steam_client_args.clone();
        if self.steam_client_args.read(cx).value().as_ref() != current {
            self.steam_client_args
                .update(cx, |s, cx| s.set_value(current, window, cx));
        }
    }

    fn persist_steam_client_args(&self, cx: &mut Context<Self>) {
        let next = self.steam_client_args.read(cx).value().trim().to_string();
        if models(cx).settings.read(cx).app.steam_client_args != next {
            backend_op(cx, move |b| {
                b.settings.update_app(|s| s.steam_client_args = next)
            });
        }
    }

    pub(in crate::accounts) fn commit_steam_client_args(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.steam_client_args_debounce = None;
        let next = self.steam_client_args.read(cx).value().trim().to_string();
        if self.steam_client_args.read(cx).value().as_ref() != next {
            self.steam_client_args
                .update(cx, |s, cx| s.set_value(next.clone(), window, cx));
        }
        self.persist_steam_client_args(cx);
    }

    pub(in crate::accounts) fn on_steam_client_args_changed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.steam_client_args.read(cx).value().trim().is_empty() {
            self.steam_client_args_debounce = None;
            self.persist_steam_client_args(cx);
            return;
        }
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(STEAM_ARGS_SAVE_DEBOUNCE)
                .await;
            if let Err(e) = this.update(cx, |this, cx| {
                this.steam_client_args_debounce = None;
                this.persist_steam_client_args(cx);
            }) {
                tracing::debug!("skipped debounced Steam args save after unmount: {e:#}");
            }
        });
        self.steam_client_args_debounce = Some(task);
    }

    fn render_steam_launch_controls(
        &self,
        app: &irori_core::AppSettings,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let hover_bg = hover_wash(cx);
        let flag_count = irori_core::process::split_args(&app.steam_client_args).len();
        let active_badge = match flag_count {
            0 => None,
            1 => Some(t("manage.steam.client_args.active_one")),
            n => Some(t_args(
                "manage.steam.client_args.active_other",
                &[("count", &n.to_string())],
            )),
        };
        let chevron = if self.steam_flags_open {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };

        v_flex()
            .w_full()
            .gap_3()
            .child(toggle_row(
                ("steam-silent-launch-switch", "steam-silent-launch-tip"),
                (
                    t("manage.steam.silent_launch.title"),
                    t("manage.steam.silent_launch.tip"),
                ),
                app.steam_silent_launch,
                (true, true),
                Box::new(|val, _, cx| {
                    let on = *val;
                    backend_op(cx, move |b| {
                        b.settings.update_app(|s| s.steam_silent_launch = on);
                    });
                }),
                cx,
            ))
            .child(toggle_row(
                ("steam-china-switch", "steam-china-tip"),
                (t("manage.steam.china.title"), t("manage.steam.china.tip")),
                app.steam_china,
                (true, true),
                Box::new(|val, _, cx| {
                    let on = *val;
                    backend_op(cx, move |b| {
                        b.settings.update_app(|s| s.steam_china = on);
                    });
                }),
                cx,
            ))
            .child(
                inner_box(cx)
                    .child(
                        h_flex()
                            .id("steam-client-args-toggle")
                            .debug_selector(|| "steam-client-args-toggle".into())
                            .keyboard_focusable(cx)
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .px_3p5()
                            .py_2p5()
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.steam_flags_open = !this.steam_flags_open;
                                cx.notify();
                            }))
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        Icon::new(chevron)
                                            .xsmall()
                                            .text_color(c.muted)
                                            .flex_shrink_0(),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_medium()
                                            .text_color(c.muted)
                                            .min_w_0()
                                            .truncate()
                                            .child(t("manage.steam.client_args.title")),
                                    )
                                    .child(info_tip(
                                        "steam-client-args-tip",
                                        t("manage.steam.client_args.tip"),
                                        cx,
                                    )),
                            )
                            .when_some(active_badge, |row, label| {
                                row.child(
                                    div()
                                        .id("steam-client-args-active-badge")
                                        .debug_selector(|| "steam-client-args-active-badge".into())
                                        .flex_shrink_0()
                                        .child(Pill::neutral(label)),
                                )
                            }),
                    )
                    .when(self.steam_flags_open, |box_el| {
                        box_el.child(
                            div()
                                .id("steam-client-args-input")
                                .debug_selector(|| "steam-client-args-input".into())
                                .w_full()
                                .px_3p5()
                                .pb_3()
                                .pt_1()
                                .child(capsule_input(
                                    &self.steam_client_args,
                                    None,
                                    true,
                                    true,
                                    window,
                                    cx,
                                )),
                        )
                    }),
            )
            .into_any_element()
    }

    /// Refresh Steam (local files and signed-in accounts) and immediately pull
    /// total playtime and last-played timestamps into Irori.
    pub(super) fn sync_steam_playtime(
        &mut self,
        has_full_library: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.syncing_steam_playtime {
            return;
        }
        let b = backend(cx);
        if b.settings.app().disable_playtime_sync {
            notify_warning(t("manage.steam.playtime_sync.disabled"), window, cx);
            return;
        }
        self.syncing_steam_playtime = true;
        cx.notify();
        let task = irori_ui::run(
            cx,
            async move { b.sync_store_playtime_now(Runner::Steam).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.syncing_steam_playtime = false;
                match result {
                    Ok(report) => {
                        let updated = report.updated_games();
                        if updated == 1 {
                            notify_success(t("manage.steam.playtime_sync.done_one"), window, cx);
                        } else if updated > 1 {
                            notify_success(
                                t_args(
                                    "manage.steam.playtime_sync.done_other",
                                    &[("count", &updated.to_string())],
                                ),
                                window,
                                cx,
                            );
                        } else if !has_full_library {
                            notify_info(
                                t("manage.steam.playtime_sync.up_to_date_local"),
                                window,
                                cx,
                            );
                        } else {
                            notify_success(t("manage.steam.playtime_sync.up_to_date"), window, cx);
                        }
                    }
                    Err(e) => {
                        notify_error(t("manage.steam.playtime_sync.failed"), &e, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_steam_detail_body(
        &self,
        card_data: &StoreCard,
        app: &irori_core::AppSettings,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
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
            let mut rows: Vec<AnyElement> = card_data
                .accounts
                .iter()
                .map(|account| {
                    let is_default = effective_default == Some(account.account_id.as_str());
                    let auto_switch = several.then(|| remembered.contains(&account.account_id));
                    self.render_account(runner, account, several, is_default, auto_switch, cx)
                })
                .collect();
            let total: usize = card_data.accounts.iter().map(|a| a.games).sum();
            let summary = match total {
                1 => t("manage.accounts.optional_games_one"),
                n => t_args(
                    "manage.accounts.optional_games_other",
                    &[("count", &n.to_string())],
                ),
            };
            rows.push(
                div()
                    .px_3p5()
                    .py_2()
                    .text_xs()
                    .text_color(c.muted)
                    .child(summary)
                    .into_any_element(),
            );
            divided_stack(rows, cx)
        } else {
            h_flex()
                .w_full()
                .flex_1()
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
                        .text_xs()
                        .text_color(c.muted)
                        .child(t_args(
                            "manage.accounts.optional_login_hint",
                            &[("store", runner.store_name())],
                        )),
                )
                .child(CapsuleBtn {
                    icon: Some(IconName::LogIn),
                    disabled: !self.online,
                    on_click: Some(Box::new(|_, window, cx| {
                        open_login_dialog(Runner::Steam, window, cx)
                    })),
                    ..CapsuleBtn::outline("steam-account-login", t("manage.accounts.login"))
                })
                .into_any_element()
        };

        let add_steam_account_btn = (!card_data.disabled && card_data.can_add).then(|| {
            CapsuleBtn {
                debug_id: Some("add-account".into()),
                size: Size::XSmall,
                icon: Some(IconName::Plus),
                disabled: !self.online,
                on_click: Some(Box::new(|_, window, cx| {
                    open_account_login_dialog(Runner::Steam, None, window, cx)
                })),
                ..CapsuleBtn::outline("add-account", t("manage.accounts.add_account"))
            }
            .into_any_element()
        });

        let steam_accounts_card = card(cx)
            .id("steam-accounts-card")
            .h_full()
            .p_4()
            .gap_3()
            .child(card_header(
                card_title(
                    t("manage.accounts.steam_account_title"),
                    Some((
                        "steam-account-tip".into(),
                        t("manage.accounts.steam_account_tip"),
                    )),
                    cx,
                ),
                add_steam_account_btn,
            ))
            .child(inner_box(cx).child(steam_accounts_body));

        let steam_dir_for_open = steam_dir.clone();
        let steam_folder_card = card(cx)
            .id("store-install-folder-steam")
            .debug_selector(|| "store-install-folder-steam".into())
            .h_full()
            .p_4()
            .gap_3()
            .child(card_header(
                card_title(t("manage.accounts.folder.steam_title"), None, cx),
                Some(
                    CapsuleBtn {
                        size: Size::XSmall,
                        icon: Some(IconName::FolderOpen),
                        on_click: Some(Box::new(move |_, _, cx| {
                            cx.reveal_path(&steam_dir_for_open)
                        })),
                        ..CapsuleBtn::outline("steam-folder-open", t("manage.accounts.folder.open"))
                    }
                    .into_any_element(),
                ),
            ))
            .child(steam_info_box(
                Icon::new(IconName::FolderOpen)
                    .small()
                    .text_color(c.muted)
                    .flex_shrink_0()
                    .into_any_element(),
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
                            .text_color(c.muted)
                            .child(t("manage.accounts.folder.steam_source")),
                    )
                    .into_any_element(),
                None,
                cx,
            ))
            .child(self.render_steam_launch_controls(app, window, cx));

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
                .child(Pill::neutral(chip_label).icon(IconName::Info))
                .into_any_element()
        });

        let rescan_btn = tip_wrap(
            format!("rescan-tip-{}", runner.id()).into(),
            t("manage.accounts.rescan_tooltip"),
            CapsuleBtn {
                size: Size::XSmall,
                icon: Some(IconName::RefreshCw),
                loading: refreshing,
                disabled: refreshing,
                on_click: Some(Box::new(cx.listener(move |this, _, window, cx| {
                    this.refresh(runner, STORE_WIDE.to_string(), window, cx)
                }))),
                ..CapsuleBtn::outline("rescan", t("manage.accounts.rescan"))
            }
            .into_any_element(),
        );

        let local_row = steam_info_box(
            icon_halo(
                IconName::HardDrive,
                if found { c.info } else { c.muted },
                rems(1.85),
                cx,
            )
            .into_any_element(),
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(c.muted)
                .child(local_subtitle)
                .into_any_element(),
            hidden_chip,
            cx,
        );

        let reading = self.steam_ops.read(cx).reading;
        let client_row = card_data
            .steam_client
            .as_ref()
            .filter(|s| s.steam_found)
            .map(|s| crate::steam_library::render_section(s, reading, cx));
        let bottle_card = super::steam_bottle::bottle_card_visible(cfg!(target_os = "macos"))
            .then(|| self.render_steam_bottle_card(app, cx));
        let importing_collections = self.steam_ops.read(cx).importing_collections;
        let collections_info = crate::steam_library::steam_collections_info(cx).unwrap_or_default();
        let collections_summary = crate::steam_library::collections_summary_text(&collections_info);

        let collections_card = card(cx)
            .id("steam-collections-card")
            .debug_selector(|| "steam-collections-card".into())
            .h_full()
            .p_4()
            .gap_3()
            .child(card_header(
                card_title(
                    t("manage.steam_collections.title"),
                    Some((
                        "steam-collections-tip".into(),
                        t("manage.steam_collections.tip"),
                    )),
                    cx,
                ),
                Some(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .children(crate::steam_collections_popover::render_remove_popover(cx))
                        .child(crate::steam_collections_popover::render_import_popover(
                            &collections_info,
                            importing_collections,
                            cx,
                        ))
                        .into_any_element(),
                ),
            ))
            .child(steam_info_box(
                icon_halo(
                    IconName::Star,
                    if collections_info.known {
                        c.info
                    } else {
                        c.muted
                    },
                    rems(1.85),
                    cx,
                )
                .into_any_element(),
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(c.muted)
                    .child(collections_summary)
                    .into_any_element(),
                None,
                cx,
            ))
            .child(toggle_row(
                (
                    "steam-collections-auto-sync-switch",
                    "steam-collections-auto-sync-tip",
                ),
                (
                    t("manage.steam_collections.auto_sync.title"),
                    t("manage.steam_collections.auto_sync.tip"),
                ),
                app.steam_sync_collections,
                (true, true),
                Box::new(|val, _, cx| {
                    let on = *val;
                    backend_op(cx, move |b| {
                        b.settings.update_app(|s| s.steam_sync_collections = on);
                    });
                }),
                cx,
            ));

        let local_card = card(cx)
            .h_full()
            .p_4()
            .gap_3()
            .child(card_header(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(card_title(
                        t("manage.accounts.local_source_title"),
                        None,
                        cx,
                    ))
                    .when_some(local_count_label, |row, count| {
                        row.child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(c.info)
                                .child(count),
                        )
                    })
                    .into_any_element(),
                Some(rescan_btn),
            ))
            .children(card_data.steam_waiting.clone().map(|text| {
                h_flex()
                    .debug_selector(|| "steam-shortcuts-waiting".into())
                    .gap_2()
                    .min_w_0()
                    .text_xs()
                    .text_color(c.muted)
                    .child(Icon::new(IconName::Clock).xsmall())
                    .child(div().min_w_0().child(text))
            }))
            .child(local_row)
            .children(client_row);

        let cell = |min_rem: f32, el: AnyElement| div().flex_1().min_w(rems(min_rem)).child(el);
        v_flex()
            .w_full()
            .gap_4()
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_stretch()
                    .gap_4()
                    .child(cell(20., steam_accounts_card.into_any_element()))
                    .child(cell(20., local_card.into_any_element()))
                    .child(cell(20., steam_folder_card.into_any_element())),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_stretch()
                    .gap_4()
                    .child(cell(20., collections_card.into_any_element()))
                    .when_some(bottle_card, |row, bc| row.child(cell(22., bc)))
                    .child(cell(22., self.render_aurelia_card(app, cx))),
            )
            .into_any_element()
    }
}
