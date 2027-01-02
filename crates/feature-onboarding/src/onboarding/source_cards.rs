//! Shared local-source cards and store chips used by Onboarding Step 1
//! (`sources.rs`) and the empty library (`found.rs`).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::Runner;
use irori_ui::components::Pill;
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::launchers::{XBOX_APP, XboxStatus};
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::launchers::{ImportOutcome, ImportState, Launcher, import_summary_lines};
use super::source_state::heroic_stores_label;
use super::{
    icon_badge, inset_bg, outline_pill, signed_in_display_name, store_is_signed_in, tonal_accent,
};
use crate::common::{PILL, backend_op, title_sm};
use irori_ui::hooks::open_login_dialog;
use irori_ui_dialogs::store_cards::{StoreCard, set_store_enabled, store_icon};

pub(super) fn section_heading(label: SharedString, cx: &App) -> Div {
    div()
        .text_sm()
        .font_semibold()
        .text_color(UiColors::of(cx).muted)
        .child(label)
}

pub(super) fn local_card_shell(done: bool, highlighted: bool, cx: &App) -> Div {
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

pub(super) fn store_chip_shell(signed_in: bool, cx: &App) -> Div {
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

pub(super) fn done_check_badge(cx: &App) -> Div {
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

pub(super) fn action_pill(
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

pub(super) fn pack_grid_rows(
    items: Vec<AnyElement>,
    cols: usize,
    pad_trailing: bool,
) -> Vec<AnyElement> {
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

fn launcher_detail_text(launcher: Launcher, state: &ImportState) -> SharedString {
    match state {
        ImportState::Idle | ImportState::Running => match launcher {
            Launcher::Heroic => t("manage.onboarding.sources.heroic_detail"),
            Launcher::Lutris => t("manage.onboarding.sources.lutris_detail"),
            Launcher::Faugus => t("manage.onboarding.sources.faugus_detail"),
            Launcher::Bottles => t("manage.onboarding.sources.bottles_detail"),
            Launcher::Playnite => t("manage.onboarding.sources.playnite_detail"),
            Launcher::Itch => t("manage.onboarding.sources.itch_detail"),
            Launcher::Scummvm => t("manage.onboarding.sources.scummvm_detail"),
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
            let lines = irori_ui_dialogs::lutris_summary::summary_lines(summary);
            if lines.is_empty() {
                t_args(
                    "manage.onboarding.launcher.done",
                    &[("launcher", launcher.name())],
                )
            } else {
                lines.join(" · ").into()
            }
        }
        ImportState::Failed(msg) => msg.clone(),
    }
}

pub(super) fn render_launcher_card(
    card_prefix: &str,
    btn_prefix: &str,
    launcher: Launcher,
    state: &ImportState,
    highlighted: bool,
    on_import: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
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

    let detail_text = launcher_detail_text(launcher, state);
    let a11y_label = match launcher {
        Launcher::Heroic => t("manage.onboarding.import.run"),
        _ => t_args("manage.onboarding.launcher.run", &[("launcher", name)]),
    };

    let right: AnyElement = match state {
        ImportState::Idle | ImportState::Running => {
            let btn_id: SharedString = format!("{btn_prefix}-{id}").into();
            let sel = format!("{btn_prefix}-{id}");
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
            .on_click(move |_, window, cx| on_import(window, cx))
            .into_any_element()
        }
        ImportState::Done(_) => done_check_badge(cx).into_any_element(),
        ImportState::Failed(_) => outline_pill(
            SharedString::from(format!("{btn_prefix}-{id}-retry")),
            t("manage.onboarding.import.retry"),
        )
        .on_click(move |_, window, cx| on_import(window, cx))
        .into_any_element(),
    };

    let detail_color = if matches!(state, ImportState::Failed(_)) {
        legible(c.danger, &[c.secondary], TEXT_CONTRAST, cx)
    } else {
        c.muted
    };

    let card_id = format!("{card_prefix}-{id}");
    let card_sel = card_id.clone();
    local_card_shell(done, highlighted, cx)
        .id(SharedString::from(card_id))
        .debug_selector(move || card_sel.clone())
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

pub(super) struct XboxLocalCardIds {
    pub(super) card: &'static str,
    pub(super) enable: &'static str,
}

pub(super) fn render_xbox_local_card(
    status: XboxStatus,
    enabled: bool,
    highlighted: bool,
    ids: &XboxLocalCardIds,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let tone = if enabled {
        Some(c.success)
    } else if highlighted {
        Some(c.primary)
    } else {
        None
    };
    let detail = if status.games > 0 {
        match status.games {
            1 => t("manage.onboarding.sources.xbox_games_one"),
            n => t_args(
                "manage.onboarding.sources.xbox_games_other",
                &[("count", &n.to_string())],
            ),
        }
    } else {
        t("manage.launchers.about.xbox")
    };
    let right: AnyElement = if enabled {
        done_check_badge(cx).into_any_element()
    } else {
        let btn_id = ids.enable;
        action_pill(
            btn_id.into(),
            t("manage.onboarding.sources.show_games"),
            None,
            highlighted,
            cx,
        )
        .debug_selector(move || btn_id.into())
        .on_click(|_, _, cx| {
            irori_ui_dialogs::store_cards::ensure_third_party_launchers_enabled(cx);
            if let Some(store) = irori_ui::store_ports::launchers_port(cx) {
                irori_ui::run(cx, async move { store.refresh(false).await }).detach();
            }
        })
        .into_any_element()
    };
    let card_id = ids.card;
    local_card_shell(enabled, highlighted, cx)
        .id(card_id)
        .debug_selector(move || card_id.into())
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2p5()
                .items_center()
                .child(icon_badge(
                    store_icon(&Runner::Xbox).small(),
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
                        .child(title_sm(XBOX_APP))
                        .child(div().text_xs().text_color(c.muted).child(detail)),
                ),
        )
        .child(div().flex_shrink_0().child(right))
        .into_any_element()
}

pub(super) struct SteamCardIds {
    pub(super) card: &'static str,
    pub(super) connect: &'static str,
    pub(super) client: &'static str,
}

pub(super) fn render_steam_local_card(
    card: &StoreCard,
    reading: bool,
    highlighted: bool,
    ids: &SteamCardIds,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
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
            ids.connect
        } else {
            ids.client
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
            .on_click(|_, window, cx| irori_ui::hooks::open_steam_library_dialog(window, cx))
            .into_any_element(),
        )
    } else {
        None
    };

    let card_id = ids.card;
    local_card_shell(done, highlighted, cx)
        .id(card_id)
        .debug_selector(move || card_id.into())
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2p5()
                .items_center()
                .child(icon_badge(
                    store_icon(&Runner::Steam).small(),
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

pub(super) struct EmulationCardIds {
    pub(super) card: &'static str,
    pub(super) roms: &'static str,
    pub(super) setup: &'static str,
}

pub(super) fn render_emulation_card(
    rom_systems: usize,
    installed_engines: usize,
    loading: bool,
    highlighted: bool,
    ids: &EmulationCardIds,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let tone = (!loading && highlighted).then_some(c.primary);

    let detail: AnyElement = if loading {
        div()
            .text_xs()
            .text_color(c.muted)
            .truncate()
            .child(t("manage.rom_sources.looking"))
            .into_any_element()
    } else if rom_systems == 0 && installed_engines == 0 {
        div()
            .text_xs()
            .text_color(c.muted)
            .truncate()
            .child(t("manage.found.emulation.no_roms"))
            .into_any_element()
    } else {
        let rom_pill = (rom_systems > 0).then(|| {
            let label = match rom_systems {
                1 => t("manage.onboarding.sources.rom_systems_one"),
                n => t_args(
                    "manage.onboarding.sources.rom_systems_other",
                    &[("count", &n.to_string())],
                ),
            };
            Pill::neutral(label)
        });
        let engine_pill = (installed_engines > 0).then(|| {
            let label = match installed_engines {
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

    let right: AnyElement = if loading {
        Spinner::new().small().into_any_element()
    } else {
        let setup_id = ids.setup;
        let roms_id = ids.roms;
        let setup_btn = action_pill(
            setup_id.into(),
            t("manage.onboarding.sources.emulation_setup"),
            None,
            highlighted && rom_systems == 0,
            cx,
        )
        .debug_selector(move || setup_id.into())
        .on_click(|_, window, cx| irori_ui::hooks::open_emulation_setup(window, cx));
        h_flex()
            .gap_1()
            .flex_shrink_0()
            .when(rom_systems > 0, |row| {
                row.child(
                    action_pill(
                        roms_id.into(),
                        t("manage.rom_sources.review"),
                        None,
                        highlighted,
                        cx,
                    )
                    .debug_selector(move || roms_id.into())
                    .on_click(|_, window, cx| irori_ui::hooks::open_rom_sources_dialog(window, cx)),
                )
            })
            .child(setup_btn)
            .into_any_element()
    };

    let card_id = ids.card;
    local_card_shell(false, !loading && highlighted, cx)
        .id(card_id)
        .debug_selector(move || card_id.into())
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
        .child(div().flex_shrink_0().child(right))
        .into_any_element()
}

pub(super) struct StoreChipIds {
    pub(super) signed_prefix: &'static str,
    pub(super) login_prefix: &'static str,
    pub(super) enable_login_prefix: &'static str,
    pub(super) steam_signed_sel: Option<&'static str>,
}

pub(super) fn render_store_chip(
    card: &StoreCard,
    online: bool,
    ids: &StoreChipIds,
    disconnect_btn: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let runner = card.runner.clone();
    let signed_in = store_is_signed_in(card);
    let success_fg = legible(c.success, &[c.secondary], TEXT_CONTRAST, cx);

    let right: AnyElement = if signed_in {
        let user = signed_in_display_name(card)
            .map(SharedString::from)
            .unwrap_or_else(|| t("manage.onboarding.stores.signed_in"));
        let signed_tip = t_args("manage.onboarding.stores.signed_in_as", &[("user", &user)]);
        let signed_badge_sel = (runner == Runner::Steam)
            .then_some(ids.steam_signed_sel)
            .flatten();
        h_flex()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .child(
                h_flex()
                    .id(SharedString::from(format!(
                        "{}-{}",
                        ids.signed_prefix,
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
            .when_some(disconnect_btn, |row, btn| row.child(btn))
            .into_any_element()
    } else {
        let btn_id = if card.disabled {
            format!("{}-{}", ids.enable_login_prefix, runner.id())
        } else {
            format!("{}-{}", ids.login_prefix, runner.id())
        };
        let btn_sel = btn_id.clone();
        let enable_first = card.disabled;
        outline_pill(
            SharedString::from(btn_id),
            t("manage.onboarding.stores.login"),
        )
        .debug_selector(move || btn_sel.clone())
        .disabled(!online)
        .on_click({
            let runner = runner.clone();
            move |_, window, cx| {
                if enable_first {
                    let runner = runner.clone();
                    backend_op(cx, move |b| {
                        b.settings
                            .update_app(|app| set_store_enabled(app, &runner, true));
                    });
                }
                open_login_dialog(runner.clone(), window, cx);
            }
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
                    store_icon(&runner).small(),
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
                        .child(runner.store_name().to_string()),
                ),
        )
        .child(div().flex_shrink_0().child(right))
        .into_any_element()
}
