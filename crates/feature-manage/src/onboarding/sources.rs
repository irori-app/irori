//! Step 1 of first-run onboarding ("Bring in your games"): two clear sections,
//! `On this computer` (detected launchers, local Steam library, and Emulators
//! and ROMs with one action per card and automatic primary focus progression)
//! and `Stores` (all 9 stores in a balanced 3x3 desktop / 2-column narrow grid).

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::Runner;
use irori_ui::components::Pill;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::launchers::{ImportOutcome, ImportState, Launcher, import_summary_lines};
use super::source_state::{
    LocalSourceId, OnboardingSourcesModel, heroic_stores_label, local_grid_cols, store_grid_cols,
};
use super::{
    OnboardingView, icon_badge, inset_bg, outline_pill, signed_in_display_name, store_is_signed_in,
    tonal_accent,
};
use crate::accounts::{AccountSection, StoreCard, classify_card, set_store_enabled, store_icon};
use crate::common::{PILL, backend_op, row_between, title_sm};
use crate::login::open_login_dialog;

fn section_heading(label: SharedString, cx: &App) -> Div {
    div()
        .text_sm()
        .font_semibold()
        .text_color(UiColors::of(cx).muted)
        .child(label)
}

fn local_card_shell(done: bool, highlighted: bool, cx: &App) -> Div {
    let c = UiColors::of(cx);
    let (border, bg) = if done {
        (c.success.opacity(0.36), c.success.opacity(0.06))
    } else if highlighted {
        (c.primary.opacity(0.42), c.primary.opacity(0.07))
    } else {
        (c.hairline, inset_bg(cx))
    };
    h_flex()
        .flex_1()
        .min_w_0()
        .min_h(rems(4.25))
        .gap_3()
        .px_4()
        .py_2p5()
        .items_center()
        .justify_between()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(border)
        .bg(bg)
}

fn store_chip_shell(signed_in: bool, cx: &App) -> Div {
    let c = UiColors::of(cx);
    h_flex()
        .flex_1()
        .min_w_0()
        .min_h(rems(3.15))
        .gap_2p5()
        .px_3p5()
        .py_2()
        .items_center()
        .justify_between()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(if signed_in {
            c.success.opacity(0.36)
        } else {
            c.hairline
        })
        .bg(if signed_in {
            c.success.opacity(0.06)
        } else {
            inset_bg(cx)
        })
}

fn done_check_badge(cx: &App) -> Div {
    let c = UiColors::of(cx);
    let fg = legible(c.success, &[c.secondary], ICON_CONTRAST, cx);
    h_flex()
        .size(rems(1.85))
        .items_center()
        .justify_center()
        .rounded_full()
        .flex_shrink_0()
        .bg(c.success.opacity(0.14))
        .border_1()
        .border_color(c.success.opacity(0.34))
        .child(Icon::new(IconName::Check).xsmall().text_color(fg))
}

fn action_pill(
    id: SharedString,
    label: SharedString,
    a11y: Option<SharedString>,
    highlighted: bool,
    cx: &App,
) -> Button {
    let btn = Button::new(id)
        .small()
        .rounded(PILL)
        .label(label)
        .when_some(a11y, |b, text| {
            b.accessibility_label(text.clone()).tooltip(text)
        });
    if highlighted {
        tonal_accent(btn, UiColors::of(cx).secondary, cx)
    } else {
        btn.outline()
    }
}

fn pack_grid_rows(items: Vec<AnyElement>, cols: usize, pad_trailing: bool) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    let mut iter = items.into_iter();
    loop {
        let mut batch: Vec<AnyElement> = iter.by_ref().take(cols).collect();
        if batch.is_empty() {
            break;
        }
        if pad_trailing {
            while batch.len() < cols {
                batch.push(div().flex_1().into_any_element());
            }
        }
        rows.push(
            h_flex()
                .w_full()
                .items_stretch()
                .gap_2p5()
                .children(batch)
                .into_any_element(),
        );
    }
    rows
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

    fn render_launcher_card(
        &self,
        launcher: Launcher,
        highlighted: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(state) = self.launchers.state(launcher) else {
            return div().into_any_element();
        };
        let c = UiColors::of(cx);
        let id = launcher.id();
        let name = launcher.name();
        let done = matches!(state, ImportState::Done(_));
        let running = matches!(state, ImportState::Running);
        let tone = if done {
            Some(c.success)
        } else if highlighted {
            Some(c.primary)
        } else {
            None
        };

        let detail_text: SharedString = match state {
            ImportState::Idle | ImportState::Running => match launcher {
                Launcher::Heroic => t("manage.onboarding.sources.heroic_detail"),
                Launcher::Lutris => t("manage.onboarding.sources.lutris_detail"),
                Launcher::Faugus => t("manage.onboarding.sources.faugus_detail"),
                Launcher::Bottles => t("manage.onboarding.sources.bottles_detail"),
                Launcher::Playnite => t("manage.onboarding.sources.playnite_detail"),
            },
            ImportState::Done(ImportOutcome::Heroic(summary)) => {
                if let Some(stores) = heroic_stores_label(summary) {
                    t_args(
                        "manage.onboarding.sources.heroic_signed_in",
                        &[("stores", &stores)],
                    )
                } else {
                    let lines = import_summary_lines(summary);
                    if lines.is_empty() {
                        t("manage.onboarding.import.nothing")
                    } else {
                        lines.join(" · ").into()
                    }
                }
            }
            ImportState::Done(ImportOutcome::Launcher(summary)) => {
                let lines = irori_ui::lutris_summary::summary_lines(summary);
                if lines.is_empty() {
                    t_args("manage.onboarding.launcher.done", &[("launcher", name)])
                } else {
                    lines.join(" · ").into()
                }
            }
            ImportState::Failed(msg) => msg.clone(),
        };

        let a11y_label = match launcher {
            Launcher::Heroic => t("manage.onboarding.import.run"),
            _ => t_args("manage.onboarding.launcher.run", &[("launcher", name)]),
        };
        let right: AnyElement = match state {
            ImportState::Idle | ImportState::Running => {
                let btn_id: SharedString = format!("import-{id}").into();
                let sel = format!("import-{id}");
                action_pill(
                    btn_id,
                    t("manage.onboarding.sources.import_short"),
                    Some(a11y_label),
                    highlighted,
                    cx,
                )
                .debug_selector(move || sel.clone())
                .loading(running)
                .disabled(running)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.run_launcher_import(launcher, window, cx);
                }))
                .into_any_element()
            }
            ImportState::Done(_) => done_check_badge(cx).into_any_element(),
            ImportState::Failed(_) => outline_pill(
                SharedString::from(format!("import-{id}-retry")),
                t("manage.onboarding.import.retry"),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.run_launcher_import(launcher, window, cx);
            }))
            .into_any_element(),
        };

        let detail_color = if matches!(state, ImportState::Failed(_)) {
            legible(c.danger, &[c.secondary], TEXT_CONTRAST, cx)
        } else {
            c.muted
        };

        local_card_shell(done, highlighted, cx)
            .id(SharedString::from(format!("onboarding-launcher-{id}")))
            .debug_selector(move || format!("onboarding-launcher-{id}"))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2p5()
                    .items_center()
                    .child(icon_badge(
                        launcher.icon().small(),
                        rems(2.5),
                        tone,
                        c.secondary,
                        cx,
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(title_sm(name))
                            .child(div().text_xs().text_color(detail_color).child(detail_text)),
                    ),
            )
            .child(div().flex_shrink_0().child(right))
            .into_any_element()
    }

    fn render_steam_local_card(
        &self,
        card: &StoreCard,
        highlighted: bool,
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
        let done = signed_in || client_loaded.is_some();

        let tone = if done {
            Some(c.success)
        } else if highlighted {
            Some(c.primary)
        } else {
            None
        };

        let detail_text: SharedString = if let Some(loaded) = client_loaded {
            match loaded.games {
                1 => t("manage.onboarding.sources.steam_client_loaded_one"),
                n => t_args(
                    "manage.onboarding.sources.steam_client_loaded_other",
                    &[("count", &n.to_string())],
                ),
            }
        } else if card.installed > 0 {
            match card.installed {
                1 => t("manage.onboarding.sources.steam_installed_one"),
                n => t_args(
                    "manage.onboarding.sources.steam_installed_other",
                    &[("count", &n.to_string())],
                ),
            }
        } else if !card.steam_local {
            t("manage.onboarding.sources.steam_opt_in")
        } else if local_active {
            t("manage.onboarding.sources.steam_local")
        } else {
            t("manage.onboarding.sources.steam_not_found")
        };

        let right: Option<AnyElement> = if done {
            Some(done_check_badge(cx).into_any_element())
        } else if !card.steam_local || suggest_client {
            let btn_id = if !card.steam_local {
                "onboarding-steam-connect"
            } else {
                "onboarding-steam-client"
            };
            Some(
                action_pill(
                    btn_id.into(),
                    t("manage.onboarding.sources.steam_read_client"),
                    None,
                    highlighted,
                    cx,
                )
                .debug_selector(move || btn_id.into())
                .loading(reading)
                .disabled(reading)
                .on_click(|_, window, cx| crate::open_steam_library_dialog(window, cx))
                .into_any_element(),
            )
        } else {
            None
        };

        local_card_shell(done, highlighted, cx)
            .id("onboarding-local-steam")
            .debug_selector(|| "onboarding-local-steam".into())
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2p5()
                    .items_center()
                    .child(icon_badge(
                        store_icon(Runner::Steam).small(),
                        rems(2.5),
                        tone,
                        c.secondary,
                        cx,
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(title_sm(Runner::Steam.store_name()))
                            .child(div().text_xs().text_color(c.muted).child(detail_text)),
                    ),
            )
            .when_some(right, |row, el| row.child(div().flex_shrink_0().child(el)))
            .into_any_element()
    }

    fn render_emulation_card(&self, highlighted: bool, cx: &App) -> AnyElement {
        let c = UiColors::of(cx);
        let tone = highlighted.then_some(c.primary);
        let detail: AnyElement = if self.rom_systems == 0 && self.installed_engines == 0 {
            div()
                .text_xs()
                .text_color(c.muted)
                .truncate()
                .child(t("manage.found.emulation.no_roms"))
                .into_any_element()
        } else {
            let rom_pill = (self.rom_systems > 0).then(|| {
                let label = match self.rom_systems {
                    1 => t("manage.onboarding.sources.rom_systems_one"),
                    n => t_args(
                        "manage.onboarding.sources.rom_systems_other",
                        &[("count", &n.to_string())],
                    ),
                };
                Pill::neutral(label)
            });
            let engine_pill = (self.installed_engines > 0).then(|| {
                let label = match self.installed_engines {
                    1 => t("manage.onboarding.sources.emulators_one"),
                    n => t_args(
                        "manage.onboarding.sources.emulators_other",
                        &[("count", &n.to_string())],
                    ),
                };
                Pill::neutral(label)
            });
            h_flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .children(rom_pill)
                .children(engine_pill)
                .into_any_element()
        };

        let setup_btn = action_pill(
            "onboarding-emulation-setup".into(),
            t("manage.onboarding.sources.emulation_setup"),
            None,
            highlighted && self.rom_systems == 0,
            cx,
        )
        .debug_selector(|| "onboarding-emulation-setup".into())
        .on_click(|_, window, cx| crate::open_emulation_setup(window, cx));

        local_card_shell(false, highlighted, cx)
            .id("onboarding-emulation-tile")
            .debug_selector(|| "onboarding-emulation-tile".into())
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2p5()
                    .items_center()
                    .child(icon_badge(
                        Icon::new(IconName::Joystick).small(),
                        rems(2.5),
                        tone,
                        c.secondary,
                        cx,
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(title_sm(t("manage.found.emulation.title")))
                            .child(detail),
                    ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .flex_shrink_0()
                    .when(self.rom_systems > 0, |row| {
                        row.child(
                            action_pill(
                                "onboarding-roms".into(),
                                t("manage.rom_sources.review"),
                                None,
                                highlighted,
                                cx,
                            )
                            .debug_selector(|| "onboarding-roms".into())
                            .on_click(|_, window, cx| {
                                crate::emulators::open_rom_sources_dialog(window, cx)
                            }),
                        )
                    })
                    .child(setup_btn),
            )
            .into_any_element()
    }

    fn render_store_chip(
        &self,
        card: &StoreCard,
        online: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let runner = card.runner;
        let signed_in = store_is_signed_in(card);
        let disconnecting = self.disconnecting.contains(&runner) || self.disconnecting_all;
        let success_fg = legible(c.success, &[c.secondary], TEXT_CONTRAST, cx);

        let right: AnyElement = if signed_in {
            let user = signed_in_display_name(card)
                .map(SharedString::from)
                .unwrap_or_else(|| t("manage.onboarding.stores.signed_in"));
            let signed_tip = t_args("manage.onboarding.stores.signed_in_as", &[("user", &user)]);
            let disc_id = format!("onboarding-disconnect-{}", runner.id());
            let disc_sel = disc_id.clone();
            let disc_tip = t("manage.accounts.disconnect");
            let signed_badge_sel =
                (runner == Runner::Steam).then_some("onboarding-steam-signed-in");
            h_flex()
                .items_center()
                .gap_1()
                .flex_shrink_0()
                .child(
                    h_flex()
                        .id(SharedString::from(format!(
                            "onboarding-signed-{}",
                            runner.id()
                        )))
                        .when_some(signed_badge_sel, |d, sel| {
                            d.debug_selector(move || sel.into())
                        })
                        .items_center()
                        .gap_1()
                        .max_w(rems(6.5))
                        .tooltip(move |w, cx| Tooltip::new(signed_tip.clone()).build(w, cx))
                        .child(
                            div()
                                .size(rems(0.4))
                                .rounded_full()
                                .bg(c.success)
                                .flex_shrink_0(),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(success_fg)
                                .truncate()
                                .child(user),
                        ),
                )
                .child(
                    Button::new(SharedString::from(disc_id))
                        .debug_selector(move || disc_sel.clone())
                        .xsmall()
                        .ghost()
                        .rounded(PILL)
                        .icon(IconName::Unlink)
                        .accessibility_label(disc_tip.clone())
                        .tooltip(disc_tip)
                        .loading(disconnecting)
                        .disabled(disconnecting)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.disconnect_store(runner, window, cx);
                        })),
                )
                .into_any_element()
        } else {
            let btn_id = if card.disabled {
                format!("enable-login-{}", runner.id())
            } else {
                format!("login-{}", runner.id())
            };
            let btn_sel = btn_id.clone();
            let enable_first = card.disabled;
            outline_pill(
                SharedString::from(btn_id),
                t("manage.onboarding.stores.login"),
            )
            .debug_selector(move || btn_sel.clone())
            .disabled(!online)
            .on_click(move |_, window, cx| {
                if enable_first {
                    backend_op(cx, move |b| {
                        b.settings
                            .update_app(|app| set_store_enabled(app, runner, true));
                    });
                }
                open_login_dialog(runner, window, cx);
            })
            .into_any_element()
        };

        store_chip_shell(signed_in, cx)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .items_center()
                    .child(icon_badge(
                        store_icon(runner).small(),
                        rems(2.0),
                        signed_in.then_some(c.success),
                        c.secondary,
                        cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .font_semibold()
                            .truncate()
                            .child(runner.store_name()),
                    ),
            )
            .child(div().flex_shrink_0().child(right))
            .into_any_element()
    }

    pub(super) fn render_sources(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let online = models(cx).accounts.read(cx).online;
        let vis_w_rems = f32::from(irori_ui::style::visible_size(window).width)
            / f32::from(window.rem_size()).max(1.0);
        let local_cols = local_grid_cols(vis_w_rems);
        let store_cols = store_grid_cols(vis_w_rems);
        let model = OnboardingSourcesModel::build(&self.launchers, &self.stores);

        let mut local_cards: Vec<AnyElement> = self
            .launchers
            .entries
            .iter()
            .map(|(launcher, _)| {
                self.render_launcher_card(
                    *launcher,
                    model.primary_local == LocalSourceId::Launcher(*launcher),
                    cx,
                )
            })
            .collect();

        if model.show_steam_local
            && let Some(steam) = self.stores.iter().find(|s| s.runner == Runner::Steam)
        {
            local_cards.push(self.render_steam_local_card(
                steam,
                model.primary_local == LocalSourceId::Steam,
                cx,
            ));
        }

        local_cards
            .push(self.render_emulation_card(model.primary_local == LocalSourceId::Emulation, cx));

        // Never pad trailing local cards with blank spacers: an odd last card
        // stretches cleanly across the full row width.
        let local_rows = pack_grid_rows(local_cards, local_cols, false);

        let store_chips: Vec<AnyElement> = model
            .store_indices
            .iter()
            .filter_map(|&ix| self.stores.get(ix))
            .map(|card| self.render_store_chip(card, online, cx))
            .collect();
        let store_rows = pack_grid_rows(store_chips, store_cols, true);

        let connected_runners: Vec<Runner> = self
            .stores
            .iter()
            .filter(|s| classify_card(s) == AccountSection::Connected)
            .map(|s| s.runner)
            .collect();

        let locate_btn = Button::new("onboarding-locate-launcher")
            .debug_selector(|| "onboarding-locate-launcher".into())
            .xsmall()
            .ghost()
            .rounded(PILL)
            .icon(IconName::FolderSearch)
            .label(t("manage.onboarding.launcher.locate"))
            .on_click(cx.listener(|this, _, window, cx| this.locate_launcher(window, cx)));

        v_flex()
            .gap_4()
            .child(
                row_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xl()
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
            .child(
                v_flex()
                    .gap_2p5()
                    .child(
                        row_between()
                            .gap_2()
                            .child(section_heading(
                                t("manage.onboarding.sources.on_this_computer"),
                                cx,
                            ))
                            .child(locate_btn),
                    )
                    .child(v_flex().gap_2p5().children(local_rows)),
            )
            .when(!store_rows.is_empty(), |col| {
                col.child(
                    v_flex()
                        .gap_2p5()
                        .child(section_heading(t("manage.found.stores.title"), cx))
                        .child(v_flex().gap_2p5().children(store_rows)),
                )
            })
            .into_any_element()
    }
}
