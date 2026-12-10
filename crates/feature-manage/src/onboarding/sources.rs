//! Step 2 of first-run onboarding ("Bring in your games"): detected launchers
//! for 1-click import, Steam with local detection status, all stores shown
//! directly (with 1-click enable + sign-in for opt-in stores), and an
//! emulation/ROM setup shortcut.

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::select::Select;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_core::Runner;
use irori_ui::components::{BrandMark, BrandWordmark};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::launchers::{Launcher, import_status};
use super::{OnboardingView, signed_in_display_name, store_is_signed_in};
use crate::accounts::{AccountSection, StoreCard, classify_card, set_store_enabled, store_icon};
use crate::common::{PILL, backend_op};
use crate::login::open_login_dialog;

impl OnboardingView {
    fn render_launcher_row(&self, launcher: Launcher, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.launchers.state(launcher) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let hairline = irori_ui::surface::hairline_color(cx);
        let (muted, bg, secondary, primary, radius) = (
            theme.muted_foreground,
            theme.background,
            theme.secondary,
            theme.primary,
            theme.radius,
        );
        let view = cx.entity().downgrade();
        let status = import_status(
            launcher,
            state,
            move |window, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.run_launcher_import(launcher, window, cx)
                });
            },
            cx,
        );
        let id = launcher.id();
        v_flex()
            .id(SharedString::from(format!("onboarding-launcher-{id}")))
            .debug_selector(move || format!("onboarding-launcher-{id}"))
            .gap_1p5()
            .p_2p5()
            .rounded(radius)
            .border_1()
            .border_color(if launcher == Launcher::Heroic {
                primary.opacity(0.4)
            } else {
                hairline
            })
            .bg(if launcher == Launcher::Heroic {
                secondary
            } else {
                bg
            })
            .child(
                h_flex()
                    .gap_2p5()
                    .items_start()
                    .child(
                        div()
                            .p_2()
                            .rounded(radius)
                            .bg(bg)
                            .border_1()
                            .border_color(hairline)
                            .flex_shrink_0()
                            .child(launcher.icon().small().text_color(
                                if launcher == Launcher::Heroic {
                                    primary
                                } else {
                                    muted
                                },
                            )),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(div().text_sm().font_semibold().child(launcher.title()))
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
        if self.launchers.entries.is_empty() {
            return None;
        }
        let items: Vec<AnyElement> = self
            .launchers
            .entries
            .iter()
            .map(|(launcher, _)| self.render_launcher_row(*launcher, cx))
            .collect();
        Some(v_flex().gap_2p5().children(items).into_any_element())
    }

    fn render_steam_row(
        &self,
        card: &StoreCard,
        online: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let border = irori_ui::surface::hairline_color(cx);
        let (fg, muted, bg, secondary, success, radius) = (
            theme.foreground,
            theme.muted_foreground,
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
            .rounded(PILL)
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
                        .rounded(PILL)
                        .label(t("manage.onboarding.sources.steam_read_client"))
                        .loading(reading)
                        .disabled(reading)
                        .on_click(|_, window, cx| crate::open_steam_library_dialog(window, cx)),
                )
                .child(
                    Button::new("login-steam")
                        .debug_selector(|| "login-steam".into())
                        .small()
                        .rounded(PILL)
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
                            .rounded(PILL)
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
                        .rounded(PILL)
                        .label(t("manage.onboarding.stores.login"))
                        .disabled(!online)
                        .on_click(|_, window, cx| open_login_dialog(Runner::Steam, window, cx)),
                )
                .when(local_active, |row| row.child(disconnect_steam))
                .into_any_element()
        };

        v_flex()
            .gap_1p5()
            .p_2p5()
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
                            .gap_2()
                            .child(
                                div()
                                    .w_7()
                                    .h_7()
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
        let border = irori_ui::surface::hairline_color(cx);
        let (muted, bg, secondary, success, radius) = (
            theme.muted_foreground,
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
            .gap_2()
            .py_2()
            .px_2p5()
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
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .w_7()
                            .h_7()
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
                    .rounded(PILL)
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
                    .rounded(PILL)
                    .label(t("manage.onboarding.stores.login"))
                    .disabled(!online)
                    .on_click(move |_, window, cx| open_login_dialog(runner, window, cx))
                    .into_any_element()
            })
            .into_any_element()
    }

    fn render_opt_in_store_row(&self, card: &StoreCard, online: bool, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let border = irori_ui::surface::hairline_color(cx);
        let (muted, bg, secondary, radius) = (
            theme.muted_foreground,
            theme.background,
            theme.secondary,
            theme.radius,
        );
        let runner = card.runner;
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .py_2()
            .px_2p5()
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
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .w_7()
                            .h_7()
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
                    .rounded(PILL)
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
        let hairline = irori_ui::surface::hairline_color(cx);
        if self.rom_systems == 0 {
            return h_flex()
                .gap_3()
                .pt_2p5()
                .items_center()
                .border_t_1()
                .border_color(hairline)
                .child(Icon::new(IconName::Joystick).text_color(theme.muted_foreground))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .font_medium()
                        .child(t("manage.found.emulation.title")),
                )
                .child(
                    Button::new("onboarding-emulation-setup")
                        .debug_selector(|| "onboarding-emulation-setup".into())
                        .small()
                        .outline()
                        .rounded(PILL)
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
            .border_color(hairline)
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

    pub(super) fn render_sources(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let online = models(cx).accounts.read(cx).online;
        let visible_w = irori_ui::style::visible_size(window).width;
        let rem = window.rem_size();
        let cols: usize = if visible_w >= rem * 64. {
            3
        } else if visible_w >= rem * 38. {
            2
        } else {
            1
        };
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
        loop {
            let mut batch: Vec<AnyElement> = iter.by_ref().take(cols).collect();
            if batch.is_empty() {
                break;
            }
            while batch.len() < cols {
                batch.push(div().flex_1().into_any_element());
            }
            store_grid_rows.push(h_flex().w_full().gap_2().children(batch).into_any_element());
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
            .gap_2p5()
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
                            .child(BrandMark::new(rems(1.9)))
                            .child(BrandWordmark::new(rems(1.2), fg)),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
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
                            })
                            .child(div().w(rems(11.5)).child(Select::new(&self.language))),
                    ),
            )
            .child(
                div()
                    .text_lg()
                    .font_semibold()
                    .child(t("manage.onboarding.stores.title")),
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
                col.child(v_flex().gap_2().children(store_grid_rows))
            })
            .child(emulation)
            .child(
                h_flex().justify_start().child(
                    Button::new("onboarding-locate-launcher")
                        .debug_selector(|| "onboarding-locate-launcher".into())
                        .xsmall()
                        .ghost()
                        .icon(IconName::FolderSearch)
                        .label(t("manage.onboarding.launcher.locate"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.locate_launcher(window, cx)),
                        ),
                ),
            )
            .into_any_element()
    }
}
