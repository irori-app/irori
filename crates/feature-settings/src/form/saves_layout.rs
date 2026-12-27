//! Game saves. Keep the local action, recovery history and automation separate.
//! Cloud controls only appear for the owning store and supported builds.

use super::wave_card::{card, card_with_action};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_core::Runner;
use irori_ui::components::{CapsuleBtn, CapsuleBtnExt as _};
use irori_ui::i18n::t;
use irori_ui::{Route, navigate};

use crate::registry::FieldSpec;
use crate::widgets::{RowState, field_row, neutral_pill_tag};

use super::render::{divided_card, viewport_rem};
use super::{FormTarget, SettingsForm};

/// Minimum viewport width (in `rem`) for 2-column Saves Bento layout.
const TWO_COL_MIN_REM: f32 = 76.0;

fn is_handled_saves_field(spec: &FieldSpec) -> bool {
    matches!(
        spec.path,
        "panel.save-backups"
            | "iroriLudusaviAutoBackup"
            | "iroriLudusaviInterval"
            | "autoSyncSaves"
            | "panel.sync-saves"
            | "savesPath"
            | "gogSaves"
    )
}

impl SettingsForm {
    /// Render the revamped `FieldSection::CloudSaves` per-game layout.
    pub(super) fn render_saves_layout(
        &self,
        fields: &[&'static FieldSpec],
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if !matches!(self.target, FormTarget::Game(_)) || fields.is_empty() {
            return None;
        }
        let present = |path: &str| fields.iter().any(|f| f.path == path);
        let panel = self
            .save_backups_panel
            .as_ref()
            .filter(|_| present("panel.save-backups"));
        let missing = panel.is_some_and(|p| (p.is_missing)(cx));
        let summary = panel.map(|p| {
            let view = div()
                .id("row-panel.save-backups")
                .debug_selector(|| "row-panel.save-backups".into())
                .w_full()
                .min_w_0()
                .when(missing, |d| {
                    d.p_4().child(
                        div()
                            .mb_2()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(t(if irori_services_backups::ludusavi::can_install() {
                                "ui.backups.missing_description_install"
                            } else {
                                "ui.backups.missing_description"
                            })),
                    )
                })
                .child((p.render_summary)(cx));
            let link =
                CapsuleBtn::outline("open-save-defaults", t("settings.replay.view_defaults"))
                    .btn_icon(IconName::ChevronRight)
                    .on_press(|_, _, cx| navigate(Route::Settings("saves".into()), cx));
            card_with_action(
                t("settings.group.local_backups"),
                IconName::DatabaseBackup,
                first_tight,
                vec![view.into_any_element()],
                Some(link.into_any_element()),
                cx,
            )
        });
        let history = panel.and_then(|p| {
            let content = (p.render_history)(false, cx)?;
            let count = (p.backup_count)(cx);
            let badge = (count > 0).then(|| {
                neutral_pill_tag(SharedString::from(count.to_string()), cx).into_any_element()
            });
            Some(card_with_action(
                t("settings.group.backups"),
                IconName::FolderOpen,
                true,
                vec![
                    div()
                        .w_full()
                        .min_w_0()
                        .p_3()
                        .child(content)
                        .into_any_element(),
                ],
                badge,
                cx,
            ))
        });
        let automation = (!missing)
            .then(|| self.render_save_automation(fields, window, cx))
            .flatten();
        let cloud = self.render_cloud_saves_card(fields, true, window, cx);
        let has_both = history.is_some() && (automation.is_some() || cloud.is_some())
            || (automation.is_some() && cloud.is_some());
        let body = if viewport_rem(window) >= TWO_COL_MIN_REM && has_both {
            let column = || v_flex().gap_4().flex_1().min_w_0();
            let (left, right) = if let Some(history) = history {
                (
                    column().child(history),
                    column().children(automation).children(cloud),
                )
            } else {
                (column().children(automation), column().children(cloud))
            };
            h_flex()
                .w_full()
                .gap_4()
                .items_start()
                .child(left)
                .child(right)
                .into_any_element()
        } else {
            v_flex()
                .gap_4()
                .w_full()
                .children(history)
                .children(automation)
                .children(cloud)
                .into_any_element()
        };
        let extra_rows: Vec<AnyElement> = fields
            .iter()
            .copied()
            .filter(|f| !is_handled_saves_field(f))
            .map(|spec| self.render_field(spec, true, window, cx))
            .collect();
        let extra_card = (!extra_rows.is_empty()).then(|| divided_card(extra_rows, cx));

        Some(
            v_flex()
                .w_full()
                .max_w(rems(if has_both { 84. } else { 60. }))
                .gap_4()
                .children(summary)
                .child(body)
                .children(extra_card),
        )
    }

    fn render_saves_field_row(
        &self,
        spec: &'static FieldSpec,
        label_override: Option<SharedString>,
        stacked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let disabled_reason = self.disabled_reason(spec);
        let disabled = disabled_reason.is_some();
        let path = spec.path;
        let overridden = self.is_overridden(spec);
        let changed_from_default = self.is_changed_from_default(spec);
        let reset = (overridden || changed_from_default).then(|| self.reset_path_btn(path, cx));
        let tooltip = spec.tooltip_text();
        let mut row = RowState {
            label: label_override.unwrap_or_else(|| spec.label_text()),
            help: self.field_help(spec),
            tooltip: (!tooltip.is_empty()).then(|| (SharedString::new_static(path), tooltip)),
            // Card headers carry the store / Ludusavi context so rows stay uncluttered.
            tag: None,
            reset,
            changed_from_default,
            disabled_reason,
            error: self.errors.get(path).cloned(),
            stacked,
            ..RowState::default()
        };
        let control = self.render_control(spec, disabled, false, Some(&mut row), window, cx);
        let theme = cx.theme();
        field_row(row, control, cx)
            .id(ElementId::Name(format!("row-{path}").into()))
            .debug_selector(move || format!("row-{path}"))
            .when(self.highlighted_field == Some(path), |d| {
                d.rounded(theme.radius)
                    .bg(theme.primary.opacity(0.14))
                    .border_1()
                    .border_color(theme.primary.opacity(0.45))
            })
            .into_any_element()
    }

    fn render_save_automation(
        &self,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        const END: &str = "iroriLudusaviAutoBackup";
        const INTERVAL: &str = "iroriLudusaviInterval";
        let mut rows = Vec::new();
        let mut changed = false;
        for (path, label) in [
            (END, "settings.saves.after_session_short"),
            (INTERVAL, "settings.saves.while_playing_short"),
        ] {
            if let Some(spec) = fields.iter().copied().find(|f| f.path == path) {
                changed |= self.is_overridden(spec);
                rows.push(self.render_saves_field_row(
                    spec,
                    Some(t(label)),
                    path == INTERVAL,
                    window,
                    cx,
                ));
            }
        }
        if rows.is_empty() {
            return None;
        }
        // Do not clear a hidden field when displaying filtered search results.
        if rows.len() == 2 && changed {
            let reset =
                CapsuleBtn::ghost("save-automation-defaults", t("settings.field.use_default"))
                    .with_debug("save-automation-defaults")
                    .btn_icon(IconName::RotateCcw)
                    .on_press(cx.listener(|this, _, w, cx| {
                        this.reset_paired_fields(END, INTERVAL, w, cx);
                    }));
            rows.push(
                h_flex()
                    .w_full()
                    .justify_end()
                    .px_3()
                    .py_2()
                    .child(reset)
                    .into_any_element(),
            );
        }
        Some(card(
            t("settings.backup.auto_title"),
            IconName::Clock,
            true,
            rows,
            cx,
        ))
    }

    fn render_cloud_saves_card(
        &self,
        fields: &[&'static FieldSpec],
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let find = |path: &str| fields.iter().copied().find(|f| f.path == path);
        let mut rows: Vec<AnyElement> = Vec::new();

        if let Some(spec) = find("autoSyncSaves") {
            rows.push(self.render_saves_field_row(
                spec,
                Some(t("settings.saves.auto_sync_short")),
                false,
                window,
                cx,
            ));
        }
        if let Some(spec) = find("panel.sync-saves")
            && let Some(view) = self.panels.get(spec.path)
        {
            rows.push(
                div()
                    .id("row-panel.sync-saves")
                    .debug_selector(|| "row-panel.sync-saves".into())
                    .w_full()
                    .px_4()
                    .py_3()
                    .child(view.clone())
                    .into_any_element(),
            );
        }
        if let Some(spec) = find("savesPath") {
            rows.push(self.render_saves_field_row(spec, None, true, window, cx));
        }
        if let Some(spec) = find("gogSaves") {
            rows.push(self.render_launch_pair_section(spec, cx));
        }
        if rows.is_empty() {
            return None;
        }

        let store_badge = match &self.target {
            FormTarget::Game(id) => Some(SharedString::from(match &id.runner {
                Runner::Legendary => "Epic".to_string(),
                Runner::Gog => "GOG".to_string(),
                other => other.store_name().to_string(),
            })),
            _ => None,
        };
        Some(card_with_action(
            t("settings.group.cloud_saves"),
            IconName::Cloud,
            first_tight,
            rows,
            store_badge.map(|name| neutral_pill_tag(name, cx).into_any_element()),
            cx,
        ))
    }
}
