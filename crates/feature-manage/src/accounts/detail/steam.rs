//! Steam store detail panel body.

use irori_ui::backend;

use crate::common::{notify_error, notify_info, notify_success, notify_warning};

use super::*;

impl AccountsView {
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
            let mut list = v_flex();
            for (idx, account) in card_data.accounts.iter().enumerate() {
                if idx > 0 {
                    list = list.child(irori_ui::surface::hairline(cx));
                }
                let is_default = effective_default == Some(account.account_id.as_str());
                let auto_switch = several.then(|| remembered.contains(&account.account_id));
                list = list.child(self.render_account(
                    runner,
                    account,
                    several,
                    is_default,
                    auto_switch,
                    cx,
                ));
            }
            list.into_any_element()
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
                        .rounded_full()
                        .icon(IconName::LogIn)
                        .label(t("manage.accounts.login"))
                        .disabled(!self.online)
                        .on_click(|_, window, cx| open_login_dialog(Runner::Steam, window, cx)),
                )
                .into_any_element()
        };

        let steam_optional_summary = (!card_data.accounts.is_empty()).then(|| {
            let total: usize = card_data.accounts.iter().map(|a| a.games).sum();
            let text = match total {
                1 => t("manage.accounts.optional_games_one"),
                n => t_args(
                    "manage.accounts.optional_games_other",
                    &[("count", &n.to_string())],
                ),
            };
            div()
                .px_3p5()
                .py_2()
                .text_xs()
                .text_color(muted)
                .child(text)
        });

        let add_steam_account_btn = (!card_data.disabled && card_data.can_add).then(|| {
            Button::new("add-account")
                .debug_selector(|| "add-account".into())
                .xsmall()
                .outline()
                .rounded_full()
                .icon(IconName::Plus)
                .label(t("manage.accounts.add_account"))
                .disabled(!self.online)
                .on_click(|_, window, cx| {
                    open_account_login_dialog(Runner::Steam, None, window, cx)
                })
        });

        let steam_accounts_card = card(cx)
            .id("steam-accounts-card")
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
            .child(
                v_flex()
                    .w_full()
                    .flex_1()
                    .overflow_hidden()
                    .rounded(radius)
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .child(steam_accounts_body)
                    .when_some(steam_optional_summary, |col, summary| {
                        col.child(irori_ui::surface::hairline(cx)).child(summary)
                    }),
            );

        let steam_dir_for_open = steam_dir.clone();
        let steam_folder_card = card(cx)
            .id("store-install-folder-steam")
            .debug_selector(|| "store-install-folder-steam".into())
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
                            .child(t("manage.accounts.folder.steam_title")),
                    )
                    .child(
                        Button::new("steam-folder-open")
                            .xsmall()
                            .outline()
                            .rounded_full()
                            .icon(IconName::FolderOpen)
                            .label(t("manage.accounts.folder.open"))
                            .on_click(move |_, _, cx| cx.reveal_path(&steam_dir_for_open)),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_1()
                    .items_center()
                    .gap_2p5()
                    .px_3p5()
                    .py_3()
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
            )
            .child(
                h_flex()
                    .w_full()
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
                            .min_w_0()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .child(t("manage.steam.silent_launch.title")),
                            )
                            .child(info_tip(
                                "steam-silent-launch-tip",
                                t("manage.steam.silent_launch.tip"),
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .debug_selector(|| "steam-silent-launch-switch".into())
                            .flex_shrink_0()
                            .child(
                                Switch::new("steam-silent-launch-switch")
                                    .checked(app.steam_silent_launch)
                                    .on_click(|checked, _, cx| {
                                        let on = *checked;
                                        backend_op(cx, move |b| {
                                            b.settings.update_app(|s| s.steam_silent_launch = on);
                                        });
                                    }),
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

        let rescan_btn = div()
            .id(ElementId::Name(
                format!("rescan-tip-{}", runner.id()).into(),
            ))
            .tooltip(move |window, cx| {
                plain_tooltip(t("manage.accounts.rescan_tooltip"), window, cx)
            })
            .child(
                Button::new("rescan")
                    .xsmall()
                    .outline()
                    .rounded_full()
                    .icon(IconName::RefreshCw)
                    .label(t("manage.accounts.rescan"))
                    .loading(refreshing)
                    .disabled(refreshing)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.refresh(runner, STORE_WIDE.to_string(), window, cx)
                    })),
            );

        let local_row = h_flex()
            .w_full()
            .flex_1()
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
                    .min_w_0()
                    .items_center()
                    .gap_2p5()
                    .child(icon_halo(
                        IconName::HardDrive,
                        if found { info_color } else { muted },
                        rems(1.85),
                        cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(muted)
                            .child(local_subtitle),
                    ),
            )
            .when_some(hidden_chip, |row, chip| {
                row.child(div().flex_shrink_0().child(chip))
            });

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
            .child(
                h_flex()
                    .w_full()
                    .min_h(rems(1.6))
                    .flex_wrap()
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
                                    .child(t("manage.steam_collections.title")),
                            )
                            .child(info_tip(
                                "steam-collections-tip",
                                t("manage.steam_collections.tip"),
                                cx,
                            )),
                    )
                    .child(
                        Button::new("steam-collections-import")
                            .debug_selector(|| "steam-collections-import".into())
                            .xsmall()
                            .outline()
                            .rounded_full()
                            .icon(IconName::Download)
                            .label(t("manage.steam_collections.import_now"))
                            .loading(importing_collections)
                            .disabled(importing_collections || !collections_info.steam_found)
                            .on_click(|_, window, cx| {
                                crate::steam_library::import_steam_collections(window, cx);
                            }),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_1()
                    .items_center()
                    .gap_2p5()
                    .px_3p5()
                    .py_3()
                    .rounded(radius)
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .child(icon_halo(
                        IconName::Star,
                        if collections_info.known {
                            info_color
                        } else {
                            muted
                        },
                        rems(1.85),
                        cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(muted)
                            .child(collections_summary),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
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
                            .min_w_0()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .child(t("manage.steam_collections.auto_sync.title")),
                            )
                            .child(info_tip(
                                "steam-collections-auto-sync-tip",
                                t("manage.steam_collections.auto_sync.tip"),
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .debug_selector(|| "steam-collections-auto-sync-switch".into())
                            .flex_shrink_0()
                            .child(
                                Switch::new("steam-collections-auto-sync-switch")
                                    .checked(app.steam_sync_collections)
                                    .on_click(|checked, _, cx| {
                                        let on = *checked;
                                        backend_op(cx, move |b| {
                                            b.settings
                                                .update_app(|s| s.steam_sync_collections = on);
                                        });
                                    }),
                            ),
                    ),
            );

        let local_card = card(cx)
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
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(muted)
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
                    .child(rescan_btn),
            )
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
            .children(client_row);

        v_flex()
            .w_full()
            .gap_4()
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_stretch()
                    .gap_4()
                    .child(div().flex_1().min_w(rems(20.)).child(steam_accounts_card))
                    .child(div().flex_1().min_w(rems(20.)).child(local_card))
                    .child(div().flex_1().min_w(rems(20.)).child(steam_folder_card)),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_stretch()
                    .gap_4()
                    .child(div().flex_1().min_w(rems(20.)).child(collections_card))
                    .when_some(bottle_card, |row, bc| {
                        row.child(div().flex_1().min_w(rems(22.)).child(bc))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w(rems(22.))
                            .child(self.render_aurelia_card(app, cx)),
                    ),
            )
            .into_any_element()
    }
}
