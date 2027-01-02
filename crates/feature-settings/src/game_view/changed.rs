//! Rendering for `GameSection::Changed`: shows regular form overrides plus
//! readable summary rows with 1-click Open and Reset actions for overrides
//! managed by dedicated panels (`iroriGameHud`, `iroriLsfg`, `iroriSmoothMotion`,
//! `iroriVkBasalt`, `iroriOptiscaler`, `iroriEngine*`, etc.) so `Changed` is
//! never blank or cryptic when `overridden_count() > 0`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement as _, ParentElement as _, Styled as _, Window, div,
    rems,
};
use irori_settings_registry::game_changes::{
    PanelOverrideInfo, describe_panel_override as describe_override,
};
use irori_ui::backend;
use irori_ui::i18n::t;

use super::GameSettingsView;
use crate::widgets::{CAPSULE_RADIUS, RowState, disclosure_row, field_row, group_panel};
#[cfg(test)]
use {
    super::GameSection,
    irori_settings_schema::{GameHudMode, GameSettings},
};

impl GameSettingsView {
    pub(super) fn render_changed(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let form = self.form.read(cx);
        let has_form_rows = form.visible_count() > 0 || form.has_undo(cx);
        let wide = has_form_rows && form.changed_wide(window);
        let unmatched = form.unmatched_overridden_keys(cx);
        if unmatched.is_empty() {
            return self.form.clone().into_any_element();
        }
        let settings = backend(cx).settings.game(&self.id);
        let app = backend(cx).settings.app();
        let defaults = crate::store_sandbox::game_defaults_for(&app, self.id.runner.clone());
        let valid_sections = self.sections(cx);
        let hairline = irori_ui::surface::hairline_color(cx);

        let panel_count = unmatched.len();
        let expanded = form.changed_expanded("panels", panel_count);
        let panel_header = disclosure_row(
            "changed-toggle-panels",
            Some(IconName::Layers),
            t("settings.game.changed.panels_heading"),
            Some(panel_count.to_string().into()),
            expanded,
            cx,
            cx.listener(move |this, _, _, cx| {
                this.form
                    .update(cx, |f, cx| f.set_changed_expanded("panels", !expanded, cx));
            }),
        );
        let panel_card = unmatched
            .into_iter()
            .take(if expanded { panel_count } else { 0 })
            .fold(group_panel(cx).child(panel_header), |card, key| {
                let info: PanelOverrideInfo = describe_override(&key, &settings, Some(&defaults));
                let row = RowState {
                    label: info.label,
                    help: info.summary,
                    hide_overridden_pill: true,
                    ..Default::default()
                };
                let open_target = info.target.filter(|sec| valid_sections.contains(sec));
                let key_reset = key.clone();
                let open_btn = open_target.map(|sec| {
                    Button::new(ElementId::Name(format!("changed-open-{key}").into()))
                        .outline()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .label(t("settings.game.changed.open_panel"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open(sec, window, cx);
                        }))
                });
                let reset_btn = Button::new(ElementId::Name(format!("changed-reset-{key}").into()))
                    .ghost()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::RotateCcw)
                    .label(t("settings.game.reset_all.confirm"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        backend(cx)
                            .settings
                            .set_game_value(&this.id, &key_reset, None);
                        cx.notify();
                    }));
                let control = h_flex()
                    .gap_2()
                    .items_center()
                    .children(open_btn)
                    .child(reset_btn)
                    .into_any_element();
                card.child(
                    div()
                        .border_t_1()
                        .border_color(hairline)
                        .child(field_row(row, control, cx)),
                )
            });

        v_flex()
            .w_full()
            .max_w(if wide { rems(84.) } else { rems(60.) })
            .gap_4()
            .when(has_form_rows, |col| col.child(self.form.clone()))
            .child(panel_card)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
