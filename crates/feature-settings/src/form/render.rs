//! Group and list layout rendering for [`SettingsForm`].

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div,
};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;

use crate::registry::{CustomKind, FieldKind, FieldSpec, PanelKind, PanelLayoutMode};
use crate::widgets::{
    PairedRow, RowState, SegmentedOption, capsule_choice_gated, disclosure_row, field_row,
    group_header, group_panel, paired_field_row, section_heading,
};

use super::SettingsForm;
pub(super) use super::control_helpers::{
    ChipSpec, capsule_btn, divided_card, reset_icon_btn, selectable_chip, titled_section,
    viewport_rem,
};

#[derive(Clone, Copy)]
pub(super) struct GroupLayout {
    pub(super) compact_rows: bool,
    pub(super) narrow_rail: bool,
    pub(super) side_by_side: bool,
    pub(super) first_tight: bool,
}

fn is_full_bleed_panel(kind: FieldKind) -> bool {
    kind.panel_layout() == Some(PanelLayoutMode::FullBleed)
}

fn is_inline_panel(kind: FieldKind) -> bool {
    kind.panel_layout() == Some(PanelLayoutMode::Inline)
}

impl SettingsForm {
    pub(super) fn reset_path_btn(&self, path: &'static str, cx: &Context<Self>) -> AnyElement {
        reset_icon_btn(
            ElementId::Name(format!("reset-{path}").into()),
            Some(format!("reset-{path}").into()),
            Box::new(cx.listener(move |this, _, window, cx| this.reset_field(path, window, cx))),
        )
    }

    pub(super) fn write_str_rail(
        &self,
        id_prefix: &'static str,
        path: &'static str,
        current: &str,
        options: impl IntoIterator<Item = (String, SharedString, Option<SharedString>, bool)>,
        disabled: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        capsule_choice_gated(
            options
                .into_iter()
                .map(|(val, label, tooltip, opt_disabled)| {
                    let seg_id = format!("{id_prefix}-{val}");
                    let selected = current.eq_ignore_ascii_case(&val);
                    (
                        SegmentedOption {
                            id: ElementId::Name(seg_id.clone().into()),
                            debug_id: seg_id,
                            label,
                            tooltip,
                            selected,
                            on_click: Box::new(cx.listener(move |this, _, window, cx| {
                                this.write(
                                    path,
                                    serde_json::Value::String(val.clone()),
                                    window,
                                    cx,
                                );
                            })),
                        },
                        opt_disabled,
                    )
                }),
            disabled,
            cx,
        )
    }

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
        let overridden = self.is_overridden(spec);
        let changed_from_default = self.is_changed_from_default(spec);
        let has_inline_default = matches!(
            spec.kind,
            FieldKind::Custom(CustomKind::FontSize | CustomKind::Percent)
        );
        let path = spec.path;
        let reset = (overridden || (changed_from_default && !has_inline_default))
            .then(|| self.reset_path_btn(path, cx));
        let (label, tooltip) =
            if path == "winePrefix" && matches!(self.target, super::FormTarget::Defaults) {
                (
                    t("settings.game_defaults.wine.shared_prefix"),
                    t("settings.game_defaults.wine.shared_prefix_tip"),
                )
            } else {
                (spec.label_text(), spec.tooltip_text())
            };
        let inline_help = path == "iroriAutoFillArtwork" || super::media::PROVIDERS.contains(&path);
        let mut row = RowState {
            label,
            help: if inline_help {
                tooltip.clone()
            } else {
                self.field_help(spec)
            },
            tooltip: (!inline_help && !tooltip.is_empty())
                .then(|| (SharedString::new_static(path), tooltip)),
            tag: spec
                .tag
                .map(|tag| tag.text())
                .or_else(|| overridden.then(|| t("settings.game.changed.custom_panel"))),
            reset,
            changed_from_default,
            disabled_reason,
            error: self.errors.get(spec.path).cloned(),
            stacked: matches!(
                path,
                "winePrefix" | "beforeLaunchScriptPath" | "afterLaunchScriptPath"
            ) || (narrow_rail && matches!(spec.kind, FieldKind::Choice(_))),
            ..RowState::default()
        };
        let control = self.render_control(spec, disabled, false, Some(&mut row), window, cx);
        let highlighted = self.highlighted_field == Some(path);
        let theme = cx.theme();
        field_row(row, control, cx)
            .id(ElementId::Name(format!("row-{path}").into()))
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
            help = if help.is_empty() {
                hint.to_string()
            } else {
                format!("{help} {hint}")
            };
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
        let (first_path, second_path) = (first.path, second.path);
        let reset = changed_from_default.then(|| {
            reset_icon_btn(
                ElementId::Name(format!("reset-{pair_id}").into()),
                Some(format!("reset-{pair_id}").into()),
                Box::new(cx.listener(move |this, _, window, cx| {
                    this.reset_paired_fields(first_path, second_path, window, cx)
                })),
            )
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
    ) -> Option<Div> {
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
        let card = self.render_group_card(fields, layout, window, cx)?;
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
            return Some(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .when(!layout.first_tight, |d| d.pt_4())
                    .child(card),
            );
        }
        let desc = crate::layout::group_description_key(first_spec.group).map(t);
        let header = group_header(first_spec.group_text(), desc, layout.first_tight, cx);
        Some(v_flex().w_full().min_w_0().child(header).child(card))
    }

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

    fn render_disclosure_group_card(
        &self,
        group: &'static str,
        fields: &[&'static FieldSpec],
        layout: GroupLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_scripts = group == "settings.group.scripts";
        let (id, icon, title, badge, expanded) = if is_scripts {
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

    pub(super) fn render_next_row(
        &self,
        fields: &[&'static FieldSpec],
        i: &mut usize,
        (compact_rows, narrow_rail, attached_inset): (bool, bool, bool),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let spec = fields[*i];
        if is_inline_panel(spec.kind) {
            let path = spec.path;
            *i += 1;
            return div()
                .id(ElementId::Name(format!("row-{path}").into()))
                .debug_selector(move || format!("row-{path}"))
                .w_full()
                .px_4()
                .when(attached_inset, |d| d.pb_3())
                .when(!attached_inset, |d| d.py_3())
                .children(self.panels.get(path).cloned())
                .into_any_element();
        }
        if compact_rows
            && *i + 1 < fields.len()
            && fields[*i + 1].section == spec.section
            && fields[*i + 1].group == spec.group
            && let Some(pair) = crate::layout::match_pair(spec.path, fields[*i + 1].path)
        {
            let next = fields[*i + 1];
            *i += 2;
            return self.render_paired_fields(spec, next, pair, window, cx);
        }
        *i += 1;
        self.render_field(spec, narrow_rail, window, cx)
    }

    fn render_group_card(
        &self,
        fields: &[&'static FieldSpec],
        layout: GroupLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let first = *fields.first()?;
        if matches!(self.filter, super::FormFilter::Sections(_))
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
        let border = UiColors::of(cx).hairline;
        let mut rendered_rows: Vec<AnyElement> = Vec::with_capacity(fields.len());
        let mut i = 0;
        while i < fields.len() {
            rendered_rows.push(self.render_next_row(
                fields,
                &mut i,
                (layout.compact_rows, layout.narrow_rail, false),
                window,
                cx,
            ));
        }

        let card = if layout.side_by_side && rendered_rows.len() == 2 {
            let mut iter = rendered_rows.into_iter();
            let (left, right) = (iter.next(), iter.next());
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
            divided_card(rendered_rows, cx)
        };
        Some(card)
    }

    fn specialized_page(
        &self,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if matches!(self.filter, super::FormFilter::Changed) {
            return Some(self.render_changed_overview(fields, window, cx));
        }
        if matches!(self.filter, super::FormFilter::Query(_)) {
            return Some(match self.target {
                super::FormTarget::Game(_) => self.render_game_search_results(fields, window, cx),
                super::FormTarget::App | super::FormTarget::Defaults => {
                    self.render_global_search_results(fields, window, cx)
                }
            });
        }
        if !fields.is_empty()
            && fields
                .iter()
                .all(|f| crate::layout::subtab_of(f) == Some("artwork"))
        {
            return Some(self.media_page(fields, window, cx));
        }
        if matches!(self.target, super::FormTarget::App)
            && !fields.is_empty()
            && (fields[0].section == crate::registry::FieldSection::Appearance
                || matches!(self.subtab, Some("app" | "library" | "big-picture")))
        {
            return Some(self.preferences(fields, window, cx));
        }
        None
    }

    pub(super) fn render_field_list(
        &self,
        fields: &[&'static FieldSpec],
        multi_section: bool,
        compact_rows: bool,
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if let Some(page) = self.specialized_page(fields, window, cx) {
            return page;
        }
        if !multi_section {
            if fields.iter().any(|f| f.path == "panel.controller-test")
                && let Some(layout) =
                    self.render_controller_responsive(fields, compact_rows, first_tight, window, cx)
            {
                return layout;
            }
            if matches!(self.filter, super::FormFilter::Sections(_)) && !fields.is_empty() {
                if fields
                    .iter()
                    .all(|f| f.section == crate::registry::FieldSection::Wine)
                    && let Some(wine) =
                        self.render_wine_layout(fields, compact_rows, first_tight, window, cx)
                {
                    return wine;
                }
                if fields
                    .iter()
                    .all(|f| f.section == crate::registry::FieldSection::Launch)
                    && let Some(launch) = self.render_launch_layout(fields, first_tight, window, cx)
                {
                    return launch;
                }
                if fields
                    .iter()
                    .all(|f| f.section == crate::registry::FieldSection::CloudSaves)
                    && let Some(saves) = self.render_saves_layout(fields, first_tight, window, cx)
                {
                    return saves;
                }
                if fields
                    .iter()
                    .all(|f| f.group == "settings.group.replay_buffer")
                    && let Some(replay) = self.panels.get("panel.replay").cloned()
                {
                    return v_flex().w_full().min_w_0().child(replay);
                }
            }
            if let Some(bento) =
                self.render_game_bento(fields, compact_rows, first_tight, window, cx)
            {
                return bento;
            }
        }
        let border = UiColors::of(cx).hairline;
        let mut body = v_flex().w_full();
        let mut rows: Option<Div> = None;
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
            if spec.kind.panel_layout() == Some(PanelLayoutMode::Standalone) {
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
                    "settings.group.frame_rate"
                        | "settings.group.gamescope"
                        | "settings.group.scripts"
                        | "settings.page.advanced"
                )
            {
                let g = spec.group;
                let start = i;
                while i < fields.len() && fields[i].section == spec.section && fields[i].group == g
                {
                    i += 1;
                }
                let tight = first_group && first_tight;
                body = body.children(rows.take());
                body = match g {
                    "settings.group.frame_rate" => body
                        .child(group_header(spec.group_text(), None, tight, cx))
                        .child(self.render_frame_rate_card(window, cx)),
                    "settings.group.gamescope" => body.child(
                        div()
                            .when(!tight, |d| d.pt_4())
                            .child(self.render_gamescope_studio(window, cx)),
                    ),
                    _ => {
                        let layout = GroupLayout {
                            compact_rows,
                            narrow_rail: false,
                            side_by_side: false,
                            first_tight: tight,
                        };
                        body.child(div().when(!tight, |d| d.pt_4()).child(
                            self.render_disclosure_group_card(
                                g,
                                &fields[start..i],
                                layout,
                                window,
                                cx,
                            ),
                        ))
                    }
                };
                group = g;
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
            let attached_inset = is_attached_inset(spec.kind);
            let row_content = self.render_next_row(
                fields,
                &mut i,
                (compact_rows, false, attached_inset),
                window,
                cx,
            );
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

fn is_attached_inset(kind: FieldKind) -> bool {
    matches!(
        kind,
        FieldKind::Panel(
            PanelKind::Igdb
                | PanelKind::LaunchBox
                | PanelKind::ArtworkBacklog
                | PanelKind::Sunshine
                | PanelKind::ScreenScraper
        )
    )
}
