//! Dedicated Launch section layout ("Less is more"):
//! - Full-width compact `Presets` strip at the top (hidden on Steam).
//! - Structured 2-column Bento capped at `max_w(rems(84.))` (stacking cleanly
//!   to 1 column on narrow / Steam Deck viewports):
//!   - Left column (Execution): `Command` (with integrated borderless tonal
//!     `Command preview` footer) + `Wrappers & environment` (on-demand add/text
//!     shelves).
//!   - Right column (Ecosystem, Safety & Automation): `Integrations & behavior`
//!     (consolidating Achievements, Streaming, Integrations, Online, and Logging
//!     with multi-toggle chips), `Sandbox & isolation` (with active indicator),
//!     and `Companions & scripts` (unifying Actions beside Play, Programs
//!     alongside, and expandable Before & after scripts into one card).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_core::Runner;
use irori_ui::i18n::t;
use irori_ui::surface::hairline_color;

use crate::registry::FieldSpec;
use crate::widgets::{
    CAPSULE_RADIUS, RowState, group_header, group_panel, label_with_tooltip, semantic_pill_tag,
};

use super::{FormTarget, SettingsForm};

/// Minimum viewport width (in `rem`) for 2-column Launch Bento layout.
const TWO_COL_MIN_REM: f32 = 76.0;

fn is_handled_launch_field(spec: &FieldSpec) -> bool {
    matches!(
        spec.path,
        "panel.launchPresets"
            | "panel.steamLaunchOptions"
            | "launcherArgs"
            | "targetExe"
            | "language"
            | "iroriControllerProfile"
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
        let find = |path: &str| fields.iter().copied().find(|f| f.path == path);

        let presets_strip = find("panel.launchPresets").and_then(|spec| {
            let view = self.panels.get(spec.path)?;
            Some(
                group_panel(cx)
                    .id("row-panel.launchPresets")
                    .debug_selector(|| "row-panel.launchPresets".into())
                    .child(view.clone()),
            )
        });

        let has_presets = presets_strip.is_some();
        // When the top Presets strip is present, the outer `gap_4()` already
        // provides the exact vertical gap above the first row of cards.
        let col_first_tight = first_tight || has_presets;

        let command_card = self.render_launch_command_card(fields, col_first_tight, window, cx);
        let wrappers_card =
            self.render_launch_wrappers_card(fields, col_first_tight && command_card.is_none(), cx);
        let integrations_card =
            self.render_launch_integrations_card(fields, col_first_tight, window, cx);
        let sandbox_card = self.render_launch_sandbox_card(
            fields,
            col_first_tight && integrations_card.is_none(),
            window,
            cx,
        );
        let companions_card = self.render_launch_companions_card(
            fields,
            col_first_tight && integrations_card.is_none() && sandbox_card.is_none(),
            window,
            cx,
        );
        let extra_fields: Vec<&'static FieldSpec> = fields
            .iter()
            .copied()
            .filter(|f| !is_handled_launch_field(f))
            .collect();
        let extra_card = (!extra_fields.is_empty()).then(|| {
            let border = hairline_color(cx);
            extra_fields
                .into_iter()
                .enumerate()
                .fold(group_panel(cx), |card, (ix, spec)| {
                    card.child(
                        div()
                            .when(ix > 0, |d| d.border_t_1().border_color(border))
                            .child(self.render_field(spec, true, window, cx)),
                    )
                })
        });

        let left_has = command_card.is_some() || wrappers_card.is_some();
        let right_has =
            integrations_card.is_some() || sandbox_card.is_some() || companions_card.is_some();
        if !has_presets && !left_has && !right_has && extra_card.is_none() {
            return None;
        }

        let viewport_rem =
            f32::from(irori_ui::style::visible_size(window).width) / f32::from(window.rem_size());
        let two_col = viewport_rem >= TWO_COL_MIN_REM && left_has && right_has;

        let body: AnyElement = if two_col {
            h_flex()
                .w_full()
                .gap_5()
                .items_start()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .children(command_card)
                        .children(wrappers_card),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .children(integrations_card)
                        .children(sandbox_card)
                        .children(companions_card),
                )
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .min_w_0()
                .children(command_card)
                .children(wrappers_card)
                .children(integrations_card)
                .children(sandbox_card)
                .children(companions_card)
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

    /// Compact 2-up cell inside `Command` pairing `Game language` and
    /// `Controller remap profile` side by side on non-Steam desktop viewports.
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
        let theme = cx.theme();
        let (muted_fg, primary, radius) = (theme.muted_foreground, theme.primary, theme.radius);
        let reset = (overridden || changed).then(|| {
            Button::new(ElementId::Name(format!("reset-{path}").into()))
                .debug_selector(move || format!("reset-{path}"))
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .tooltip(t("settings.field.use_default"))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.reset_field(path, window, cx)),
                )
        });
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
        let highlighted = self.highlighted_field == Some(path);
        v_flex()
            .id(ElementId::Name(format!("row-{path}").into()))
            .debug_selector(move || format!("row-{path}"))
            .flex_1()
            .min_w_0()
            .px_4()
            .py_3()
            .gap_1p5()
            .when(highlighted, |d| {
                d.rounded(radius)
                    .bg(primary.opacity(0.14))
                    .border_1()
                    .border_color(primary.opacity(0.45))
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
                            .child(label_with_tooltip(row.label, row.tooltip, muted_fg))
                            .when(overridden, |r| {
                                r.child(semantic_pill_tag(
                                    t("settings.field.overridden"),
                                    primary,
                                    cx,
                                ))
                            }),
                    )
                    .children(reset),
            )
            .child(control)
            .when_some(row.error, |col, err| {
                col.child(div().text_xs().text_color(cx.theme().danger).child(err))
            })
            .into_any_element()
    }

    /// Left Column Card 1: `Command` (Steam launch options / args / executable /
    /// language + controller profile / native runtime + integrated tonal
    /// `HowItStartsPanel` preview footer).
    fn render_launch_command_card(
        &self,
        fields: &[&'static FieldSpec],
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let find = |path: &str| fields.iter().copied().find(|f| f.path == path);
        let border = hairline_color(cx);
        let is_steam = matches!(&self.target, FormTarget::Game(id) if id.runner == Runner::Steam);
        let pair_lang_ctrl = !is_steam
            && find("language").is_some()
            && find("iroriControllerProfile").is_some()
            && f32::from(irori_ui::style::visible_size(window).width)
                / f32::from(window.rem_size())
                >= TWO_COL_MIN_REM;
        let mut rows: Vec<AnyElement> = Vec::new();

        for path in ["panel.steamLaunchOptions", "launcherArgs", "targetExe"] {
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
                    .child(self.render_command_half_cell(lang, window, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .border_l_1()
                            .border_color(border)
                            .child(self.render_command_half_cell(ctrl, window, cx)),
                    )
                    .into_any_element(),
            );
        } else {
            for path in ["language", "iroriControllerProfile"] {
                if let Some(spec) = find(path) {
                    rows.push(self.render_field(spec, true, window, cx));
                }
            }
        }

        for path in ["steamRuntime", "iroriRosetta"] {
            if let Some(spec) = find(path) {
                rows.push(self.render_field(spec, true, window, cx));
            }
        }

        let preview_footer = find("panel.howItStarts").and_then(|spec| {
            let view = self.panels.get(spec.path)?;
            Some(
                div()
                    .id("row-panel.howItStarts")
                    .debug_selector(|| "row-panel.howItStarts".into())
                    .w_full()
                    .px_4()
                    .py_3()
                    .bg(cx.theme().muted.opacity(0.45))
                    .child(view.clone())
                    .into_any_element(),
            )
        });

        if rows.is_empty() && preview_footer.is_none() {
            return None;
        }

        let mut card = rows
            .into_iter()
            .enumerate()
            .fold(group_panel(cx), |card, (ix, el)| {
                card.child(
                    div()
                        .when(ix > 0, |d| d.border_t_1().border_color(border))
                        .child(el),
                )
            });
        let has_rows = fields.iter().any(|f| {
            matches!(
                f.path,
                "panel.steamLaunchOptions"
                    | "launcherArgs"
                    | "targetExe"
                    | "language"
                    | "iroriControllerProfile"
                    | "steamRuntime"
                    | "iroriRosetta"
            )
        });
        if let Some(footer) = preview_footer {
            card = card.child(
                div()
                    .when(has_rows, |d| d.border_t_1().border_color(border))
                    .child(footer),
            );
        }

        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .child(group_header(
                    t("settings.group.command"),
                    None,
                    first_tight,
                    cx,
                ))
                .child(card),
        )
    }

    /// Left Column Card 2: `Wrappers & environment` with on-demand add/edit shelves.
    fn render_launch_wrappers_card(
        &self,
        fields: &[&'static FieldSpec],
        first_tight: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let pair_specs: Vec<&'static FieldSpec> = ["wrapperOptions", "enviromentOptions"]
            .into_iter()
            .filter_map(|p| fields.iter().copied().find(|f| f.path == p))
            .collect();
        if pair_specs.is_empty() {
            return None;
        }
        let border = hairline_color(cx);
        let card = pair_specs
            .into_iter()
            .enumerate()
            .fold(group_panel(cx), |card, (ix, spec)| {
                card.child(
                    div()
                        .when(ix > 0, |d| d.border_t_1().border_color(border))
                        .child(self.render_launch_pair_section(spec, cx)),
                )
            });
        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .child(group_header(
                    t("settings.group.wrappers_and_environment"),
                    None,
                    first_tight,
                    cx,
                ))
                .child(card),
        )
    }
}
