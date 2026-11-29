//! Step 2 of first-run onboarding ("Bring in your games"): detected launchers
//! for 1-click import, Steam with local detection status, all stores shown
//! directly (with 1-click enable + sign-in for opt-in stores), and an
//! emulation/ROM setup shortcut.

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div,
};
use irori_core::Runner;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::launchers::{Launcher, import_status};
use super::{
    ImportState, OnboardingView, import_summary_lines, signed_in_display_name, store_is_signed_in,
};
use crate::accounts::{AccountSection, StoreCard, classify_card, set_store_enabled, store_icon};
use crate::common::backend_op;
use crate::login::open_login_dialog;

impl OnboardingView {
    fn render_heroic_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, border, bg, secondary, primary, radius) = (
            theme.muted_foreground,
            theme.border,
            theme.background,
            theme.secondary,
            theme.primary,
            theme.radius,
        );
        let right_action: Option<AnyElement> = match &self.import {
            ImportState::Idle | ImportState::Running => Some(
                Button::new("import")
                    .small()
                    .primary()
                    .icon(IconName::Import)
                    .label(t("manage.onboarding.import.run"))
                    .loading(matches!(self.import, ImportState::Running))
                    .on_click(cx.listener(|this, _, window, cx| this.run_import(window, cx)))
                    .into_any_element(),
            ),
            ImportState::Done(_) => Some(
                Tag::success()
                    .xsmall()
                    .child(t("manage.onboarding.import.done"))
                    .into_any_element(),
            ),
            ImportState::Failed(_) => None,
        };
        let extra: Option<AnyElement> = match &self.import {
            ImportState::Idle | ImportState::Running => None,
            ImportState::Done(summary) => {
                let lines = import_summary_lines(summary);
                let text = if lines.is_empty() {
                    t("manage.onboarding.import.nothing").to_string()
                } else {
                    lines.join(" · ")
                };
                Some(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(text)
                        .into_any_element(),
                )
            }
            ImportState::Failed(message) => Some(
                v_flex()
                    .gap_2()
                    .child(
                        Alert::error("import-failed", message.clone())
                            .title(t("manage.onboarding.import.failed")),
                    )
                    .child(
                        div().child(
                            Button::new("import-retry")
                                .small()
                                .label(t("manage.onboarding.import.retry"))
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.run_import(window, cx)),
                                ),
                        ),
                    )
                    .into_any_element(),
            ),
        };
        v_flex()
            .gap_2()
            .p_3()
            .rounded(radius)
            .border_1()
            .border_color(primary.opacity(0.4))
            .bg(secondary)
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_start()
                            .gap_2p5()
                            .child(
                                div()
                                    .p_2()
                                    .rounded(radius)
                                    .bg(bg)
                                    .border_1()
                                    .border_color(border)
                                    .flex_shrink_0()
                                    .child(Icon::new(IconName::Import).small().text_color(primary)),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .child(t("manage.onboarding.import.title")),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .child(t("manage.onboarding.import.description")),
                                    ),
                            ),
                    )
                    .when_some(right_action, |row, act| {
                        row.child(div().flex_shrink_0().child(act))
                    }),
            )
            .children(extra)
            .into_any_element()
    }

    fn render_launcher_row(&self, launcher: Launcher, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.launchers.state(launcher) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let view = cx.entity().downgrade();
        let status = import_status(launcher, state, move |window, cx| {
            let _ = view.update(cx, |this, cx| {
                this.run_launcher_import(launcher, window, cx)
            });
        });
        v_flex()
            .gap_2()
            .p_3()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                h_flex()
                    .gap_2p5()
                    .items_start()
                    .child(launcher.icon().small().text_color(muted))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(div().text_sm().font_semibold().child(t_args(
                                "manage.onboarding.launcher.title",
                                &[("launcher", launcher.name())],
                            )))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(launcher.description()),
                            ),
                    ),
            )
            .child(div().child(status))
            .into_any_element()
    }

    fn render_detected_launchers(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.heroic && self.launchers.entries.is_empty() {
            return None;
        }
        let mut items: Vec<AnyElement> = Vec::new();
        if self.heroic {
            items.push(self.render_heroic_row(cx));
        }
        for (launcher, _) in &self.launchers.entries {
            items.push(self.render_launcher_row(*launcher, cx));
        }
        Some(v_flex().gap_2p5().children(items).into_any_element())
    }

    fn render_steam_row(
        &self,
        card: &StoreCard,
        online: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (fg, muted, border, bg, secondary, success, radius) = (
            theme.foreground,
            theme.muted_foreground,
            theme.border,
            theme.background,
            theme.secondary,
            theme.success,
            theme.radius,
        );
        let reading = self.steam_ops.read(cx).reading;
        let client = card.steam_client.as_ref();
        let client_loaded = client.filter(|c| c.read_at.is_some());
        let steam_found = client.is_some_and(|c| c.steam_found);
        let suggest_client = client.is_some_and(|c| c.suggest());
        let signed_in = store_is_signed_in(card);
        let local_active = card.steam_local && (card.user.is_some() || steam_found);
        let is_connected = signed_in || local_active;
        let disconnecting = self.disconnecting.contains(&Runner::Steam) || self.disconnecting_all;

        let status_badge: AnyElement = if signed_in {
            div()
                .debug_selector(|| "onboarding-steam-signed-in".into())
                .child(
                    Tag::success()
                        .xsmall()
                        .child(t("manage.onboarding.stores.signed_in")),
                )
                .into_any_element()
        } else if let Some(loaded) = client_loaded {
            let label = match loaded.games {
                1 => t("manage.onboarding.sources.steam_badge_games_one"),
                n => t_args(
                    "manage.onboarding.sources.steam_badge_games_other",
                    &[("count", &n.to_string())],
                ),
            };
            Tag::success().xsmall().child(label).into_any_element()
        } else if local_active {
            Tag::success()
                .xsmall()
                .child(t("manage.onboarding.sources.steam_badge_installed"))
                .into_any_element()
        } else {
            Tag::secondary()
                .xsmall()
                .child(t("manage.onboarding.sources.steam_badge_off"))
                .into_any_element()
        };

        let detail = if signed_in {
            signed_in_display_name(card)
                .map(SharedString::from)
                .unwrap_or_else(|| t("manage.onboarding.stores.signed_in"))
        } else if !card.steam_local {
            t("manage.onboarding.sources.steam_opt_in")
        } else if let Some(loaded) = client_loaded {
            match loaded.games {
                1 => t("manage.onboarding.sources.steam_client_loaded_one"),
                n => t_args(
                    "manage.onboarding.sources.steam_client_loaded_other",
                    &[("count", &n.to_string())],
                ),
            }
        } else if local_active {
            t("manage.onboarding.sources.steam_local")
        } else {
            t("manage.onboarding.sources.steam_not_found")
        };

        let disconnect_steam = Button::new("onboarding-disconnect-steam")
            .debug_selector(|| "onboarding-disconnect-steam".into())
            .xsmall()
            .ghost()
            .icon(IconName::Unlink)
            .label(t("manage.accounts.disconnect"))
            .loading(disconnecting)
            .disabled(disconnecting)
            .on_click(
                cx.listener(|this, _, window, cx| this.disconnect_store(Runner::Steam, window, cx)),
            );

        let action: AnyElement = if signed_in {
            h_flex()
                .gap_1p5()
                .items_center()
                .flex_shrink_0()
                .child(disconnect_steam)
                .into_any_element()
        } else if !card.steam_local {
            h_flex()
                .gap_1p5()
                .items_center()
                .flex_shrink_0()
                .child(
                    Button::new("onboarding-steam-connect")
                        .debug_selector(|| "onboarding-steam-connect".into())
                        .small()
                        .outline()
                        .label(t("manage.onboarding.sources.steam_read_client"))
                        .loading(reading)
                        .disabled(reading)
                        .on_click(|_, window, cx| crate::open_steam_library_dialog(window, cx)),
                )
                .child(
                    Button::new("login-steam")
                        .debug_selector(|| "login-steam".into())
                        .small()
                        .label(t("manage.onboarding.stores.login"))
                        .disabled(!online)
                        .on_click(|_, window, cx| open_login_dialog(Runner::Steam, window, cx)),
                )
                .into_any_element()
        } else {
            h_flex()
                .gap_1p5()
                .items_center()
                .flex_shrink_0()
                .when(suggest_client, |row| {
                    row.child(
                        Button::new("onboarding-steam-client")
                            .debug_selector(|| "onboarding-steam-client".into())
                            .small()
                            .outline()
                            .label(t("manage.onboarding.sources.steam_read_client"))
                            .loading(reading)
                            .disabled(reading)
                            .on_click(|_, window, cx| crate::open_steam_library_dialog(window, cx)),
                    )
                })
                .child(
                    Button::new("login-steam")
                        .debug_selector(|| "login-steam".into())
                        .small()
                        .label(t("manage.onboarding.stores.login"))
                        .disabled(!online)
                        .on_click(|_, window, cx| open_login_dialog(Runner::Steam, window, cx)),
                )
                .when(local_active, |row| row.child(disconnect_steam))
                .into_any_element()
        };

        v_flex()
            .gap_2()
            .p_3p5()
            .rounded(radius)
            .border_1()
            .border_color(if is_connected {
                success.opacity(0.4)
            } else {
                border
            })
            .bg(bg)
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2p5()
                            .child(
                                div()
                                    .w_8()
                                    .h_8()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(radius)
                                    .bg(secondary)
                                    .border_1()
                                    .border_color(border)
                                    .flex_shrink_0()
                                    .child(store_icon(Runner::Steam).small().text_color(fg)),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(Runner::Steam.store_name()),
                            )
                            .child(status_badge),
                    )
                    .child(action),
            )
            .child(div().text_xs().text_color(muted).child(detail))
            .into_any_element()
    }

    fn render_store_row(
        &self,
        card: &StoreCard,
        online: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (muted, border, bg, secondary, success, radius) = (
            theme.muted_foreground,
            theme.border,
            theme.background,
            theme.secondary,
            theme.success,
            theme.radius,
        );
        let runner = card.runner;
        let signed_in = store_is_signed_in(card);
        let user = signed_in_display_name(card);
        let disconnecting = self.disconnecting.contains(&runner) || self.disconnecting_all;
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_2p5()
            .p_3()
            .items_center()
            .justify_between()
            .rounded(radius)
            .border_1()
            .border_color(if signed_in {
                success.opacity(0.4)
            } else {
                border
            })
            .bg(bg)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2p5()
                    .items_center()
                    .child(
                        div()
                            .w_8()
                            .h_8()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(radius)
                            .bg(secondary)
                            .border_1()
                            .border_color(border)
                            .flex_shrink_0()
                            .child(store_icon(runner).small().text_color(muted)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .truncate()
                                    .child(runner.store_name()),
                            )
                            .when_some(user, |this, u| {
                                this.child(div().text_xs().text_color(success).truncate().child(u))
                            }),
                    ),
            )
            .child(if signed_in {
                let id = format!("onboarding-disconnect-{}", runner.id());
                Button::new(SharedString::from(id.clone()))
                    .debug_selector(move || id.clone())
                    .xsmall()
                    .ghost()
                    .icon(IconName::Unlink)
                    .label(t("manage.accounts.disconnect"))
                    .loading(disconnecting)
                    .disabled(disconnecting)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.disconnect_store(runner, window, cx)
                    }))
                    .into_any_element()
            } else {
                Button::new(SharedString::from(format!("login-{}", runner.id())))
                    .debug_selector(move || format!("login-{}", runner.id()))
                    .small()
                    .outline()
                    .label(t("manage.onboarding.stores.login"))
                    .disabled(!online)
                    .on_click(move |_, window, cx| open_login_dialog(runner, window, cx))
                    .into_any_element()
            })
            .into_any_element()
    }

    fn render_opt_in_store_row(&self, card: &StoreCard, online: bool, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let (muted, border, bg, secondary, radius) = (
            theme.muted_foreground,
            theme.border,
            theme.background,
            theme.secondary,
            theme.radius,
        );
        let runner = card.runner;
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_2p5()
            .p_3()
            .items_center()
            .justify_between()
            .rounded(radius)
            .border_1()
            .border_color(border)
            .bg(bg)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2p5()
                    .items_center()
                    .child(
                        div()
                            .w_8()
                            .h_8()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(radius)
                            .bg(secondary)
                            .border_1()
                            .border_color(border)
                            .flex_shrink_0()
                            .child(store_icon(runner).small().text_color(muted)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .truncate()
                                    .child(runner.store_name()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(t("manage.accounts.optional_badge")),
                            ),
                    ),
            )
            .child(
                Button::new(SharedString::from(format!("enable-login-{}", runner.id())))
                    .debug_selector(move || format!("enable-login-{}", runner.id()))
                    .small()
                    .outline()
                    .label(t("manage.onboarding.sources.enable_login"))
                    .disabled(!online)
                    .on_click(move |_, window, cx: &mut App| {
                        backend_op(cx, move |b| {
                            b.settings
                                .update_app(|app| set_store_enabled(app, runner, true));
                        });
                        open_login_dialog(runner, window, cx);
                    }),
            )
            .into_any_element()
    }

    fn render_emulation_section(&self, cx: &App) -> AnyElement {
        let theme = cx.theme();
        if self.rom_systems == 0 {
            return h_flex()
                .gap_3()
                .pt_3()
                .items_center()
                .border_t_1()
                .border_color(theme.border)
                .child(Icon::new(IconName::Joystick).text_color(theme.muted_foreground))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .child(t("manage.found.emulation.title")),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(t("manage.onboarding.sources.emulation_hint")),
                        ),
                )
                .child(
                    Button::new("onboarding-emulation-setup")
                        .debug_selector(|| "onboarding-emulation-setup".into())
                        .small()
                        .outline()
                        .icon(IconName::FolderPlus)
                        .label(t("manage.onboarding.sources.emulation_setup"))
                        .on_click(|_, window, cx| crate::open_emulation_setup(window, cx)),
                )
                .into_any_element();
        }
        let detail = if self.rom_systems == 1 {
            t("manage.rom_sources.found_one")
        } else {
            t_args(
                "manage.rom_sources.found_other",
                &[("count", &self.rom_systems.to_string())],
            )
        };
        h_flex()
            .gap_3()
            .p_3()
            .items_center()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(Icon::new(IconName::Joystick).text_color(theme.muted_foreground))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .child(t("manage.found.emulation.title")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(detail),
                    ),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .flex_shrink_0()
                    .child(
                        Button::new("onboarding-roms")
                            .debug_selector(|| "onboarding-roms".into())
                            .small()
                            .outline()
                            .label(t("manage.rom_sources.review"))
                            .on_click(|_, window, cx| {
                                crate::emulators::open_rom_sources_dialog(window, cx)
                            }),
                    )
                    .child(
                        Button::new("onboarding-emulation-setup")
                            .debug_selector(|| "onboarding-emulation-setup".into())
                            .small()
                            .ghost()
                            .label(t("manage.onboarding.sources.emulation_setup"))
                            .on_click(|_, window, cx| crate::open_emulation_setup(window, cx)),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_sources(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let online = models(cx).accounts.read(cx).online;
        let steam = self
            .stores
            .iter()
            .find(|s| s.runner == Runner::Steam && !s.disabled)
            .map(|s| self.render_steam_row(s, online, cx));
        let mut store_tiles: Vec<AnyElement> = self
            .stores
            .iter()
            .filter(|s| s.runner != Runner::Steam && !s.disabled)
            .map(|s| self.render_store_row(s, online, cx))
            .collect();
        store_tiles.extend(
            self.stores
                .iter()
                .filter(|s| s.disabled)
                .map(|s| self.render_opt_in_store_row(s, online, cx)),
        );
        let mut store_grid_rows: Vec<AnyElement> = Vec::new();
        let mut iter = store_tiles.into_iter();
        while let Some(first) = iter.next() {
            let row = match iter.next() {
                Some(second) => h_flex().w_full().gap_2p5().child(first).child(second),
                None => h_flex()
                    .w_full()
                    .gap_2p5()
                    .child(first)
                    .child(div().flex_1()),
            };
            store_grid_rows.push(row.into_any_element());
        }
        let connected_runners: Vec<Runner> = self
            .stores
            .iter()
            .filter(|s| classify_card(s) == AccountSection::Connected)
            .map(|s| s.runner)
            .collect();
        let detected_launchers = self.render_detected_launchers(cx);
        let emulation = self.render_emulation_section(cx);

        v_flex()
            .gap_3p5()
            .child(
                h_flex()
                    .items_start()
                    .justify_between()
                    .gap_2()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .text_xl()
                                    .font_semibold()
                                    .child(t("manage.onboarding.stores.title")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(t("manage.onboarding.stores.description")),
                            ),
                    )
                    .when(!connected_runners.is_empty(), |row| {
                        let runners = connected_runners.clone();
                        row.child(
                            Button::new("onboarding-disconnect-all")
                                .debug_selector(|| "onboarding-disconnect-all".into())
                                .xsmall()
                                .outline()
                                .icon(IconName::Unlink)
                                .label(t("manage.accounts.disconnect_all"))
                                .loading(self.disconnecting_all)
                                .disabled(self.disconnecting_all)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.disconnect_all_stores(runners.clone(), window, cx)
                                })),
                        )
                    }),
            )
            .when(!online, |this| {
                this.child(Alert::warning(
                    "onboarding-offline",
                    t("manage.onboarding.stores.offline"),
                ))
            })
            .children(detected_launchers)
            .children(steam)
            .when(!store_grid_rows.is_empty(), |col| {
                col.child(v_flex().gap_2p5().children(store_grid_rows))
            })
            .child(emulation)
            .into_any_element()
    }
}
