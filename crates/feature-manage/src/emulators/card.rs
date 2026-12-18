//! Platform showcase cards and responsive grid layout for [`EmulatorsView`].

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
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
use irori_ui::surface::hairline_color;

use super::ui::{
    MakerFilter, can_install_engine, choice_name, games_label, install_choice, neutral_pill,
    parse_hex_color, semantic_pill, system_needs_attention, themed_system_logo,
};
use super::{EmulatorsView, bios_dialog, platform_dialog};
use crate::common::{PILL, card_grid, card_grid_columns, with_grid_arrows};

/// Narrowest a platform showcase card gets before dropping a column, in rem.
/// Uncapped on wide and ultrawide displays so the grid fills the viewport proportionally.
pub(super) const PLATFORM_CARD_REM: f32 = 11.8;

/// Short display title for platform cards so long console names do not clip mid-word.
fn platform_display_name(sys: &systems::System) -> SharedString {
    if sys.id == "nes" {
        SharedString::new_static("Nintendo (NES)")
    } else {
        sys.name.clone().into()
    }
}

/// Balanced logo bounding box per console artwork aspect ratio.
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
        let theme = cx.theme();
        let (
            radius,
            primary,
            muted,
            foreground,
            secondary,
            secondary_hover,
            info,
            success,
            warning,
        ) = (
            theme.radius_lg,
            theme.primary,
            theme.muted_foreground,
            theme.foreground,
            theme.secondary,
            theme.secondary_hover,
            theme.info,
            theme.success,
            theme.warning,
        );
        let hairline = hairline_color(cx);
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
            .and_then(|c| irori_engines::engine(&c.engine))
            .is_some_and(|m| m.is_closed_source());
        let all_experimental = !choices.is_empty()
            && choices.iter().all(|c| {
                statuses
                    .iter()
                    .find(|s| s.manifest.id == c.engine)
                    .is_some_and(|s| s.manifest.experimental)
            });

        let accent = sys
            .colors
            .first()
            .and_then(|hex| parse_hex_color(hex))
            .unwrap_or(primary);
        let stage_tint = accent.opacity(0.10);
        let top_bar = accent.opacity(0.85);

        // Single highest-priority badge per card so narrow Steam Deck cards stay clean.
        let badge: Option<AnyElement> = if let Some(pct) = dl_pct {
            Some(
                semantic_pill(
                    t_args(
                        "manage.emulators.progress.percent",
                        &[("percent", &format!("{pct:.0}"))],
                    ),
                    primary,
                    cx,
                )
                .into_any_element(),
            )
        } else if needs_att {
            let att_label = if bios_warn && ready {
                t("manage.emulators.platform.missing_bios")
            } else {
                t("manage.emulators.systems.needs_emulator")
            };
            Some(semantic_pill(att_label, warning, cx).into_any_element())
        } else if has_update {
            Some(semantic_pill(t("manage.emulators.platform.update"), info, cx).into_any_element())
        } else if ready {
            Some(semantic_pill(t("manage.emulators.tag.installed"), success, cx).into_any_element())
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
                let can_dl = can_install_engine(&st.manifest, host, has_fp)
                    || (choice.core.is_some() && st.is_installed());
                can_dl.then(|| (choice.clone(), st.is_installed()))
            })
            .flatten();

        let (logo_w, logo_h) = platform_logo_box(&sys.id);
        let logo = themed_system_logo(&sys.id, logo_w, logo_h, &sys.short, false, cx);

        let sys_id = sys.id.clone();
        let selector = format!("platform-card-{}", sys.id);
        let click_id = sys.id.clone();

        let trailing_action: AnyElement = if needs_att && bios_warn && ready {
            let bios_sel = format!("card-bios-{}", sys.id);
            Button::new(ElementId::Name(format!("card-bios-{}", sys.id).into()))
                .debug_selector(move || bios_sel.clone())
                .outline()
                .xsmall()
                .rounded(PILL)
                .icon(IconName::Cpu)
                .label(t("manage.emulators.card.bios"))
                .on_click(|_, window, cx| {
                    cx.stop_propagation();
                    bios_dialog::open_bios_dialog(window, cx);
                })
                .into_any_element()
        } else if let Some((choice, eng_inst)) = quick_install {
            let install_sel = format!("card-install-{}", sys.id);
            let default_sys = sys.id.clone();
            let btn = Button::new(ElementId::Name(format!("card-install-{}", sys.id).into()))
                .debug_selector(move || install_sel.clone())
                .xsmall()
                .rounded(PILL)
                .icon(IconName::Download)
                .label(t("manage.emulators.install"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    install_choice(&choice, eng_inst, cx);
                    let b = backend(cx);
                    let sys_id = default_sys.clone();
                    let chosen = choice.clone();
                    let worker = b.clone();
                    drop(
                        worker.spawn_blocking(move || b.set_system_engine(&sys_id, Some(&chosen))),
                    );
                    this.ensure_ticker(window, cx);
                }));
            if needs_att {
                btn.primary().into_any_element()
            } else {
                btn.outline().into_any_element()
            }
        } else {
            Icon::new(IconName::ChevronRight)
                .xsmall()
                .text_color(muted)
                .flex_shrink_0()
                .into_any_element()
        };

        v_flex()
            .id(ElementId::Name(format!("platform-card-{sys_id}").into()))
            .debug_selector(move || selector.clone())
            .track_focus(&handle)
            .keyboard_focusable(cx)
            .cursor_pointer()
            .overflow_hidden()
            .rounded(radius)
            .bg(secondary)
            .border_1()
            .border_color(if needs_att {
                warning.opacity(0.55)
            } else {
                hairline
            })
            .hover(move |s| s.border_color(primary.opacity(0.55)).bg(secondary_hover))
            .on_click(move |_, window, cx| {
                platform_dialog::open_platform_dialog(click_id.clone(), window, cx);
            })
            .child(div().w_full().h(px(2.)).bg(top_bar))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(rems(6.2))
                    .px_4()
                    .when(badge.is_none(), |d| d.py_2p5())
                    .when(badge.is_some(), |d| d.pt_6().pb_2())
                    .bg(stage_tint)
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
                                    .text_color(foreground)
                                    .truncate()
                                    .child(platform_display_name(sys)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(if dl_pct.is_some() { primary } else { muted })
                                    .when(dl_pct.is_some(), |d| d.font_medium())
                                    .truncate()
                                    .child(subtitle),
                            ),
                    )
                    .child(div().flex_shrink_0().child(trailing_action)),
            )
            .when_some(dl_pct, |card, pct| {
                card.child(
                    div().w_full().h(px(3.)).bg(hairline).child(
                        div()
                            .h_full()
                            .w(relative((pct / 100.).clamp(0.05, 1.0)))
                            .bg(primary),
                    ),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_grid_body(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(statuses) = self.statuses.clone() else {
            return h_flex()
                .w_full()
                .py_12()
                .justify_center()
                .child(Spinner::new())
                .into_any_element();
        };

        let query = self.query(cx);
        let visible: Vec<&'static systems::System> = self
            .ordered_systems(&statuses, cx)
            .into_iter()
            .filter(|sys| {
                let (games, _, ready, bios_warn) = self.system_standing(&sys.id, &statuses, cx);
                if self.attention_only && !system_needs_attention(games, ready, bios_warn) {
                    return false;
                }
                if !self.attention_only {
                    if self.installed_only && !ready {
                        return false;
                    }
                    if !self.maker_filter.matches(&sys.maker) {
                        return false;
                    }
                }
                if query.is_empty() {
                    return true;
                }
                sys.name.to_lowercase().contains(&query)
                    || sys.short.to_lowercase().contains(&query)
                    || sys.maker.to_lowercase().contains(&query)
                    || irori_engines::choices_for(&sys.id)
                        .iter()
                        .any(|c| choice_name(c).to_lowercase().contains(&query))
            })
            .collect();

        if visible.is_empty() {
            return EmptyState::new(IconName::SearchX, t("manage.emulators.platform.empty"))
                .into_any_element();
        }

        let should_split = self.maker_filter == MakerFilter::All
            && !self.installed_only
            && !self.attention_only
            && query.is_empty();
        let (yours, rest): (Vec<&'static systems::System>, Vec<&'static systems::System>) =
            if should_split {
                visible.iter().copied().partition(|sys| {
                    let (games, _, ready, _) = self.system_standing(&sys.id, &statuses, cx);
                    ready || games > 0 || self.system_download_percent(&sys.id, cx).is_some()
                })
            } else {
                (Vec::new(), visible)
            };

        let total_cards = yours.len() + rest.len();
        self.card_handles
            .resize_with(total_cards, || cx.focus_handle());
        let cols = card_grid_columns(&self.grid_width, PLATFORM_CARD_REM, u16::MAX, window);

        if !yours.is_empty() && !rest.is_empty() {
            let yours_handles: Vec<FocusHandle> = self
                .card_handles
                .iter()
                .take(yours.len())
                .cloned()
                .collect();
            let rest_handles: Vec<FocusHandle> = self
                .card_handles
                .iter()
                .skip(yours.len())
                .cloned()
                .collect();
            let yours_cards: Vec<AnyElement> = yours
                .iter()
                .zip(yours_handles.iter().cloned())
                .map(|(sys, h)| self.render_platform_card(sys, &statuses, h, cx))
                .collect();
            let rest_cards: Vec<AnyElement> = rest
                .iter()
                .zip(rest_handles.iter().cloned())
                .map(|(sys, h)| self.render_platform_card(sys, &statuses, h, cx))
                .collect();
            let yours_grid = with_grid_arrows(
                card_grid(&self.grid_width, PLATFORM_CARD_REM, yours_cards, window),
                yours_handles,
                cols,
                false,
            );
            let rest_grid = with_grid_arrows(
                card_grid(&self.grid_width, PLATFORM_CARD_REM, rest_cards, window),
                rest_handles,
                cols,
                false,
            );
            v_flex()
                .w_full()
                .gap_6()
                .child(
                    v_flex()
                        .w_full()
                        .gap_3()
                        .child(caption(
                            t_args(
                                "manage.emulators.section.yours",
                                &[("count", &yours.len().to_string())],
                            ),
                            cx,
                        ))
                        .child(yours_grid),
                )
                .child(
                    v_flex()
                        .w_full()
                        .gap_3()
                        .child(caption(
                            t_args(
                                "manage.emulators.section.all",
                                &[("count", &rest.len().to_string())],
                            ),
                            cx,
                        ))
                        .child(rest_grid),
                )
                .into_any_element()
        } else {
            let all_sys = if !yours.is_empty() { yours } else { rest };
            let handles: Vec<FocusHandle> = self
                .card_handles
                .iter()
                .take(all_sys.len())
                .cloned()
                .collect();
            let cards: Vec<AnyElement> = all_sys
                .into_iter()
                .zip(handles.iter().cloned())
                .map(|(sys, h)| self.render_platform_card(sys, &statuses, h, cx))
                .collect();
            let grid = card_grid(&self.grid_width, PLATFORM_CARD_REM, cards, window);
            with_grid_arrows(grid, handles, cols, false).into_any_element()
        }
    }
}
