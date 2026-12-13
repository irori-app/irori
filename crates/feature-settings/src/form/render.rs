//! Group and list layout rendering for [`SettingsForm`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div,
};
use irori_ui::i18n::t;

use crate::registry::{CustomKind, FieldKind, FieldSpec, PanelKind};
use crate::widgets::{
    CAPSULE_RADIUS, PairedRow, RowState, disclosure_row, field_row, group_header, group_panel,
    paired_field_row, section_heading,
};

use super::SettingsForm;

#[derive(Clone, Copy)]
pub(super) struct GroupLayout {
    pub(super) compact_rows: bool,
    pub(super) narrow_rail: bool,
    pub(super) side_by_side: bool,
    pub(super) first_tight: bool,
}

fn is_full_bleed_panel(kind: FieldKind) -> bool {
    matches!(
        kind,
        FieldKind::Panel(
            PanelKind::ButtonMap
                | PanelKind::GameRemaps
                | PanelKind::Controllers
                | PanelKind::ControllerTest
                | PanelKind::Artwork
        )
    )
}

fn is_inline_panel(kind: FieldKind) -> bool {
    matches!(
        kind,
        FieldKind::Panel(
            PanelKind::LibraryLookShortcut
                | PanelKind::LibraryFolders
                | PanelKind::QuickLaunch
                | PanelKind::Replay
                | PanelKind::Overlay
                | PanelKind::Sunshine
                | PanelKind::AchievementDetails
                | PanelKind::LaunchPresets
                | PanelKind::LaunchPrograms
                | PanelKind::UserActions
                | PanelKind::Igdb
                | PanelKind::LaunchBox
                | PanelKind::WebDebrid
        )
    )
}

impl SettingsForm {
    /// A field's help, followed by what the displays say about it.
    pub(super) fn field_help(&self, spec: &FieldSpec) -> SharedString {
        let help = spec.help_text();
        let Some(hint) = self
            .displays
            .as_deref()
            .and_then(|d| crate::displays::hint_text(spec.path, d))
        else {
            return help;
        };
        if help.is_empty() {
            hint
        } else {
            format!("{help} {hint}").into()
        }
    }

    /// Use these displays instead of the computer's.
    #[cfg(test)]
    pub(crate) fn set_displays_for_test(
        &mut self,
        displays: irori_services::displays::DisplayReport,
        cx: &mut Context<Self>,
    ) {
        self.displays = Some(std::sync::Arc::new(displays));
        cx.notify();
    }

    /// The help shown under a field.
    #[cfg(test)]
    pub(crate) fn help_for_test(&self, path: &str) -> SharedString {
        let spec = crate::registry::find(path).expect("a registered field");
        self.field_help(spec)
    }

    // ---- rendering ----

    pub(super) fn render_field(
        &self,
        spec: &'static FieldSpec,
        narrow_rail: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let disabled_reason = self.disabled_reason(spec);
        let disabled = disabled_reason.is_some();
        let id = |part: &str| ElementId::Name(format!("{part}-{}", spec.path).into());
        let overridden = self.is_overridden(spec);
        let changed_from_default = self.is_changed_from_default(spec);
        let has_inline_default = matches!(
            spec.kind,
            FieldKind::Custom(CustomKind::FontSize | CustomKind::Percent)
        );
        let path = spec.path;
        let reset = (overridden || (changed_from_default && !has_inline_default)).then(|| {
            Button::new(id("reset"))
                .debug_selector(move || format!("reset-{path}"))
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .tooltip(t("settings.field.use_default"))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.reset_field(path, window, cx)),
                )
                .into_any_element()
        });
        let label = spec.label_text();
        let tooltip = spec.tooltip_text();
        let mut row = RowState {
            label,
            help: self.field_help(spec),
            help_link: None,
            tooltip: (!tooltip.is_empty()).then(|| (SharedString::new_static(path), tooltip)),
            tag: spec.tag.map(|tag| tag.text()),
            status: None,
            reset,
            changed_from_default,
            hide_overridden_pill: false,
            disabled_reason,
            error: self.errors.get(spec.path).cloned(),
            stacked: matches!(
                path,
                "winePrefix" | "beforeLaunchScriptPath" | "afterLaunchScriptPath"
            ) || (narrow_rail && matches!(spec.kind, FieldKind::Choice(_))),
        };
        let control = self.render_control(spec, disabled, false, Some(&mut row), window, cx);
        let highlighted = self.highlighted_field == Some(path);
        let theme = cx.theme();
        field_row(row, control, cx)
            .id(id("row"))
            .debug_selector(move || format!("row-{path}"))
            .when(highlighted, |d| {
                d.rounded(theme.radius)
                    .bg(theme.primary.opacity(0.14))
                    .border_1()
                    .border_color(theme.primary.opacity(0.45))
            })
            .into_any_element()
    }

    fn render_paired_fields(
        &self,
        first: &'static FieldSpec,
        second: &'static FieldSpec,
        pair: &'static crate::layout::FieldPair,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let disabled_a = self.disabled_reason(first).is_some();
        let disabled_b = self.disabled_reason(second).is_some();
        let ctrl_a = self.render_control(first, disabled_a, true, None, window, cx);
        let ctrl_b = self.render_control(second, disabled_b, true, None, window, cx);
        let mut help = if pair.help_key.is_empty() {
            String::new()
        } else {
            t(pair.help_key).to_string()
        };
        if let Some(hint) = self.displays.as_deref().and_then(|d| {
            crate::displays::hint_text(first.path, d)
                .or_else(|| crate::displays::hint_text(second.path, d))
        }) {
            if help.is_empty() {
                help = hint.to_string();
            } else {
                help = format!("{help} {hint}");
            }
        }
        let error = self
            .errors
            .get(first.path)
            .or_else(|| self.errors.get(second.path))
            .cloned();
        let pair_id = pair.first;
        let tooltip = (!pair.tooltip_key.is_empty())
            .then(|| (SharedString::new_static(pair_id), t(pair.tooltip_key)));
        let highlighted = self.highlighted_field == Some(first.path)
            || self.highlighted_field == Some(second.path);
        let changed_from_default =
            self.is_changed_from_default(first) || self.is_changed_from_default(second);
        let first_path = first.path;
        let second_path = second.path;
        let reset = changed_from_default.then(|| {
            Button::new(ElementId::Name(format!("reset-{pair_id}").into()))
                .debug_selector(move || format!("reset-{pair_id}"))
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .tooltip(t("settings.field.use_default"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.reset_paired_fields(first_path, second_path, window, cx)
                }))
                .into_any_element()
        });
        let resolution_presets = self.render_gamescope_resolution_presets(
            first.path,
            second.path,
            disabled_a || disabled_b,
            cx,
        );
        let theme = cx.theme();
        v_flex()
            .id(ElementId::Name(format!("pair-{pair_id}").into()))
            .debug_selector(move || format!("pair-{pair_id}"))
            .w_full()
            .when(highlighted, |d| {
                d.rounded(theme.radius)
                    .bg(theme.primary.opacity(0.14))
                    .border_1()
                    .border_color(theme.primary.opacity(0.45))
            })
            .child(paired_field_row(
                PairedRow {
                    label: t(pair.label_key),
                    help: help.into(),
                    tooltip,
                    first_sublabel: t(pair.first_sublabel_key),
                    first_ctrl: ctrl_a,
                    separator: pair.separator,
                    second_sublabel: t(pair.second_sublabel_key),
                    second_ctrl: ctrl_b,
                    reset,
                    changed_from_default: changed_from_default && !highlighted,
                    error,
                },
                cx,
            ))
            .children(resolution_presets)
            .into_any_element()
    }

    pub(super) fn render_group_panel(
        &self,
        fields: &[&'static FieldSpec],
        layout: GroupLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Div> {
        let first_spec = *fields.first()?;
        if fields.len() == 1 && is_full_bleed_panel(first_spec.kind) {
            let path = first_spec.path;
            return Some(
                v_flex().w_full().min_w_0().child(
                    v_flex()
                        .id(ElementId::Name(format!("row-{path}").into()))
                        .debug_selector(move || format!("row-{path}"))
                        .w_full()
                        .min_w_0()
                        .children(self.panels.get(path).cloned()),
                ),
            );
        }
        let desc = crate::layout::group_description_key(first_spec.group).map(t);
        if matches!(self.filter, super::FormFilter::Sections(_))
            && matches!(
                first_spec.group,
                "settings.group.scripts"
                    | "settings.page.advanced"
                    | "settings.group.gamescope"
                    | "settings.group.replay_buffer"
            )
            && fields.iter().all(|f| f.group == first_spec.group)
        {
            let card = self.render_group_card(fields, layout, window, cx)?;
            return Some(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .when(!layout.first_tight, |d| d.pt_4())
                    .child(card),
            );
        }
        let header = group_header(first_spec.group_text(), desc, layout.first_tight, cx);
        let card = self.render_group_card(fields, layout, window, cx)?;
        Some(v_flex().w_full().min_w_0().child(header).child(card))
    }

    pub(super) fn scripts_has_content(&self, fields: &[&'static FieldSpec]) -> bool {
        let has_value = fields.iter().any(|spec| match spec.path {
            "iroriBeforeLaunchScriptAlongside" => self.bool_value(spec.path),
            _ => self
                .value(spec.path)
                .and_then(|v| v.as_str())
                .is_some_and(|s| !s.trim().is_empty()),
        });
        let has_attention = fields.iter().any(|spec| {
            self.highlighted_field == Some(spec.path)
                || self.errors.contains_key(spec.path)
                || self.is_overridden(spec)
                || self.is_changed_from_default(spec)
        });
        has_value || has_attention
    }

    fn render_disclosure_group_card(
        &self,
        group: &'static str,
        fields: &[&'static FieldSpec],
        layout: GroupLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let is_scripts = group == "settings.group.scripts";
        let (id, icon, title, badge, expanded) = if is_scripts {
            let open = self.scripts_expanded || self.scripts_has_content(fields);
            (
                "scripts-group-disclosure",
                IconName::Terminal,
                t("settings.group.scripts"),
                None,
                open,
            )
        } else {
            let attention = fields
                .iter()
                .filter(|spec| {
                    self.is_overridden(spec)
                        || self.errors.contains_key(spec.path)
                        || self.highlighted_field == Some(spec.path)
                })
                .count();
            let force_open = self.bool_value("iroriNoWine")
                || fields.iter().any(|spec| {
                    self.highlighted_field == Some(spec.path) || self.errors.contains_key(spec.path)
                });
            let open = self.wine_advanced_expanded || force_open;
            let badge = (attention > 0).then(|| SharedString::from(attention.to_string()));
            (
                "wine-advanced-disclosure",
                IconName::SlidersHorizontal,
                t("settings.page.advanced"),
                badge,
                open,
            )
        };
        let border = irori_ui::surface::hairline_color(cx);
        let mut card = group_panel(cx).child(disclosure_row(
            id,
            Some(icon),
            title,
            badge,
            expanded,
            cx,
            cx.listener(move |this, _, _, cx| {
                if is_scripts {
                    this.scripts_expanded = !expanded;
                } else {
                    this.wine_advanced_expanded = !expanded;
                }
                cx.notify();
            }),
        ));
        if expanded {
            for spec in fields {
                let row = self.render_field(spec, layout.narrow_rail, window, cx);
                card = card.child(div().border_t_1().border_color(border).child(row));
            }
        }
        card
    }

    fn render_group_card(
        &self,
        fields: &[&'static FieldSpec],
        layout: GroupLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Div> {
        if fields.is_empty() {
            return None;
        }
        if matches!(self.filter, super::FormFilter::Sections(_))
            && let Some(first) = fields.first()
            && fields.iter().all(|f| f.group == first.group)
        {
            match first.group {
                "settings.group.frame_rate" => {
                    return Some(self.render_frame_rate_card(window, cx));
                }
                "settings.group.gamescope" => {
                    return Some(self.render_gamescope_studio(window, cx));
                }
                "settings.group.replay_buffer" => {
                    return Some(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .children(self.panels.get("panel.replay").cloned()),
                    );
                }
                "settings.group.scripts" | "settings.page.advanced" => {
                    return Some(self.render_disclosure_group_card(
                        first.group,
                        fields,
                        layout,
                        window,
                        cx,
                    ));
                }
                _ => {}
            }
        }
        let border = irori_ui::surface::hairline_color(cx);
        let mut rendered_rows: Vec<AnyElement> = Vec::with_capacity(fields.len());
        let mut i = 0;
        while i < fields.len() {
            let spec = fields[i];
            let row_content = if is_inline_panel(spec.kind) {
                let path = spec.path;
                i += 1;
                div()
                    .id(ElementId::Name(format!("row-{path}").into()))
                    .debug_selector(move || format!("row-{path}"))
                    .w_full()
                    .px_4()
                    .py_3()
                    .children(self.panels.get(path).cloned())
                    .into_any_element()
            } else if layout.compact_rows
                && i + 1 < fields.len()
                && fields[i + 1].section == spec.section
                && fields[i + 1].group == spec.group
                && let Some(pair) = crate::layout::match_pair(spec.path, fields[i + 1].path)
            {
                let next = fields[i + 1];
                i += 2;
                self.render_paired_fields(spec, next, pair, window, cx)
            } else {
                i += 1;
                self.render_field(spec, layout.narrow_rail, window, cx)
            };
            rendered_rows.push(row_content);
        }

        let card = if layout.side_by_side && rendered_rows.len() == 2 {
            let mut iter = rendered_rows.into_iter();
            let left = iter.next();
            let right = iter.next();
            group_panel(cx).child(
                h_flex()
                    .w_full()
                    .items_stretch()
                    .children(left.map(|el| div().flex_1().min_w_0().child(el)))
                    .children(right.map(|el| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .border_l_1()
                            .border_color(border)
                            .child(el)
                    })),
            )
        } else {
            rendered_rows
                .into_iter()
                .enumerate()
                .fold(group_panel(cx), |panel, (ix, el)| {
                    panel.child(
                        div()
                            .when(ix > 0, |d| d.border_t_1().border_color(border))
                            .child(el),
                    )
                })
        };

        Some(card)
    }

    pub(super) fn render_field_list(
        &self,
        fields: &[&'static FieldSpec],
        multi_section: bool,
        compact_rows: bool,
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        if matches!(self.filter, super::FormFilter::Changed) {
            return self.render_changed_overview(fields, window, cx);
        }
        if matches!(self.filter, super::FormFilter::Query(_)) {
            return match self.target {
                super::FormTarget::Game(_) => self.render_game_search_results(fields, window, cx),
                super::FormTarget::App | super::FormTarget::Defaults => {
                    self.render_global_search_results(fields, window, cx)
                }
            };
        }
        if !multi_section
            && fields.iter().any(|f| f.path == "panel.controller-test")
            && let Some(layout) =
                self.render_controller_responsive(fields, compact_rows, first_tight, window, cx)
        {
            return layout;
        }
        if !multi_section
            && matches!(self.filter, super::FormFilter::Sections(_))
            && !fields.is_empty()
            && fields
                .iter()
                .all(|f| f.section == crate::registry::FieldSection::Wine)
            && let Some(wine) =
                self.render_wine_layout(fields, compact_rows, first_tight, window, cx)
        {
            return wine;
        }
        if !multi_section
            && matches!(self.filter, super::FormFilter::Sections(_))
            && !fields.is_empty()
            && fields
                .iter()
                .all(|f| f.section == crate::registry::FieldSection::Launch)
            && let Some(launch) = self.render_launch_layout(fields, first_tight, window, cx)
        {
            return launch;
        }
        if !multi_section
            && matches!(self.filter, super::FormFilter::Sections(_))
            && !fields.is_empty()
            && fields
                .iter()
                .all(|f| f.section == crate::registry::FieldSection::CloudSaves)
            && let Some(saves) = self.render_saves_layout(fields, first_tight, window, cx)
        {
            return saves;
        }
        if !multi_section
            && matches!(self.filter, super::FormFilter::Sections(_))
            && !fields.is_empty()
            && fields
                .iter()
                .all(|f| f.group == "settings.group.replay_buffer")
            && let Some(replay) = self.panels.get("panel.replay").cloned()
        {
            return v_flex().w_full().min_w_0().child(replay);
        }
        if !multi_section
            && let Some(bento) =
                self.render_game_bento(fields, compact_rows, first_tight, window, cx)
        {
            return bento;
        }
        let border = irori_ui::surface::hairline_color(cx);
        let mut body = v_flex().w_full();
        let mut rows: Option<gpui_kit::Div> = None;
        let mut section = None;
        let mut group = "";
        let mut first_group = true;
        let mut i = 0;
        while i < fields.len() {
            let spec = fields[i];
            if section != Some(spec.section) {
                body = body.children(rows.take());
                if multi_section {
                    body = body.child(section_heading(spec.section.label()));
                }
                section = Some(spec.section);
                group = "";
            }
            if !multi_section && is_full_bleed_panel(spec.kind) {
                body = body.children(rows.take());
                if let Some(view) = self.panels.get(spec.path) {
                    body = body.child(
                        div()
                            .id(ElementId::Name(format!("row-{}", spec.path).into()))
                            .debug_selector(move || format!("row-{}", spec.path))
                            .w_full()
                            .child(view.clone()),
                    );
                }
                group = spec.group;
                first_group = false;
                i += 1;
                continue;
            }
            if matches!(
                spec.kind,
                FieldKind::Panel(PanelKind::PerformanceHud | PanelKind::Optiscaler)
            ) {
                body = body.children(rows.take());
                if fields.len() > 1 {
                    body = body.child(section_heading(spec.group_text()));
                }
                if let Some(view) = self.panels.get(spec.path) {
                    body = body.child(
                        div()
                            .id(ElementId::Name(format!("row-{}", spec.path).into()))
                            .child(view.clone()),
                    );
                }
                group = spec.group;
                first_group = false;
                i += 1;
                continue;
            }
            if !multi_section
                && matches!(self.filter, super::FormFilter::Sections(_))
                && matches!(
                    spec.group,
                    "settings.group.frame_rate" | "settings.group.gamescope"
                )
            {
                let g = spec.group;
                body = body.children(rows.take());
                body = if g == "settings.group.frame_rate" {
                    body.child(group_header(
                        spec.group_text(),
                        None,
                        first_group && first_tight,
                        cx,
                    ))
                    .child(self.render_frame_rate_card(window, cx))
                } else {
                    body.child(
                        div()
                            .when(!(first_group && first_tight), |d| d.pt_4())
                            .child(self.render_gamescope_studio(window, cx)),
                    )
                };
                group = g;
                first_group = false;
                while i < fields.len() && fields[i].section == spec.section && fields[i].group == g
                {
                    i += 1;
                }
                continue;
            }
            if !multi_section
                && matches!(self.filter, super::FormFilter::Sections(_))
                && matches!(
                    spec.group,
                    "settings.group.scripts" | "settings.page.advanced"
                )
            {
                let target_group = spec.group;
                let start = i;
                while i < fields.len()
                    && fields[i].section == spec.section
                    && fields[i].group == target_group
                {
                    i += 1;
                }
                let slice = &fields[start..i];
                let layout = GroupLayout {
                    compact_rows,
                    narrow_rail: false,
                    side_by_side: false,
                    first_tight: first_group && first_tight,
                };
                let card =
                    self.render_disclosure_group_card(target_group, slice, layout, window, cx);
                body = body.children(rows.take());
                body = body.child(
                    div()
                        .when(!(first_group && first_tight), |d| d.pt_4())
                        .child(card),
                );
                group = spec.group;
                first_group = false;
                continue;
            }
            if group != spec.group {
                body = body.children(rows.take());
                let desc = crate::layout::group_description_key(spec.group).map(t);
                body = body.child(group_header(
                    spec.group_text(),
                    desc,
                    first_group && first_tight,
                    cx,
                ));
                group = spec.group;
                first_group = false;
            }
            let first = rows.is_none();
            let attached_inset = matches!(
                spec.kind,
                FieldKind::Panel(PanelKind::Igdb | PanelKind::LaunchBox)
            );
            let row_content = if is_inline_panel(spec.kind) {
                let path = spec.path;
                i += 1;
                div()
                    .id(ElementId::Name(format!("row-{path}").into()))
                    .debug_selector(move || format!("row-{path}"))
                    .w_full()
                    .px_4()
                    .when(attached_inset, |d| d.pb_3())
                    .when(!attached_inset, |d| d.py_3())
                    .children(self.panels.get(path).cloned())
                    .into_any_element()
            } else if compact_rows
                && i + 1 < fields.len()
                && fields[i + 1].section == spec.section
                && fields[i + 1].group == spec.group
                && let Some(pair) = crate::layout::match_pair(spec.path, fields[i + 1].path)
            {
                let next = fields[i + 1];
                i += 2;
                self.render_paired_fields(spec, next, pair, window, cx)
            } else {
                i += 1;
                self.render_field(spec, false, window, cx)
            };
            let row = div()
                .when(!first && !attached_inset, |d| {
                    d.border_t_1().border_color(border)
                })
                .child(row_content);
            rows = Some(
                rows.unwrap_or_else(|| {
                    if group == "settings.group.danger_zone" {
                        let danger = cx.theme().danger;
                        group_panel(cx)
                            .bg(danger.opacity(0.06))
                            .border_color(danger.opacity(0.38))
                    } else {
                        group_panel(cx)
                    }
                })
                .child(row),
            );
        }
        body.children(rows)
    }
}
