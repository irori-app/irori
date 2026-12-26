//! Dedicated Launch section layout ("Less is more"):
//! - Full-width compact `Presets` strip at the top (hidden on Steam).
//! - Structured 2-column Bento capped at `max_w(rems(84.))` (stacking cleanly
//!   to 1 column on narrow / Steam Deck viewports):
//!   - Left column: command, preview and integrations.
//!   - Right column: wrappers, environment, companions, scripts and sandbox.

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_core::Runner;
use irori_ui::components::label_with_tooltip;
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;

use crate::registry::FieldSpec;
use crate::widgets::{RowState, group_panel, semantic_pill_tag};

use super::render::divided_card;
use super::{FormTarget, SettingsForm};

// Wrap against the available content width after both navigation rails and
// padding. Each nested control needs its own space for the label and reset.
const COLUMN_REM: f32 = 29.;
const CONTROL_REM: f32 = 18.5;

fn is_handled_launch_field(spec: &FieldSpec) -> bool {
    matches!(
        spec.path,
        "panel.launchPresets"
            | "panel.steamLaunchOptions"
            | "launcherArgs"
            | "targetExe"
            | "iroriWorkingDir"
            | "iroriSessionTrackMode"
            | "iroriSessionTrackProcess"
            | "iroriSessionTrackFolder"
            | "language"
            | "iroriControllerProfile"
            | "iroriScControllerProfile"
            | "iroriVirtualXboxPad"
            | "steamRuntime"
            | "iroriRosetta"
            | "panel.howItStarts"
            | "wrapperOptions"
            | "enviromentOptions"
            | "iroriDiscordPresence"
            | "iroriInSunshine"
            | "iroriSteamOverlay"
            | "iroriSteamAppId"
            | "offlineMode"
            | "ignoreGameUpdates"
            | "verboseLogs"
            | "panel.actions"
            | "panel.launchPrograms"
    ) || matches!(
        spec.group,
        "settings.group.sandbox" | "settings.group.scripts"
    )
}

impl SettingsForm {
    /// Render the revamped `FieldSection::Launch` layout for both per-game
    /// settings and `Settings -> Game defaults -> Launch`.
    pub(super) fn render_launch_layout(
        &self,
        fields: &[&'static FieldSpec],
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if fields.is_empty() {
            return None;
        }
        let presets_strip = fields
            .iter()
            .copied()
            .find(|f| f.path == "panel.launchPresets")
            .and_then(|spec| self.panels.get(spec.path))
            .map(|view| {
                group_panel(cx)
                    .id("row-panel.launchPresets")
                    .debug_selector(|| "row-panel.launchPresets".into())
                    .child(view.clone())
            });

        let col_first_tight = first_tight || presets_strip.is_some();
        let command_card = self.render_launch_command_card(fields, col_first_tight, window, cx);
        let integrations_card = self.render_launch_integrations_card(
            fields,
            col_first_tight && command_card.is_none(),
            window,
            cx,
        );
        let left_has = command_card.is_some() || integrations_card.is_some();
        let right_tight = col_first_tight;
        let wrappers_card = self.render_launch_wrappers_card(fields, right_tight, cx);
        let companions_card = self.render_launch_companions_card(
            fields,
            right_tight && wrappers_card.is_none(),
            window,
            cx,
        );
        let sandbox_card = self.render_launch_sandbox_card(
            fields,
            right_tight && wrappers_card.is_none() && companions_card.is_none(),
            window,
            cx,
        );
        let extra_rows: Vec<AnyElement> = fields
            .iter()
            .copied()
            .filter(|f| !is_handled_launch_field(f))
            .map(|spec| self.render_field(spec, true, window, cx))
            .collect();
        let extra_card = (!extra_rows.is_empty()).then(|| divided_card(extra_rows, cx));

        let right_has =
            wrappers_card.is_some() || sandbox_card.is_some() || companions_card.is_some();
        if presets_strip.is_none() && !left_has && !right_has && extra_card.is_none() {
            return None;
        }

        let body: AnyElement = if left_has && right_has {
            h_flex()
                .w_full()
                .gap_5()
                .flex_wrap()
                .items_start()
                .child(
                    v_flex()
                        .flex_1()
                        .flex_basis(rems(COLUMN_REM))
                        .min_w_0()
                        .children(command_card)
                        .children(integrations_card),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .flex_basis(rems(COLUMN_REM))
                        .min_w_0()
                        .children(wrappers_card)
                        .children(companions_card)
                        .children(sandbox_card),
                )
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .min_w_0()
                .children(command_card)
                .children(integrations_card)
                .children(wrappers_card)
                .children(companions_card)
                .children(sandbox_card)
                .into_any_element()
        };

        Some(
            v_flex()
                .w_full()
                .max_w(rems(84.))
                .gap_4()
                .children(presets_strip)
                .child(body)
                .children(extra_card),
        )
    }

    fn render_command_half_cell(
        &self,
        spec: &'static FieldSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let disabled_reason = self.disabled_reason(spec);
        let disabled = disabled_reason.is_some();
        let path = spec.path;
        let overridden = self.is_overridden(spec);
        let changed = self.is_changed_from_default(spec);
        let tooltip = spec.tooltip_text();
        let c = UiColors::of(cx);
        let radius = cx.theme().radius;
        let reset = (overridden || changed).then(|| self.reset_path_btn(path, cx));
        let mut row = RowState {
            label: spec.label_text(),
            help: self.field_help(spec),
            tooltip: (!tooltip.is_empty()).then(|| (SharedString::new_static(path), tooltip)),
            disabled_reason,
            error: self.errors.get(path).cloned(),
            stacked: true,
            ..Default::default()
        };
        let control = self.render_control(spec, disabled, true, Some(&mut row), window, cx);
        v_flex()
            .id(ElementId::Name(format!("row-{path}").into()))
            .debug_selector(move || format!("row-{path}"))
            .flex_1()
            .flex_basis(rems(CONTROL_REM))
            .min_w_0()
            .px_4()
            .py_3()
            .gap_1p5()
            .when(self.highlighted_field == Some(path), |d| {
                d.rounded(radius)
                    .bg(c.primary.opacity(0.14))
                    .border_1()
                    .border_color(c.primary.opacity(0.45))
            })
            .when(self.highlighted_field != Some(path) && changed, |d| {
                d.bg(c.warning.opacity(0.08))
                    .border_l_2()
                    .border_color(c.warning)
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .min_w_0()
                            .items_center()
                            .gap_1p5()
                            .child(label_with_tooltip(row.label, row.tooltip, cx))
                            .when(overridden && !changed, |r| {
                                r.child(semantic_pill_tag(
                                    t("settings.field.overridden"),
                                    c.primary,
                                    cx,
                                ))
                            }),
                    )
                    .children(reset),
            )
            .child(control)
            .when_some(row.error, |col, err| {
                col.child(div().text_xs().text_color(c.danger).child(err))
            })
            .into_any_element()
    }

    fn render_launch_command_card(
        &self,
        fields: &[&'static FieldSpec],
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let find = |path: &str| fields.iter().copied().find(|f| f.path == path);
        let c = UiColors::of(cx);
        let is_steam = matches!(&self.target, FormTarget::Game(id) if id.runner == Runner::Steam);
        let pair_lang_ctrl =
            !is_steam && find("language").is_some() && find("iroriControllerProfile").is_some();
        let mut rows: Vec<AnyElement> = Vec::new();

        for path in [
            "panel.steamLaunchOptions",
            "launcherArgs",
            "targetExe",
            "iroriWorkingDir",
            "iroriSessionTrackMode",
            "iroriSessionTrackProcess",
            "iroriSessionTrackFolder",
        ] {
            let Some(spec) = find(path) else {
                continue;
            };
            if path == "panel.steamLaunchOptions" {
                if let Some(view) = self.panels.get(path) {
                    rows.push(
                        div()
                            .id("row-panel.steamLaunchOptions")
                            .debug_selector(|| "row-panel.steamLaunchOptions".into())
                            .w_full()
                            .px_4()
                            .py_3()
                            .child(view.clone())
                            .into_any_element(),
                    );
                }
            } else {
                rows.push(self.render_field(spec, true, window, cx));
            }
        }

        if pair_lang_ctrl
            && let (Some(lang), Some(ctrl)) = (find("language"), find("iroriControllerProfile"))
        {
            rows.push(
                h_flex()
                    .w_full()
                    .items_stretch()
                    .flex_wrap()
                    .child(self.render_command_half_cell(lang, window, cx))
                    .child(self.render_command_half_cell(ctrl, window, cx))
                    .into_any_element(),
            );
        } else {
            for path in ["language", "iroriControllerProfile"] {
                if let Some(spec) = find(path) {
                    rows.push(self.render_field(spec, true, window, cx));
                }
            }
        }

        if let Some(spec) = find("iroriScControllerProfile")
            && (self.sc_controller.available
                || self
                    .effective
                    .sc_controller_profile
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty()))
        {
            rows.push(self.render_field(spec, true, window, cx));
        }

        if cfg!(target_os = "linux")
            && let Some(spec) = find("iroriVirtualXboxPad")
        {
            rows.push(self.render_field(spec, true, window, cx));
        }

        for path in ["steamRuntime", "iroriRosetta"] {
            if let Some(spec) = find(path) {
                rows.push(self.render_field(spec, true, window, cx));
            }
        }

        if let Some(spec) = find("panel.howItStarts")
            && let Some(view) = self.panels.get(spec.path)
        {
            rows.push(
                div()
                    .id("row-panel.howItStarts")
                    .debug_selector(|| "row-panel.howItStarts".into())
                    .w_full()
                    .px_4()
                    .py_3()
                    .bg(c.muted_bg.opacity(0.45))
                    .child(view.clone())
                    .into_any_element(),
            );
        }

        (!rows.is_empty()).then(|| {
            super::wave_card::card(
                t("settings.group.command"),
                gpui_kit::assets::IconName::Terminal,
                first_tight,
                rows,
                cx,
            )
        })
    }

    fn render_launch_wrappers_card(
        &self,
        fields: &[&'static FieldSpec],
        first_tight: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let rows: Vec<AnyElement> = ["wrapperOptions", "enviromentOptions"]
            .into_iter()
            .filter_map(|p| fields.iter().copied().find(|f| f.path == p))
            .map(|spec| self.render_launch_pair_section(spec, cx))
            .collect();
        (!rows.is_empty()).then(|| {
            super::wave_card::card(
                t("settings.group.wrappers_and_environment"),
                gpui_kit::assets::IconName::FileBraces,
                first_tight,
                rows,
                cx,
            )
        })
    }
}
