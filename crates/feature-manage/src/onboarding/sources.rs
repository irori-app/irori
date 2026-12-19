//! Step 1 of first-run onboarding ("Bring in your games"): detected launchers
//! for 1-click import, Steam with local detection status, all stores in a
//! uniform 2-column grid paired with the emulation/ROM setup tile, and a
//! manual launcher-folder shortcut.

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_core::Runner;
use irori_ui::components::Pill;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::launchers::{ImportState, Launcher, import_status_tonal};
use super::{
    OnboardingView, icon_badge, inset_bg, outline_pill, signed_in_display_name, store_is_signed_in,
    success_dot_pill,
};
use crate::accounts::{AccountSection, StoreCard, classify_card, set_store_enabled, store_icon};
use crate::common::{PILL, backend_op, info_tip, row_between, title_sm};
use crate::login::open_login_dialog;

fn source_halo(icon: Icon, tone: Option<Hsla>, cx: &App) -> Div {
    icon_badge(
        icon.small(),
        rems(2.0),
        tone,
        UiColors::of(cx).secondary,
        cx,
    )
}

fn tile_shell(connected: bool, cx: &App) -> Div {
    let c = UiColors::of(cx);
    h_flex()
        .flex_1()
        .min_w_0()
        .min_h(rems(3.15))
        .gap_2()
        .py_2()
        .px_3()
        .items_center()
        .justify_between()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(if connected {
            c.success.opacity(0.36)
        } else {
            c.hairline
        })
        .bg(if connected {
            c.success.opacity(0.06)
        } else {
            inset_bg(cx)
        })
}

fn tile_lead(icon: Icon, tone: Option<Hsla>, body: impl IntoElement, cx: &App) -> Div {
    h_flex()
        .flex_1()
        .min_w_0()
        .gap_2p5()
        .items_center()
        .child(source_halo(icon, tone, cx))
        .child(body)
}

impl OnboardingView {
    fn disconnect_button(
        &self,
        id: String,
        label: SharedString,
        busy: bool,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Button {
        let sel = id.clone();
        Button::new(SharedString::from(id))
            .debug_selector(move || sel.clone())
            .xsmall()
            .ghost()
            .rounded(PILL)
            .icon(IconName::Unlink)
            .label(label)
            .loading(busy)
            .disabled(busy)
            .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
    }

    fn render_launcher_row(&self, launcher: Launcher, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.launchers.state(launcher) else {
            return div().into_any_element();
        };
        let c = UiColors::of(cx);
        let is_heroic = launcher == Launcher::Heroic;
        let view = cx.entity().downgrade();
        let status = import_status_tonal(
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
        let header = tile_lead(
            launcher.icon(),
            is_heroic.then_some(c.primary),
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_1()
                .child(title_sm(launcher.title()).min_w_0())
                .child(info_tip(
                    format!("onboarding-launcher-tip-{id}"),
                    launcher.description(),
                    cx,
                )),
            cx,
        );
        let container = v_flex()
            .id(SharedString::from(format!("onboarding-launcher-{id}")))
            .debug_selector(move || format!("onboarding-launcher-{id}"))
            .px_3()
            .py_2()
            .gap_2()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(if is_heroic {
                c.primary.opacity(0.28)
            } else {
                c.hairline
            })
            .bg(if is_heroic {
                c.primary.opacity(0.08)
            } else {
                inset_bg(cx)
            });
        if matches!(state, ImportState::Idle | ImportState::Running) {
            container
                .child(
                    row_between()
                        .gap_2p5()
                        .child(header)
                        .child(div().flex_shrink_0().child(status)),
                )
                .into_any_element()
        } else {
            container
                .child(header)
                .child(div().child(status))
                .into_any_element()
        }
    }

    fn render_steam_row(
        &self,
        card: &StoreCard,
        online: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let reading = self.steam_ops.read(cx).reading;
        let client = card.steam_client.as_ref();
        let client_loaded = client.filter(|cl| cl.read_at.is_some());
        let steam_found = client.is_some_and(|cl| cl.steam_found);
        let suggest_client = client.is_some_and(|cl| cl.suggest());
        let signed_in = store_is_signed_in(card);
        let local_active = card.steam_local && (card.user.is_some() || steam_found);
        let is_connected = signed_in || local_active;
        let disconnecting = self.disconnecting.contains(&Runner::Steam) || self.disconnecting_all;

        let badge = if signed_in {
            let label = signed_in_display_name(card)
                .map(SharedString::from)
                .unwrap_or_else(|| t("manage.onboarding.stores.signed_in"));
            Some(
                success_dot_pill(label, c.secondary, cx)
                    .px_2()
                    .debug_selector(|| "onboarding-steam-signed-in".into()),
            )
        } else if let Some(loaded) = client_loaded {
            let label = match loaded.games {
                1 => t("manage.onboarding.sources.steam_badge_games_one"),
                n => t_args(
                    "manage.onboarding.sources.steam_badge_games_other",
                    &[("count", &n.to_string())],
                ),
            };
            Some(success_dot_pill(label, c.secondary, cx).px_2())
        } else {
            local_active.then(|| {
                success_dot_pill(
                    t("manage.onboarding.sources.steam_badge_installed"),
                    c.secondary,
                    cx,
                )
                .px_2()
            })
        };

        let tip_text = if signed_in {
            None
        } else if !card.steam_local {
            Some(t("manage.onboarding.sources.steam_opt_in"))
        } else if let Some(loaded) = client_loaded {
            Some(match loaded.games {
                1 => t("manage.onboarding.sources.steam_client_loaded_one"),
                n => t_args(
                    "manage.onboarding.sources.steam_client_loaded_other",
                    &[("count", &n.to_string())],
                ),
            })
        } else if local_active {
            Some(t("manage.onboarding.sources.steam_local"))
        } else {
            Some(t("manage.onboarding.sources.steam_not_found"))
        };

        let read_client_btn = |id: &'static str| {
            outline_pill(id, t("manage.onboarding.sources.steam_read_client"))
                .debug_selector(move || id.into())
                .loading(reading)
                .disabled(reading)
                .on_click(|_, window, cx| crate::open_steam_library_dialog(window, cx))
        };
        let login_btn = || {
            outline_pill("login-steam", t("manage.onboarding.stores.login"))
                .debug_selector(|| "login-steam".into())
                .disabled(!online)
                .on_click(|_, window, cx| open_login_dialog(Runner::Steam, window, cx))
        };
        let action = h_flex()
            .gap_1p5()
            .items_center()
            .flex_shrink_0()
            .when(!signed_in && !card.steam_local, |r| {
                r.child(read_client_btn("onboarding-steam-connect"))
                    .child(login_btn())
            })
            .when(!signed_in && card.steam_local, |r| {
                r.when(suggest_client, |r| {
                    r.child(read_client_btn("onboarding-steam-client"))
                })
                .child(login_btn())
            })
            .when(signed_in || (card.steam_local && local_active), |r| {
                r.child(self.disconnect_button(
                    "onboarding-disconnect-steam".into(),
                    t("manage.accounts.disconnect"),
                    disconnecting,
                    |this, window, cx| this.disconnect_store(Runner::Steam, window, cx),
                    cx,
                ))
            });

        h_flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2p5()
            .px_3()
            .py_2()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(if is_connected {
                c.success.opacity(0.36)
            } else {
                c.hairline
            })
            .bg(if is_connected {
                c.success.opacity(0.06)
            } else {
                inset_bg(cx)
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2p5()
                    .child(source_halo(
                        store_icon(Runner::Steam),
                        is_connected.then_some(c.success),
                        cx,
                    ))
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(Runner::Steam.store_name()),
                    )
                    .children(badge)
                    .when_some(tip_text, |row, tip| {
                        row.child(info_tip("onboarding-steam-tip", tip, cx))
                    }),
            )
            .child(action)
            .into_any_element()
    }

    fn render_store_row(
        &self,
        card: &StoreCard,
        online: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let success_fg = legible(c.success, &[c.secondary], TEXT_CONTRAST, cx);
        let runner = card.runner;
        let signed_in = store_is_signed_in(card);
        let user = signed_in_display_name(card);
        let disconnecting = self.disconnecting.contains(&runner) || self.disconnecting_all;
        let action: AnyElement = if signed_in {
            self.disconnect_button(
                format!("onboarding-disconnect-{}", runner.id()),
                t("manage.accounts.disconnect"),
                disconnecting,
                move |this, window, cx| this.disconnect_store(runner, window, cx),
                cx,
            )
            .into_any_element()
        } else {
            outline_pill(
                SharedString::from(format!("login-{}", runner.id())),
                t("manage.onboarding.stores.login"),
            )
            .debug_selector(move || format!("login-{}", runner.id()))
            .disabled(!online)
            .on_click(move |_, window, cx| open_login_dialog(runner, window, cx))
            .into_any_element()
        };
        tile_shell(signed_in, cx)
            .child(tile_lead(
                store_icon(runner),
                signed_in.then_some(c.success),
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(title_sm(runner.store_name()))
                    .when_some(user, |this, u| {
                        this.child(div().text_xs().text_color(success_fg).truncate().child(u))
                    }),
                cx,
            ))
            .child(action)
            .into_any_element()
    }

    fn render_opt_in_store_row(&self, card: &StoreCard, online: bool, cx: &App) -> AnyElement {
        let runner = card.runner;
        tile_shell(false, cx)
            .child(tile_lead(
                store_icon(runner),
                None,
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_1p5()
                    .child(title_sm(runner.store_name()).min_w_0())
                    .child(Pill::neutral(t("manage.accounts.optional_badge"))),
                cx,
            ))
            .child(
                outline_pill(
                    SharedString::from(format!("enable-login-{}", runner.id())),
                    t("manage.onboarding.stores.login"),
                )
                .debug_selector(move || format!("enable-login-{}", runner.id()))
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

    fn render_emulation_tile(&self, cx: &App) -> AnyElement {
        let c = UiColors::of(cx);
        let detail = (self.rom_systems > 0).then(|| {
            if self.rom_systems == 1 {
                t("manage.rom_sources.found_one")
            } else {
                t_args(
                    "manage.rom_sources.found_other",
                    &[("count", &self.rom_systems.to_string())],
                )
            }
        });
        tile_shell(false, cx)
            .child(tile_lead(
                Icon::new(IconName::Joystick),
                Some(c.info),
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(title_sm(t("manage.found.emulation.title")))
                    .when_some(detail, |col, text| {
                        col.child(div().text_xs().text_color(c.muted).truncate().child(text))
                    }),
                cx,
            ))
            .child(
                h_flex()
                    .gap_1()
                    .flex_shrink_0()
                    .when(self.rom_systems > 0, |row| {
                        row.child(
                            outline_pill("onboarding-roms", t("manage.rom_sources.review"))
                                .debug_selector(|| "onboarding-roms".into())
                                .on_click(|_, window, cx| {
                                    crate::emulators::open_rom_sources_dialog(window, cx)
                                }),
                        )
                    })
                    .child(
                        Button::new("onboarding-emulation-setup")
                            .debug_selector(|| "onboarding-emulation-setup".into())
                            .small()
                            .when(self.rom_systems == 0, |b| b.outline())
                            .when(self.rom_systems > 0, |b| b.ghost())
                            .rounded(PILL)
                            .label(t("manage.onboarding.sources.emulation_setup"))
                            .on_click(|_, window, cx| crate::open_emulation_setup(window, cx)),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_sources(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let online = models(cx).accounts.read(cx).online;
        let hairline = UiColors::of(cx).hairline;
        let cols: usize = if irori_ui::style::visible_size(window).width >= window.rem_size() * 38.
        {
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
        // Emulation & ROMs completes the balanced 2x4 grid alongside the 7 non-Steam stores.
        store_tiles.push(self.render_emulation_tile(cx));

        let mut store_grid_rows = Vec::new();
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
        let detected_launchers = (!self.launchers.entries.is_empty()).then(|| {
            v_flex().gap_2().children(
                self.launchers
                    .entries
                    .iter()
                    .map(|(launcher, _)| self.render_launcher_row(*launcher, cx)),
            )
        });

        v_flex()
            .gap_2p5()
            .child(
                row_between()
                    .gap_2()
                    .child(
                        div()
                            .text_lg()
                            .font_bold()
                            .child(t("manage.onboarding.stores.title")),
                    )
                    .when(!connected_runners.is_empty(), |row| {
                        let runners = connected_runners.clone();
                        row.child(self.disconnect_button(
                            "onboarding-disconnect-all".into(),
                            t("manage.accounts.disconnect_all"),
                            self.disconnecting_all,
                            move |this, window, cx| {
                                this.disconnect_all_stores(runners.clone(), window, cx)
                            },
                            cx,
                        ))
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
                col.child(v_flex().gap_2().children(store_grid_rows))
            })
            .child(
                h_flex()
                    .pt_2()
                    .border_t_1()
                    .border_color(hairline)
                    .justify_start()
                    .child(
                        Button::new("onboarding-locate-launcher")
                            .debug_selector(|| "onboarding-locate-launcher".into())
                            .xsmall()
                            .ghost()
                            .rounded(PILL)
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
