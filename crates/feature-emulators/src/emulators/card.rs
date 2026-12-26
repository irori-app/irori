//! Platform showcase cards and responsive grid layout for [`EmulatorsView`].

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Rems, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px, relative, rems,
};
use irori_engines::{EngineRef, Host, systems};
use irori_services::EngineStatus;
use irori_ui::backend;
use irori_ui::components::EmptyState;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, caption};
use irori_ui::theme::UiColors;

use super::ui::{
    MakerFilter, btn, can_install_choice, choice_name, games_label, install_choice, neutral_pill,
    parse_hex_color, semantic_pill, spinner_center, system_needs_attention, themed_system_logo,
};
use super::{EmulatorsView, bios_dialog, platform_dialog};
use crate::common::{card_grid, card_grid_columns, with_grid_arrows};

/// Narrowest a platform showcase card gets before dropping a column, in rem.
pub(super) const PLATFORM_CARD_REM: f32 = 11.8;

fn platform_display_name(sys: &systems::System) -> SharedString {
    if sys.id == "nes" {
        SharedString::new_static("Nintendo (NES)")
    } else {
        sys.name.clone().into()
    }
}

fn platform_logo_box(id: &str) -> (Rems, Rems) {
    match id {
        "psx" | "dreamcast" | "switch" | "switch2" | "xbox" | "gamegear" | "pce" | "pcecd"
        | "dos" | "win3x" | "scummvm" | "3do" | "wonderswan" | "neogeocd" => {
            (rems(5.25), rems(3.5))
        }
        _ => (rems(9.5), rems(3.25)),
    }
}

impl EmulatorsView {
    pub(super) fn render_platform_card(
        &self,
        sys: &'static systems::System,
        statuses: &[EngineStatus],
        handle: FocusHandle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let (radius, secondary_hover) = (cx.theme().radius_lg, cx.theme().secondary_hover);
        let (games, chosen, ready, bios_warn) = self.system_standing(&sys.id, statuses, cx);
        let needs_att = system_needs_attention(games, ready, bios_warn);
        let has_update = ready && self.system_has_update(&sys.id, statuses);
        let dl_pct = self.system_download_percent(&sys.id, cx);
        let (host, has_fp) = (Host::current(), irori_engines::flatpak::is_available());
        let choices = irori_engines::choices_for(&sys.id);
        let recommended = sys.recommended_engine_for(host, has_fp);
        let lead_choice = chosen
            .as_ref()
            .or(recommended.as_ref())
            .or_else(|| choices.first());
        let lead_closed_source = lead_choice
            .and_then(|ch| irori_engines::engine(&ch.engine))
            .is_some_and(|m| m.is_closed_source());
        let all_experimental = !choices.is_empty()
            && choices.iter().all(|ch| {
                statuses
                    .iter()
                    .find(|s| s.manifest.id == ch.engine)
                    .is_some_and(|s| s.manifest.experimental)
            });

        let accent = platform_accent(sys, c.primary);
        let badge: Option<AnyElement> = if let Some(pct) = dl_pct {
            Some(
                semantic_pill(
                    t_args(
                        "manage.emulators.progress.percent",
                        &[("percent", &format!("{pct:.0}"))],
                    ),
                    c.primary,
                    cx,
                )
                .into_any_element(),
            )
        } else if needs_att {
            let label = if bios_warn && ready {
                t("manage.emulators.platform.missing_bios")
            } else {
                t("manage.emulators.systems.needs_emulator")
            };
            Some(semantic_pill(label, c.warning, cx).into_any_element())
        } else if has_update {
            Some(
                semantic_pill(t("manage.emulators.platform.update"), c.info, cx).into_any_element(),
            )
        } else if ready {
            Some(
                semantic_pill(t("manage.emulators.tag.installed"), c.success, cx)
                    .into_any_element(),
            )
        } else if all_experimental {
            Some(neutral_pill(t("manage.emulators.tag.experimental"), cx).into_any_element())
        } else if lead_closed_source {
            Some(neutral_pill(t("manage.emulators.tag.closed_source"), cx).into_any_element())
        } else {
            None
        };

        let subtitle = if let Some(pct) = dl_pct {
            t_args(
                "manage.emulators.platform.downloading",
                &[("percent", &format!("{pct:.0}"))],
            )
            .to_string()
        } else {
            let lead = lead_choice.map(choice_name).unwrap_or_default();
            let extra = choices.len().saturating_sub(1);
            let base = if extra > 0 && !lead.is_empty() {
                format!("{lead} +{extra}")
            } else {
                lead
            };
            if games > 0 && !base.is_empty() {
                format!("{base} · {}", games_label(games))
            } else if games > 0 {
                games_label(games).to_string()
            } else {
                base
            }
        };

        let quick_install: Option<(EngineRef, bool)> = (!ready && dl_pct.is_none())
            .then(|| {
                let choice = recommended.as_ref().or_else(|| choices.first())?;
                let st = statuses.iter().find(|s| s.manifest.id == choice.engine)?;
                can_install_choice(choice, st, host, has_fp)
                    .then(|| (choice.clone(), st.is_installed()))
            })
            .flatten();

        let (logo_w, logo_h) = platform_logo_box(&sys.id);
        let logo_h = if badge.is_some() { rems(2.65) } else { logo_h };
        let logo = themed_system_logo(&sys.id, logo_w, logo_h, &sys.short, false, cx);
        let selector = format!("platform-card-{}", sys.id);
        let click_id = sys.id.clone();

        let trailing_action: AnyElement = if needs_att && bios_warn && ready {
            let sel = format!("card-bios-{}", sys.id);
            btn(
                ElementId::Name(sel.clone().into()),
                t("manage.emulators.card.bios"),
            )
            .debug_selector(move || sel.clone())
            .outline()
            .icon(IconName::Cpu)
            .on_click(|_, window, cx| {
                cx.stop_propagation();
                bios_dialog::open_bios_dialog(window, cx);
            })
            .into_any_element()
        } else if let Some((choice, eng_inst)) = quick_install {
            let (default_sys, sel) = (sys.id.clone(), format!("card-install-{}", sys.id));
            btn(
                ElementId::Name(sel.clone().into()),
                t("manage.emulators.install"),
            )
            .debug_selector(move || sel.clone())
            .map(|b| if needs_att { b.primary() } else { b.outline() })
            .icon(IconName::Download)
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                install_choice(&choice, eng_inst, cx);
                let (b, sys_id, chosen) = (backend(cx), default_sys.clone(), choice.clone());
                let worker = b.clone();
                drop(worker.spawn_blocking(move || b.set_system_engine(&sys_id, Some(&chosen))));
                this.ensure_ticker(window, cx);
            }))
            .into_any_element()
        } else {
            Icon::new(IconName::ChevronRight)
                .xsmall()
                .text_color(c.muted)
                .flex_shrink_0()
                .into_any_element()
        };

        v_flex()
            .id(ElementId::Name(selector.clone().into()))
            .debug_selector(move || selector.clone())
            .track_focus(&handle)
            .keyboard_focusable(cx)
            .cursor_pointer()
            .overflow_hidden()
            .rounded(radius)
            .bg(c.secondary)
            .border_1()
            .border_color(if needs_att {
                c.warning.opacity(0.55)
            } else {
                c.hairline
            })
            .hover(move |s| s.border_color(c.primary.opacity(0.55)).bg(secondary_hover))
            .on_click(move |_, window, cx| {
                platform_dialog::open_platform_dialog(click_id.clone(), window, cx);
            })
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(rems(5.6))
                    .px_4()
                    .when(badge.is_none(), |d| d.py_2p5())
                    .when(badge.is_some(), |d| d.pt_9().pb_2())
                    .bg(gpui_kit::linear_gradient(
                        175.,
                        gpui_kit::linear_color_stop(accent.opacity(0.04), 0.),
                        gpui_kit::linear_color_stop(accent.opacity(0.24), 1.),
                    ))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(logo)
                    .when_some(badge, |stage, pill| {
                        stage.child(div().absolute().top_2().right_2().child(pill))
                    }),
            )
            .child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_2p5()
                    .min_h(rems(4.6))
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(c.fg)
                                    .whitespace_normal()
                                    .child(platform_display_name(sys)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(if dl_pct.is_some() { c.primary } else { c.muted })
                                    .when(dl_pct.is_some(), |d| d.font_medium())
                                    .whitespace_normal()
                                    .child(subtitle),
                            ),
                    )
                    .child(div().flex_shrink_0().child(trailing_action)),
            )
            .when_some(dl_pct, |card, pct| {
                card.child(
                    div().w_full().h(px(3.)).bg(c.hairline).child(
                        div()
                            .h_full()
                            .w(relative((pct / 100.).clamp(0.05, 1.0)))
                            .bg(c.primary),
                    ),
                )
            })
            .into_any_element()
    }

    fn build_card_grid(
        &self,
        list: &[&'static systems::System],
        handles: Vec<FocusHandle>,
        statuses: &[EngineStatus],
        cols: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let cards: Vec<AnyElement> = list
            .iter()
            .zip(handles.iter().cloned())
            .map(|(sys, h)| self.render_platform_card(sys, statuses, h, cx))
            .collect();
        with_grid_arrows(
            card_grid(&self.grid_width, PLATFORM_CARD_REM, cards, window),
            handles,
            cols,
            false,
        )
    }

    pub(super) fn render_grid_body(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Option<usize>) {
        let Some(statuses) = self.statuses.clone() else {
            return (spinner_center().py_12().into_any_element(), None);
        };

        let query = self.query(cx);
        let visible: Vec<&'static systems::System> = self
            .ordered_systems(&statuses, cx)
            .into_iter()
            .filter(|sys| {
                let (games, _, ready, bios_warn) = self.system_standing(&sys.id, &statuses, cx);
                if self.attention_only {
                    if !system_needs_attention(games, ready, bios_warn) {
                        return false;
                    }
                } else if (self.installed_only && !ready) || !self.maker_filter.matches(&sys.maker)
                {
                    return false;
                }
                query.is_empty()
                    || sys.name.to_lowercase().contains(&query)
                    || sys.short.to_lowercase().contains(&query)
                    || sys.maker.to_lowercase().contains(&query)
                    || irori_engines::choices_for(&sys.id)
                        .iter()
                        .any(|ch| choice_name(ch).to_lowercase().contains(&query))
            })
            .collect();

        let matches = visible.len();
        if visible.is_empty() {
            return (
                EmptyState::new(IconName::SearchX, t("manage.emulators.platform.empty"))
                    .into_any_element(),
                Some(0),
            );
        }

        let should_split = self.maker_filter == MakerFilter::All
            && !self.installed_only
            && !self.attention_only
            && query.is_empty();
        let (yours, rest): (Vec<_>, Vec<_>) = if should_split {
            visible.iter().copied().partition(|sys| {
                let (games, _, ready, _) = self.system_standing(&sys.id, &statuses, cx);
                ready || games > 0 || self.system_download_percent(&sys.id, cx).is_some()
            })
        } else {
            (Vec::new(), visible)
        };

        self.card_handles
            .resize_with(yours.len() + rest.len(), || cx.focus_handle());
        let cols = card_grid_columns(&self.grid_width, PLATFORM_CARD_REM, u16::MAX, window);

        let section = |title: SharedString, grid: gpui_kit::Div, cx: &Context<Self>| {
            v_flex()
                .w_full()
                .gap_3()
                .child(caption(title, cx))
                .child(grid)
        };
        let grid = if !yours.is_empty() && !rest.is_empty() {
            let yours_h = self
                .card_handles
                .get(..yours.len())
                .unwrap_or_default()
                .to_vec();
            let rest_h = self
                .card_handles
                .get(yours.len()..)
                .unwrap_or_default()
                .to_vec();
            let yours_grid = self.build_card_grid(&yours, yours_h, &statuses, cols, window, cx);
            let rest_grid = self.build_card_grid(&rest, rest_h, &statuses, cols, window, cx);
            v_flex()
                .w_full()
                .gap_6()
                .child(section(
                    t_args(
                        "manage.emulators.section.yours",
                        &[("count", &yours.len().to_string())],
                    ),
                    yours_grid,
                    cx,
                ))
                .child(section(
                    t_args(
                        "manage.emulators.section.all",
                        &[("count", &rest.len().to_string())],
                    ),
                    rest_grid,
                    cx,
                ))
                .into_any_element()
        } else {
            let all_sys = if !yours.is_empty() { yours } else { rest };
            let handles = self
                .card_handles
                .get(..all_sys.len())
                .unwrap_or_default()
                .to_vec();
            self.build_card_grid(&all_sys, handles, &statuses, cols, window, cx)
                .into_any_element()
        };
        (grid, Some(matches))
    }
}

fn platform_accent(sys: &systems::System, fallback: gpui_kit::Hsla) -> gpui_kit::Hsla {
    sys.colors
        .first()
        .and_then(|hex| parse_hex_color(hex))
        .unwrap_or(fallback)
}
