//! Right-column cards for the Launch section layout (`Integrations & behavior`,
//! `Sandbox`, and `Companions & scripts`), paired with [`super::launch_layout`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_ui::i18n::t;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, hairline_strong, hover_wash};
use serde_json::Value;

use crate::registry::FieldSpec;
use crate::widgets::{
    CAPSULE_RADIUS, disclosure_row, group_header, group_panel, label_with_tooltip,
    neutral_pill_tag, plain_tooltip, semantic_pill_tag,
};

use super::SettingsForm;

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
        let border = hairline_color(cx);
        let mut rows: Vec<AnyElement> = Vec::new();

        // 1. Presence & streaming multi-toggle chip row (`Discord` | `Sunshine`).
        let presence_specs: Vec<&'static FieldSpec> = ["iroriDiscordPresence", "iroriInSunshine"]
            .into_iter()
            .filter_map(find)
            .collect();
        let has_presence = !presence_specs.is_empty();
        if has_presence {
            rows.push(self.render_launch_chip_group_row(
                "launch-presence-group",
                t("settings.launch.presence_streaming"),
                t("settings.launch.presence_streaming_tip"),
                None,
                &presence_specs,
                |spec| match spec.path {
                    "iroriDiscordPresence" => "Discord".into(),
                    "iroriInSunshine" => "Sunshine".into(),
                    _ => spec.label_text(),
                },
                cx,
            ));
        }

        // 2. Steam overlay via shortcuts (keeps allowlist `.help()` caveat) & Steam app ID.
        let mut has_steam_rows = false;
        for path in ["iroriSteamOverlay", "iroriSteamAppId"] {
            if let Some(spec) = find(path) {
                has_steam_rows = true;
                rows.push(self.render_field(spec, true, window, cx));
            }
        }

        // 3. Runner-aware Store behavior multi-toggle chip row (`Run offline` | `Ignore updates`).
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
                "launch-store-group",
                t("settings.launch.store_behavior"),
                t("settings.launch.store_behavior_tip"),
                tag,
                &store_specs,
                |spec| spec.label_text(),
                cx,
            ));
        }

        // 4. Detailed launch log (preserves `debug_selector("row-verboseLogs")`).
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
        let card = rows
            .into_iter()
            .enumerate()
            .fold(group_panel(cx), |card, (ix, el)| {
                card.child(
                    div()
                        .when(ix > 0, |d| d.border_t_1().border_color(border))
                        .child(el),
                )
            });

        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .child(group_header(header_title, None, first_tight, cx))
                .child(card),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_launch_chip_group_row(
        &self,
        id: &'static str,
        label: SharedString,
        tooltip: SharedString,
        tag: Option<&'static str>,
        specs: &[&'static FieldSpec],
        chip_label: impl Fn(&FieldSpec) -> SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (muted_fg, primary, warning) = {
            let theme = cx.theme();
            (theme.muted_foreground, theme.primary, theme.warning)
        };
        let overridden_paths: Vec<&'static str> = specs
            .iter()
            .filter(|s| self.is_overridden(s))
            .map(|s| s.path)
            .collect();
        let changed_paths: Vec<&'static str> = specs
            .iter()
            .filter(|s| self.is_changed_from_default(s))
            .map(|s| s.path)
            .collect();
        let reset_paths: Vec<&'static str> = if !overridden_paths.is_empty() {
            overridden_paths.clone()
        } else {
            changed_paths.clone()
        };
        let has_overridden = !overridden_paths.is_empty();
        let has_changed = !changed_paths.is_empty();
        let reset_btn = (!reset_paths.is_empty()).then(|| {
            Button::new(ElementId::Name(format!("reset-{id}").into()))
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .tooltip(t("settings.field.use_default"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    for p in &reset_paths {
                        this.reset_field(p, window, cx);
                    }
                }))
        });
        let chips = h_flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .children(specs.iter().map(|spec| {
                let path = spec.path;
                let active = self.bool_value(path);
                let tip = spec.tooltip_text();
                let overridden = self.is_overridden(spec);
                self.launch_multi_chip(
                    path,
                    chip_label(spec),
                    (!tip.is_empty()).then_some(tip),
                    active,
                    overridden,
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
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .when(has_changed && !has_overridden, |r| {
                        r.child(div().w_1p5().h_1p5().rounded_full().bg(warning))
                    })
                    .child(label_with_tooltip(
                        label,
                        Some((id.into(), tooltip)),
                        muted_fg,
                    ))
                    .when_some(tag, |r, t_str| r.child(neutral_pill_tag(t_str, cx)))
                    .when(has_overridden, |r| {
                        r.child(semantic_pill_tag(
                            t("settings.field.overridden"),
                            primary,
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
        let sandbox_fields: Vec<&'static FieldSpec> = fields
            .iter()
            .copied()
            .filter(|f| f.group == "settings.group.sandbox")
            .collect();
        if sandbox_fields.is_empty() {
            return None;
        }
        let border = hairline_color(cx);
        let active =
            self.bool_value("iroriSandbox.noNetwork") || self.bool_value("iroriSandbox.noHome");
        let card =
            sandbox_fields
                .into_iter()
                .enumerate()
                .fold(group_panel(cx), |card, (ix, spec)| {
                    card.child(
                        div()
                            .when(ix > 0, |d| d.border_t_1().border_color(border))
                            .child(self.render_field(spec, true, window, cx)),
                    )
                });

        let header =
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(group_header(
                    t("settings.group.sandbox"),
                    None,
                    first_tight,
                    cx,
                ))
                .when(active, |r| {
                    r.child(div().when(!first_tight, |d| d.pt_4()).pb_1p5().child(
                        semantic_pill_tag(
                            t("settings.launch.sandbox_active"),
                            cx.theme().primary,
                            cx,
                        ),
                    ))
                });

        Some(v_flex().w_full().min_w_0().child(header).child(card))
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
        let border = hairline_color(cx);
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
            let badge: Option<SharedString> =
                (set_count > 0).then(|| SharedString::from(set_count.to_string()));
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
                let mut shelf = v_flex()
                    .w_full()
                    .bg(cx.theme().muted.opacity(0.45))
                    .border_t_1()
                    .border_color(border);
                for (ix, spec) in script_fields.into_iter().enumerate() {
                    let row = self.render_field(spec, true, window, cx);
                    shelf = shelf.child(
                        div()
                            .when(ix > 0, |d| d.border_t_1().border_color(border))
                            .child(row),
                    );
                }
                scripts_block = scripts_block.child(shelf);
            }
            sections.push(scripts_block.into_any_element());
        }

        if sections.is_empty() {
            return None;
        }
        let card = sections
            .into_iter()
            .enumerate()
            .fold(group_panel(cx), |card, (ix, el)| {
                card.child(
                    div()
                        .when(ix > 0, |d| d.border_t_1().border_color(border))
                        .child(el),
                )
            });

        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .child(group_header(
                    t("settings.launch.companions_scripts"),
                    None,
                    first_tight,
                    cx,
                ))
                .child(card),
        )
    }

    fn launch_multi_chip(
        &self,
        path: &'static str,
        label: SharedString,
        tooltip: Option<SharedString>,
        active: bool,
        overridden: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let primary = theme.primary;
        let fg = theme.foreground;
        let muted_fg = theme.muted_foreground;
        let active_fg = legible(
            primary,
            &[theme.background, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );
        let pill_border = hairline_strong(cx);
        let hover = hover_wash(cx);
        let highlighted = self.highlighted_field == Some(path);

        h_flex()
            .id(ElementId::Name(format!("launch-chip-{path}").into()))
            .debug_selector(move || format!("row-{path}"))
            .keyboard_focusable(cx)
            .cursor_pointer()
            .items_center()
            .gap_1()
            .px_3()
            .py_1()
            .rounded_full()
            .border_1()
            .text_xs()
            .when(active || highlighted, |el| {
                el.bg(primary.opacity(0.16))
                    .border_color(primary)
                    .text_color(active_fg)
                    .font_semibold()
            })
            .when(!active && !highlighted, |el| {
                el.border_color(if overridden {
                    primary.opacity(0.6)
                } else {
                    pill_border
                })
                .text_color(muted_fg)
                .font_medium()
                .hover(move |s| s.bg(hover).text_color(fg))
            })
            .when(active, |el| {
                el.child(
                    Icon::new(IconName::Check)
                        .size(rems(0.72))
                        .text_color(active_fg),
                )
            })
            .child(label)
            .when_some(tooltip, |el, tip| {
                el.tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.write(path, Value::Bool(!active), window, cx);
            }))
            .into_any_element()
    }
}
