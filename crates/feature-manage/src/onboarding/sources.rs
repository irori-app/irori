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
use crate::accounts::{StoreCard, set_store_enabled, store_icon};
use crate::common::backend_op;
use crate::login::open_login_dialog;

impl OnboardingView {
    fn render_heroic_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let status: AnyElement = match &self.import {
            ImportState::Idle | ImportState::Running => Button::new("import")
                .small()
                .primary()
                .icon(IconName::Import)
                .label(t("manage.onboarding.import.run"))
                .loading(matches!(self.import, ImportState::Running))
                .on_click(cx.listener(|this, _, window, cx| this.run_import(window, cx)))
                .into_any_element(),
            ImportState::Done(summary) => {
                let lines = import_summary_lines(summary);
                if lines.is_empty() {
                    Alert::info("import-done", t("manage.onboarding.import.nothing"))
                        .into_any_element()
                } else {
                    Alert::success("import-done", lines.join("\n"))
                        .title(t("manage.onboarding.import.done"))
                        .into_any_element()
                }
            }
            ImportState::Failed(message) => v_flex()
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
        };
        v_flex()
            .gap_2()
            .child(
                v_flex()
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
            )
            .child(div().child(status))
            .into_any_element()
    }

    fn render_launcher_row(&self, launcher: Launcher, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.launchers.state(launcher) else {
            return div().into_any_element();
        };
        let muted = cx.theme().muted_foreground;
        let view = cx.entity().downgrade();
        let status = import_status(launcher, state, move |window, cx| {
            let _ = view.update(cx, |this, cx| {
                this.run_launcher_import(launcher, window, cx)
            });
        });
        v_flex()
            .gap_2()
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
        let theme = cx.theme();
        Some(
            v_flex()
                .gap_3()
                .p_3()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(theme.muted_foreground)
                        .child(t("manage.onboarding.sources.launchers_title")),
                )
                .children(items)
                .into_any_element(),
        )
    }

    fn render_steam_row(&self, card: &StoreCard, online: bool, cx: &App) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let client = card.steam_client.as_ref();
        let steam_found = client.is_some_and(|c| c.steam_found);
        let suggest_client = client.is_some_and(|c| c.suggest());
        let signed_in = store_is_signed_in(card);
        let detail = if signed_in {
            signed_in_display_name(card)
                .map(SharedString::from)
                .unwrap_or_else(|| t("manage.onboarding.stores.signed_in"))
        } else if steam_found {
            t("manage.onboarding.sources.steam_local")
        } else {
            t("manage.onboarding.sources.steam_not_found")
        };
        let action: AnyElement = if signed_in {
            div()
                .debug_selector(|| "onboarding-steam-signed-in".into())
                .child(
                    Tag::success()
                        .xsmall()
                        .child(t("manage.onboarding.stores.signed_in")),
                )
                .into_any_element()
        } else {
            h_flex()
                .gap_1p5()
                .flex_shrink_0()
                .when(suggest_client, |row| {
                    row.child(
                        Button::new("onboarding-steam-client")
                            .debug_selector(|| "onboarding-steam-client".into())
                            .small()
                            .outline()
                            .label(t("manage.found.steam.read_client"))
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
                .into_any_element()
        };
        h_flex()
            .gap_3()
            .py_2()
            .items_start()
            .child(store_icon(Runner::Steam).text_color(muted))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(div().font_medium().child(Runner::Steam.store_name()))
                    .child(div().text_xs().text_color(muted).child(detail)),
            )
            .child(action)
            .into_any_element()
    }

    fn render_store_row(&self, card: &StoreCard, online: bool, cx: &App) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let runner = card.runner;
        let signed_in = store_is_signed_in(card);
        let user = signed_in_display_name(card);
        h_flex()
            .gap_3()
            .py_2()
            .items_center()
            .child(store_icon(runner).text_color(muted))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_medium().child(runner.store_name()))
                    .when_some(user, |this, u| {
                        this.child(div().text_xs().text_color(muted).truncate().child(u))
                    }),
            )
            .child(if signed_in {
                Tag::success()
                    .xsmall()
                    .child(t("manage.onboarding.stores.signed_in"))
                    .into_any_element()
            } else {
                Button::new(SharedString::from(format!("login-{}", runner.id())))
                    .debug_selector(move || format!("login-{}", runner.id()))
                    .small()
                    .label(t("manage.onboarding.stores.login"))
                    .disabled(!online)
                    .on_click(move |_, window, cx| open_login_dialog(runner, window, cx))
                    .into_any_element()
            })
            .into_any_element()
    }

    fn render_opt_in_store_row(&self, card: &StoreCard, online: bool, cx: &App) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let runner = card.runner;
        h_flex()
            .gap_3()
            .py_2()
            .items_center()
            .child(store_icon(runner).text_color(muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_medium()
                    .truncate()
                    .child(runner.store_name()),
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
        let enabled_rows: Vec<AnyElement> = self
            .stores
            .iter()
            .filter(|s| s.runner != Runner::Steam && !s.disabled)
            .map(|s| self.render_store_row(s, online, cx))
            .collect();
        let opt_in_rows: Vec<AnyElement> = self
            .stores
            .iter()
            .filter(|s| s.disabled)
            .map(|s| self.render_opt_in_store_row(s, online, cx))
            .collect();
        let detected_launchers = self.render_detected_launchers(cx);
        let emulation = self.render_emulation_section(cx);

        v_flex()
            .gap_3()
            .child(
                div()
                    .text_xl()
                    .font_semibold()
                    .child(t("manage.onboarding.stores.title")),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(t("manage.onboarding.stores.description")),
            )
            .when(!online, |this| {
                this.child(Alert::warning(
                    "onboarding-offline",
                    t("manage.onboarding.stores.offline"),
                ))
            })
            .children(detected_launchers)
            .child(
                v_flex()
                    .children(steam)
                    .children(enabled_rows)
                    .children(opt_in_rows),
            )
            .child(emulation)
            .into_any_element()
    }
}
