//! Right-column cards for the Launch section layout (`Integrations & behavior`,
//! `Sandbox`, and `Companions & scripts`), paired with [`super::launch_layout`].

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div,
};
use irori_ui::components::{SectionCard, divided_stack, label_with_tooltip};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;
use serde_json::Value;

use crate::registry::FieldSpec;
use crate::widgets::{disclosure_row, neutral_pill_tag, semantic_pill_tag};

use super::SettingsForm;
use super::render::{ChipSpec, reset_icon_btn, selectable_chip, titled_section};

struct LaunchChipGroup<'a> {
    id: &'static str,
    label: SharedString,
    tooltip: SharedString,
    tag: Option<&'static str>,
    specs: &'a [&'static FieldSpec],
}

impl SettingsForm {
    /// Right Column Card 1: `Integrations & behavior` (consolidates Presence &
    /// streaming chips, Steam overlay, Steam app ID, runner-aware Store
    /// behavior chips, and Detailed launch log; falls back to `Logging` header
    /// when only `verboseLogs` is present in `Game defaults`).
    pub(super) fn render_launch_integrations_card(
        &self,
        fields: &[&'static FieldSpec],
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let find = |path: &str| fields.iter().copied().find(|f| f.path == path);
        let mut rows: Vec<AnyElement> = Vec::new();

        let presence_specs: Vec<&'static FieldSpec> = ["iroriDiscordPresence", "iroriInSunshine"]
            .into_iter()
            .filter_map(find)
            .collect();
        let has_presence = !presence_specs.is_empty();
        if has_presence {
            rows.push(self.render_launch_chip_group_row(
                LaunchChipGroup {
                    id: "launch-presence-group",
                    label: t("settings.launch.presence_streaming"),
                    tooltip: t("settings.launch.presence_streaming_tip"),
                    tag: None,
                    specs: &presence_specs,
                },
                |spec| match spec.path {
                    "iroriDiscordPresence" => "Discord".into(),
                    "iroriInSunshine" => "Sunshine".into(),
                    _ => spec.label_text(),
                },
                cx,
            ));
        }

        let mut has_steam_rows = false;
        for path in ["iroriSteamOverlay", "iroriSteamAppId"] {
            if let Some(spec) = find(path) {
                has_steam_rows = true;
                rows.push(self.render_field(spec, true, window, cx));
            }
        }

        let store_specs: Vec<&'static FieldSpec> = ["offlineMode", "ignoreGameUpdates"]
            .into_iter()
            .filter_map(find)
            .collect();
        let has_store = !store_specs.is_empty();
        if has_store {
            let tag = store_specs
                .iter()
                .any(|s| s.path == "offlineMode")
                .then_some("Epic");
            rows.push(self.render_launch_chip_group_row(
                LaunchChipGroup {
                    id: "launch-store-group",
                    label: t("settings.launch.store_behavior"),
                    tooltip: t("settings.launch.store_behavior_tip"),
                    tag,
                    specs: &store_specs,
                },
                |spec| spec.label_text(),
                cx,
            ));
        }

        if let Some(spec) = find("verboseLogs") {
            rows.push(self.render_field(spec, true, window, cx));
        }
        if rows.is_empty() {
            return None;
        }
        let header_title = if has_presence || has_steam_rows || has_store {
            t("settings.launch.integrations_behavior")
        } else {
            t("settings.group.logging")
        };
        Some(titled_section(header_title, first_tight, rows))
    }

    fn render_launch_chip_group_row(
        &self,
        group: LaunchChipGroup<'_>,
        chip_label: impl Fn(&FieldSpec) -> SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let overridden_paths: Vec<&'static str> = group
            .specs
            .iter()
            .filter(|s| self.is_overridden(s))
            .map(|s| s.path)
            .collect();
        let changed_paths: Vec<&'static str> = group
            .specs
            .iter()
            .filter(|s| self.is_changed_from_default(s))
            .map(|s| s.path)
            .collect();
        let has_overridden = !overridden_paths.is_empty();
        let has_changed = !changed_paths.is_empty();
        let reset_paths = if has_overridden {
            overridden_paths
        } else {
            changed_paths
        };
        let reset_btn = (!reset_paths.is_empty()).then(|| {
            reset_icon_btn(
                ElementId::Name(format!("reset-{}", group.id).into()),
                None,
                Box::new(cx.listener(move |this, _, window, cx| {
                    for p in &reset_paths {
                        this.reset_field(p, window, cx);
                    }
                })),
            )
        });
        let chips = h_flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .children(group.specs.iter().map(|spec| {
                let path = spec.path;
                let active = self.bool_value(path);
                let tip = spec.tooltip_text();
                selectable_chip(
                    ChipSpec {
                        id: format!("launch-chip-{path}").into(),
                        debug_id: Some(format!("row-{path}").into()),
                        label: chip_label(spec),
                        tooltip: (!tip.is_empty()).then_some(tip),
                        active: active || self.highlighted_field == Some(path),
                        show_check: active,
                        accent_border: self.is_overridden(spec),
                        wide_padding: true,
                    },
                    Box::new(cx.listener(move |this, _, window, cx| {
                        this.write(path, Value::Bool(!active), window, cx);
                    })),
                    cx,
                )
            }))
            .children(reset_btn);
        h_flex()
            .w_full()
            .flex_wrap()
            .px_4()
            .py_3()
            .gap_2p5()
            .items_center()
            .justify_between()
            .when(has_changed, |d| {
                d.bg(c.warning.opacity(0.08))
                    .border_l_2()
                    .border_color(c.warning)
            })
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(label_with_tooltip(
                        group.label,
                        Some((group.id.into(), group.tooltip)),
                        cx,
                    ))
                    .when_some(group.tag, |r, t_str| r.child(neutral_pill_tag(t_str, cx)))
                    .when(has_overridden && !has_changed, |r| {
                        r.child(semantic_pill_tag(
                            t("settings.field.overridden"),
                            c.primary,
                            cx,
                        ))
                    }),
            )
            .child(chips)
            .into_any_element()
    }

    /// Right Column Card 2: `Sandbox` (with semantic `Active` pill when enabled).
    pub(super) fn render_launch_sandbox_card(
        &self,
        fields: &[&'static FieldSpec],
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let rows: Vec<AnyElement> = fields
            .iter()
            .copied()
            .filter(|f| f.group == "settings.group.sandbox")
            .map(|spec| self.render_field(spec, true, window, cx))
            .collect();
        if rows.is_empty() {
            return None;
        }
        let active =
            self.bool_value("iroriSandbox.noNetwork") || self.bool_value("iroriSandbox.noHome");
        let badge = active.then(|| {
            semantic_pill_tag(
                t("settings.launch.sandbox_active"),
                UiColors::of(cx).primary,
                cx,
            )
            .into_any_element()
        });
        Some(
            v_flex().w_full().min_w_0().child(
                SectionCard::new()
                    .title(t("settings.group.sandbox"))
                    .opt_header_trailing(badge)
                    .first(first_tight)
                    .rows(rows),
            ),
        )
    }

    /// Right Column Card 3: `Companions & scripts` (unifies Actions beside Play,
    /// Programs alongside, and expandable Before & after scripts).
    pub(super) fn render_launch_companions_card(
        &self,
        fields: &[&'static FieldSpec],
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let find = |path: &str| fields.iter().copied().find(|f| f.path == path);
        let c = UiColors::of(cx);
        let mut sections: Vec<AnyElement> = Vec::new();

        for path in ["panel.actions", "panel.launchPrograms"] {
            if find(path).is_some()
                && let Some(view) = self.panels.get(path)
            {
                sections.push(
                    div()
                        .id(ElementId::Name(format!("row-{path}").into()))
                        .debug_selector(move || format!("row-{path}"))
                        .w_full()
                        .child(view.clone())
                        .into_any_element(),
                );
            }
        }

        let script_fields: Vec<&'static FieldSpec> = fields
            .iter()
            .copied()
            .filter(|f| f.group == "settings.group.scripts")
            .collect();
        if !script_fields.is_empty() {
            let expanded = self.scripts_expanded || self.scripts_has_content(&script_fields);
            let set_count = ["beforeLaunchScriptPath", "afterLaunchScriptPath"]
                .into_iter()
                .filter(|p| {
                    self.value(p)
                        .and_then(Value::as_str)
                        .is_some_and(|s| !s.trim().is_empty())
                })
                .count();
            let badge = (set_count > 0).then(|| SharedString::from(set_count.to_string()));
            let mut scripts_block = v_flex().w_full().child(disclosure_row(
                "scripts-group-disclosure",
                Some(IconName::Terminal),
                t("settings.launch.scripts_label"),
                badge,
                expanded,
                cx,
                cx.listener(move |this, _, _, cx| {
                    this.scripts_expanded = !expanded;
                    cx.notify();
                }),
            ));
            if expanded {
                let script_rows: Vec<AnyElement> = script_fields
                    .into_iter()
                    .map(|spec| self.render_field(spec, true, window, cx))
                    .collect();
                scripts_block = scripts_block.child(
                    div()
                        .w_full()
                        .bg(c.muted_bg.opacity(0.45))
                        .border_t_1()
                        .border_color(c.hairline)
                        .child(divided_stack(script_rows, cx)),
                );
            }
            sections.push(scripts_block.into_any_element());
        }

        (!sections.is_empty()).then(|| {
            titled_section(
                t("settings.launch.companions_scripts"),
                first_tight,
                sections,
            )
        })
    }
}
