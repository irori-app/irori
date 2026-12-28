//! Dedicated Override Inspector for `Game Settings -> Changed`:
//! groups overridden form fields into one unified card per section (no double
//! sub-group headers, no redundant `Overridden` pills on every row, no 2000 px
//! ultrawide sprawl), shows `Default: <value>` context beneath each live
//! control, provides 1-click per-section Reset, and collapses dormant
//! Gamescope child overrides when Gamescope itself is off.

mod toolbar;
use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme as _, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    AnyElement, Context, Div, ElementId, Hsla, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, Window, div, rems,
};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};
use irori_settings_schema::prefix_profiles::{PROFILE_GAMING_ID, PROFILE_NONE_ID, resolve_profile};
use irori_ui::backend;
use irori_ui::components::CapsuleBtnVariant;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::icon_halo;
use serde_json::Value;
pub(super) use toolbar::Inspector;

use crate::registry::{CustomKind, FieldKind, FieldSection, FieldSpec};
use crate::value::get_path;
use crate::widgets::{RowState, field_row, neutral_pill_tag, semantic_pill_tag};

use super::SettingsForm;
use super::render::{capsule_btn, divided_card, viewport_rem};
use irori_ui::components::label_with_tooltip;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChangedBucket {
    Wine,
    DisplayPerf,
    Upscaling,
    Hud,
    Gamescope,
    Launch,
    CloudSaves,
    Artwork,
    Other,
}

impl ChangedBucket {
    fn of(spec: &FieldSpec) -> Self {
        if spec.path.starts_with("gamescope.") {
            return Self::Gamescope;
        }
        if matches!(spec.path, "enableDXVKFpsLimit" | "DXVKFpsCap") {
            return Self::Hud;
        }
        if crate::layout::game_subtab_of(spec) == Some("upscalers") {
            return Self::Upscaling;
        }
        match spec.section {
            FieldSection::Wine => Self::Wine,
            FieldSection::Performance | FieldSection::Gpu => Self::DisplayPerf,
            FieldSection::Launch => Self::Launch,
            FieldSection::CloudSaves => Self::CloudSaves,
            FieldSection::Artwork => Self::Artwork,
            _ => Self::Other,
        }
    }

    fn meta(self, cx: &Context<SettingsForm>) -> (&'static str, SharedString, IconName, Hsla) {
        let th = cx.theme();
        match self {
            Self::Wine => (
                "wine",
                FieldSection::Wine.label(),
                IconName::Wine,
                th.magenta,
            ),
            Self::Hud => (
                "hud",
                t("settings.page.performance_hud"),
                IconName::Activity,
                th.primary,
            ),
            Self::Upscaling => (
                "upscalers",
                t("settings.field.gamescope_enable_upscaling.label"),
                IconName::Scaling,
                th.cyan,
            ),
            Self::DisplayPerf => (
                "display-perf",
                if cfg!(windows) {
                    t("settings.game.section.display_gpu")
                } else {
                    t("settings.game.section.display_perf")
                },
                IconName::Gauge,
                th.cyan,
            ),
            Self::Gamescope => (
                "gamescope",
                t("settings.game.section.gamescope"),
                IconName::Monitor,
                th.cyan,
            ),
            Self::Launch => (
                "launch",
                FieldSection::Launch.label(),
                IconName::Rocket,
                th.primary,
            ),
            Self::CloudSaves => (
                "saves",
                FieldSection::CloudSaves.label(),
                IconName::Cloud,
                th.blue,
            ),
            Self::Artwork => (
                "artwork",
                FieldSection::Artwork.label(),
                IconName::Image,
                th.green,
            ),
            Self::Other => (
                "other",
                t("settings.page.advanced"),
                IconName::SlidersHorizontal,
                th.muted_foreground,
            ),
        }
    }
}

impl SettingsForm {
    /// Human-readable representation of a field's inherited default value.
    fn format_default_value(&self, spec: &FieldSpec, cx: &Context<Self>) -> Option<SharedString> {
        let raw = get_path(&self.defaults_json, spec.path);
        match spec.kind {
            FieldKind::Toggle => {
                let shown = crate::value::bool_at(&self.defaults_json, spec.path) ^ spec.inverted;
                Some(if shown {
                    t("settings.common.on")
                } else {
                    t("settings.gamescope.off")
                })
            }
            FieldKind::Choice(opts) => {
                let cur = raw.and_then(Value::as_str).unwrap_or_default();
                opts.iter()
                    .find(|o| o.value.key() == cur)
                    .map(|o| o.label.text())
                    .or_else(|| {
                        Some(if cur.is_empty() {
                            t("settings.gamescope.auto_short")
                        } else {
                            SharedString::from(cur.to_string())
                        })
                    })
            }
            FieldKind::Text(_) => {
                let s = raw
                    .map(|v| match v {
                        Value::String(s) => s.trim().to_string(),
                        Value::Number(n) => n.to_string(),
                        _ => String::new(),
                    })
                    .unwrap_or_default();
                Some(if s.is_empty() {
                    match spec.path {
                        "launcherArgs" => t("settings.github.not_set"),
                        "language" => t("settings.game.sidebar.system"),
                        _ => t("settings.gamescope.auto_short"),
                    }
                } else {
                    SharedString::from(abbreviate_home(&s))
                })
            }
            FieldKind::Custom(CustomKind::WineVersion)
                if !self.defaults.wine_version.name.is_empty() =>
            {
                Some(self.defaults.wine_version.name.clone().into())
            }
            FieldKind::Custom(CustomKind::PrefixProfile) => {
                let id = raw.and_then(Value::as_str).unwrap_or(PROFILE_NONE_ID);
                Some(prefix_profile_label(id, cx))
            }
            _ => None,
        }
    }

    fn render_changed_row(
        &self,
        spec: &'static FieldSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let disabled_reason = self.disabled_reason(spec);
        let disabled = disabled_reason.is_some();
        let path = spec.path;
        let reset = self.row_actions(spec, cx);
        let tooltip = spec.tooltip_text();
        let default_help = self
            .format_default_value(spec, cx)
            .map(|val| {
                t_args(
                    "settings.game.changed.default_val",
                    &[("value", val.as_ref())],
                )
            })
            .unwrap_or_default();

        if matches!(spec.kind, FieldKind::Custom(CustomKind::PrefixProfile)) {
            let active_id = self
                .value(path)
                .and_then(Value::as_str)
                .unwrap_or(PROFILE_NONE_ID);
            let active_label = prefix_profile_label(active_id, cx);
            let app = backend(cx).settings.app();
            let resolved = resolve_profile(active_id, &app.prefix_profiles);
            let badge_text: SharedString = if resolved.verbs.is_empty() {
                active_label
            } else {
                format!("{active_label} · {}", resolved.verbs.len()).into()
            };
            let edit_btn = matches!(&self.target, super::FormTarget::Game(_)).then(|| {
                let mut btn = capsule_btn(
                    "changed-edit-prefix-profile",
                    CapsuleBtnVariant::Ghost,
                    Size::XSmall,
                    Some(IconName::Pencil),
                    None,
                    Box::new(cx.listener(move |_, _, _, cx| cx.emit(super::JumpToField(spec)))),
                );
                btn.tooltip = Some(t("settings.common.edit"));
                btn
            });
            let control = h_flex()
                .items_center()
                .gap_1p5()
                .child(neutral_pill_tag(badge_text, cx))
                .children(edit_btn)
                .into_any_element();
            let row = RowState {
                label: spec.label_text(),
                help: default_help,
                tooltip: (!tooltip.is_empty()).then(|| (SharedString::new_static(path), tooltip)),
                reset: Some(reset),
                hide_overridden_pill: true,
                disabled_reason,
                error: self.errors.get(path).cloned(),
                ..RowState::default()
            };
            return field_row(row, control, cx).into_any_element();
        }

        let mut row = RowState {
            label: spec.label_text(),
            help: default_help,
            tooltip: (!tooltip.is_empty()).then(|| (SharedString::new_static(path), tooltip)),
            tag: spec.tag.map(|tag| tag.text()),
            reset: Some(reset),
            hide_overridden_pill: true,
            disabled_reason,
            error: self.errors.get(path).cloned(),
            stacked: path == "winePrefix"
                || matches!(spec.kind, FieldKind::Choice(_) | FieldKind::Text(_)),
            ..RowState::default()
        };
        let control = self.render_control(spec, disabled, false, Some(&mut row), window, cx);
        if self.changed_wide(window)
            && !disabled
            && row.error.is_none()
            && row.status.is_none()
            && row.help_link.is_none()
            && (row.tag.is_none()
                || matches!(spec.kind, FieldKind::Custom(CustomKind::WineVersion)))
            && let Some(default) = self.format_default_value(spec, cx)
        {
            return h_flex()
                .w_full()
                .items_center()
                .py_3()
                .px_3()
                .gap_3()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .items_start()
                        .child(label_with_tooltip(row.label, row.tooltip, cx))
                        .children(row.tag.map(|tag| neutral_pill_tag(tag, cx))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(cx.theme().muted_foreground)
                        .child(default),
                )
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .items_center()
                        .child(div().flex_1().min_w_0().child(control))
                        .children(row.reset),
                )
                .into_any_element();
        }
        field_row(row, control, cx).into_any_element()
    }

    fn render_dormant_gamescope_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let gs = &self.effective.gamescope;
        let mut parts: Vec<String> = Vec::new();
        if !gs.window_type.trim().is_empty() && gs.window_type != "fullscreen" {
            parts.push(match gs.window_type.as_str() {
                "borderless" => t("settings.option.window_type.borderless").to_string(),
                "windowed" => t("settings.option.window_type.windowed").to_string(),
                _ => gs.window_type.clone(),
            });
        }
        for (name, w, h) in [
            (
                t("settings.gamescope.stage_game"),
                gs.game_width.trim(),
                gs.game_height.trim(),
            ),
            (
                t("settings.gamescope.stage_output"),
                gs.upscale_width.trim(),
                gs.upscale_height.trim(),
            ),
        ] {
            if !w.is_empty() || !h.is_empty() {
                let auto = t("settings.gamescope.auto_short");
                let w = if w.is_empty() { auto.as_ref() } else { w };
                let h = if h.is_empty() { auto.as_ref() } else { h };
                parts.push(format!("{name} · {w} × {h}"));
            }
        }
        if !gs.fps_limiter_no_focus.trim().is_empty() {
            parts.push(
                t_args(
                    "settings.gamescope.pill_idle_fps",
                    &[("fps", gs.fps_limiter_no_focus.trim())],
                )
                .to_string(),
            );
        }
        let status_pill = semantic_pill_tag(
            t("settings.game.changed.gamescope_inactive"),
            cx.theme().warning,
            cx,
        );
        let summary = if parts.is_empty() {
            SharedString::default()
        } else {
            parts.join(" · ").into()
        };
        let row = RowState {
            label: if summary.is_empty() {
                t("settings.game.changed.gamescope_inactive")
            } else {
                summary
            },
            status: (!parts.is_empty()).then(|| status_pill.into_any_element()),
            hide_overridden_pill: true,
            ..Default::default()
        };
        field_row(row, div().into_any_element(), cx).into_any_element()
    }

    pub(crate) fn changed_expanded(&self, slug: &'static str, count: usize) -> bool {
        self.changed_expansion
            .get(slug)
            .copied()
            .unwrap_or(count < 6)
    }

    pub(crate) fn set_changed_expanded(
        &mut self,
        slug: &'static str,
        expanded: bool,
        cx: &mut Context<Self>,
    ) {
        self.changed_expansion.insert(slug, expanded);
        cx.notify();
    }

    /// Unified Override Inspector rendered when `FormFilter::Changed` is active.
    pub(super) fn render_changed_overview(
        &self,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut buckets: Vec<(ChangedBucket, Vec<&'static FieldSpec>)> = Vec::new();
        for &spec in fields {
            let b = ChangedBucket::of(spec);
            if let Some((_, list)) = buckets.iter_mut().find(|(k, _)| *k == b) {
                list.push(spec);
            } else {
                buckets.push((b, vec![spec]));
            }
        }

        let groups: Vec<_> = buckets.iter().map(|(g, _)| *g).collect();
        let section = self.inspector.section.filter(|g| groups.contains(g));
        let search = self
            .inspector
            .search
            .as_ref()
            .map(|i| i.read(cx).value())
            .unwrap_or_default();
        let query = search.trim();
        let mut visible = Vec::new();
        let gamescope_dormant = !self.bool_value("gamescope.iroriEnabled");
        let mut selected = Vec::new();
        let mut any_expanded = false;
        let mut cards: Vec<Div> = Vec::with_capacity(buckets.len());
        for (bucket, mut list) in buckets {
            if section.is_some_and(|s| s != bucket) {
                continue;
            }
            let reset_paths: Vec<_> = list.iter().map(|s| s.path).collect();
            if !query.is_empty() {
                list.retain(|s| s.matches(query));
                if list.is_empty() {
                    continue;
                }
            }
            let (slug, label, icon, tone) = bucket.meta(cx);
            let mut body_rows: Vec<AnyElement> = Vec::new();
            let mut dormant_gs_added = false;

            let first_spec = list.first().copied();
            let is_dormant_gs_card = bucket == ChangedBucket::Gamescope && gamescope_dormant;

            // HUD and dormant Gamescope fields are summarized as one row.
            let count = if bucket == ChangedBucket::Hud || is_dormant_gs_card {
                1
            } else {
                list.len()
            };
            let expanded = !query.is_empty() || self.changed_expanded(slug, count);
            any_expanded |= expanded;
            let selected_before = selected.len();
            if expanded && bucket == ChangedBucket::Hud {
                let label = self.selected_fps_cap().map_or_else(
                    || t("settings.hud.fps_cap_off"),
                    |n| t_args("settings.hud.fps_cap_on", &[("fps", &n.to_string())]),
                );
                body_rows.push(div().px_4().py_3().child(label).into_any_element());
            }
            for spec in &list {
                if bucket == ChangedBucket::Hud {
                    break;
                }
                if gamescope_dormant && spec.path.starts_with("gamescope.") {
                    if expanded && !dormant_gs_added {
                        body_rows.push(self.render_dormant_gamescope_row(cx));
                        dormant_gs_added = true;
                    }
                    continue;
                }
                let path = spec.path;
                let checked = self.reset_selection.contains(path);
                if checked && expanded {
                    selected.push(path);
                }
                if !expanded {
                    continue;
                }
                visible.push(path);
                let toggle = Checkbox::new(ElementId::Name(format!("select-reset-{path}").into()))
                    .checked(checked)
                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                        if *on {
                            this.reset_selection.insert(path);
                        } else {
                            this.reset_selection.remove(path);
                        }
                        cx.notify();
                    }));
                body_rows.push(
                    h_flex()
                        .w_full()
                        .items_center()
                        .pl_3()
                        .children(self.inspector.search.is_some().then_some(toggle))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(self.render_changed_row(spec, window, cx)),
                        )
                        .into_any_element(),
                );
            }
            let checked_count = selected.len() - selected_before;
            let hover = cx.theme().primary.opacity(0.08);
            let header = h_flex()
                .w_full()
                .pr_4()
                .gap_2p5()
                .items_center()
                .justify_between()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2p5()
                        .items_center()
                        .id(ElementId::Name(format!("changed-toggle-{slug}").into()))
                        .debug_selector(move || format!("changed-toggle-{slug}"))
                        .keyboard_focusable(cx)
                        .px_4()
                        .py_3()
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_changed_expanded(slug, !expanded, cx)
                        }))
                        .child(
                            Icon::new(if expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .small(),
                        )
                        .child(icon_halo(icon, tone, rems(1.85), cx))
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .min_w_0()
                                .truncate()
                                .child(label),
                        )
                        .child(neutral_pill_tag(count.to_string(), cx))
                        .children(
                            (checked_count > 0)
                                .then(|| semantic_pill_tag(format!("✓ {checked_count}"), tone, cx)),
                        ),
                )
                .child(self.inspector_actions(
                    slug,
                    first_spec,
                    is_dormant_gs_card,
                    reset_paths,
                    !query.is_empty(),
                    cx,
                ))
                .into_any_element();

            let mut all_rows = Vec::with_capacity(count + 1);
            all_rows.push(header);
            all_rows.extend(body_rows);
            cards.push(divided_card(all_rows, cx));
        }

        let toolbar = self.inspector_bar(groups, visible, selected, cx);
        let mut body = self.changed_cards(cards, any_expanded, toolbar, window, cx);
        if !query.is_empty()
            && !any_expanded
            && !fields
                .iter()
                .any(|s| section.is_none_or(|g| g == ChangedBucket::of(s)) && s.matches(query))
        {
            body = body.child(
                div()
                    .text_sm()
                    .child(t_args("settings.common.no_match", &[("query", query)])),
            );
        }
        body
    }

    fn inspector_actions(
        &self,
        slug: &'static str,
        first_spec: Option<&'static FieldSpec>,
        is_dormant_gs_card: bool,
        reset_paths: Vec<&'static str>,
        filtered: bool,
        cx: &Context<Self>,
    ) -> Div {
        let open_btn = first_spec
            .filter(|_| matches!(self.target, super::FormTarget::Game(_)))
            .map(|target_spec| {
                let mut btn = capsule_btn(
                    ElementId::Name(format!("changed-open-sec-{slug}").into()),
                    CapsuleBtnVariant::Outline,
                    Size::XSmall,
                    None,
                    Some(t("settings.game.changed.open_panel")),
                    Box::new(cx.listener(move |_, _, _, cx| {
                        cx.emit(super::JumpToField(target_spec));
                    })),
                );
                btn.debug_id = Some(format!("changed-open-sec-{slug}").into());
                btn
            });
        let mut reset_btn = capsule_btn(
            ElementId::Name(format!("changed-reset-sec-{slug}").into()),
            CapsuleBtnVariant::Ghost,
            Size::XSmall,
            Some(IconName::RotateCcw),
            Some(t("settings.game.reset_all.confirm")),
            Box::new(cx.listener(move |this, _, window, cx| {
                this.reset_inspected(
                    if is_dormant_gs_card {
                        &["gamescope"]
                    } else {
                        &reset_paths
                    },
                    window,
                    cx,
                );
            })),
        );
        reset_btn.debug_id = Some(format!("changed-reset-sec-{slug}").into());
        reset_btn.tooltip = Some(t("settings.game.changed.reset_section_tip"));

        h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .children(open_btn)
            .children((!filtered).then_some(reset_btn))
    }
    fn changed_cards(
        &self,
        cards: Vec<Div>,
        any_expanded: bool,
        toolbar: Div,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let mut body = v_flex().w_full().max_w(rems(84.)).gap_3().child(toolbar);
        if viewport_rem(window) >= 68. && any_expanded {
            body = body.child(
                h_flex()
                    .w_full()
                    .pl_10()
                    .pr_3()
                    .gap_3()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(div().flex_1().child(t("settings.backup.part_settings")))
                    .child(div().flex_1().child(t("settings.steam_bar.scope_global")))
                    .child(div().flex_1().child(t("settings.sync.game_settings"))),
            );
        }
        body.children(cards)
    }

    pub(crate) fn changed_wide(&self, window: &Window) -> bool {
        viewport_rem(window) >= 68.
    }
}

fn abbreviate_home(path: &str) -> String {
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
        && let Some(rest) = path.strip_prefix(&home)
        && (rest.is_empty() || rest.starts_with('/'))
    {
        return format!("~{rest}");
    }
    path.to_string()
}

fn prefix_profile_label(id: &str, cx: &Context<SettingsForm>) -> SharedString {
    let trimmed = id.trim();
    if trimmed.is_empty() || trimmed == PROFILE_NONE_ID {
        return t("settings.prefix_profile.none");
    }
    if trimmed == PROFILE_GAMING_ID {
        return t("settings.prefix_profile.gaming");
    }
    let app = backend(cx).settings.app();
    if let Some(custom) = app.prefix_profiles.iter().find(|p| p.id == trimmed)
        && !custom.name.trim().is_empty()
    {
        return custom.name.clone().into();
    }
    trimmed.to_string().into()
}
