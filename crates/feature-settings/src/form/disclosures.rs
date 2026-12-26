//! Collapsible sections shared by the settings forms.
use super::{
    SettingsForm,
    render::{GroupLayout, divided_card},
};
use crate::{registry::FieldSpec, widgets::disclosure_row};
use gpui_kit::{Context, Div, SharedString, Window, assets::IconName};
use irori_ui::i18n::t;

impl SettingsForm {
    pub(super) fn scripts_has_content(&self, fields: &[&'static FieldSpec]) -> bool {
        fields.iter().any(|spec| {
            let has_value = match spec.path {
                "iroriBeforeLaunchScriptAlongside" => self.bool_value(spec.path),
                _ => self
                    .value(spec.path)
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| !s.trim().is_empty()),
            };
            has_value
                || self.highlighted_field == Some(spec.path)
                || self.errors.contains_key(spec.path)
                || self.is_overridden(spec)
                || self.is_changed_from_default(spec)
        })
    }

    pub(super) fn render_disclosure_group_card(
        &self,
        group: &'static str,
        fields: &[&'static FieldSpec],
        layout: GroupLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_scripts = group == "settings.group.scripts";
        let (id, icon, title, badge, expanded) = if group == "settings.group.upscalers" {
            let active = fields
                .iter()
                .filter(|f| self.bool_value(f.path) && f.path != "iroriDlssIndicator")
                .count();
            (
                "upscalers-disclosure",
                IconName::Scaling,
                t("settings.graphics.upgrade_title"),
                (active > 0).then(|| SharedString::from(active.to_string())),
                self.upscalers_expanded,
            )
        } else if is_scripts {
            (
                "scripts-group-disclosure",
                IconName::Terminal,
                t("settings.group.scripts"),
                None,
                self.scripts_expanded || self.scripts_has_content(fields),
            )
        } else {
            let attention = fields
                .iter()
                .filter(|s| {
                    self.is_overridden(s)
                        || self.errors.contains_key(s.path)
                        || self.highlighted_field == Some(s.path)
                })
                .count();
            let force_open = self.bool_value("iroriNoWine")
                || fields.iter().any(|s| {
                    self.highlighted_field == Some(s.path) || self.errors.contains_key(s.path)
                });
            (
                "wine-advanced-disclosure",
                IconName::SlidersHorizontal,
                t("settings.page.advanced"),
                (attention > 0).then(|| SharedString::from(attention.to_string())),
                self.wine_advanced_expanded || force_open,
            )
        };
        let mut rows = vec![disclosure_row(
            id,
            Some(icon),
            title,
            badge,
            expanded,
            cx,
            cx.listener(move |this, _, _, cx| {
                if is_scripts {
                    this.scripts_expanded = !expanded;
                } else if group == "settings.group.upscalers" {
                    this.upscalers_expanded = !expanded;
                } else {
                    this.wine_advanced_expanded = !expanded;
                }
                cx.notify();
            }),
        )];
        if expanded {
            rows.extend(
                fields
                    .iter()
                    .map(|spec| self.render_field(spec, layout.narrow_rail, window, cx)),
            );
        }
        divided_card(rows, cx)
    }
}
