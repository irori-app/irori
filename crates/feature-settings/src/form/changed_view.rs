//! Dedicated Override Inspector for `Game Settings -> Changed`:
//! groups overridden form fields into one unified card per section (no double
//! sub-group headers, no redundant `Overridden` pills on every row, no 2000 px
//! ultrawide sprawl), shows `Default: <value>` context beneath each live
//! control, provides 1-click per-section Reset, and collapses dormant
//! Gamescope child overrides when Gamescope itself is off.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, Div, ElementId, Hsla, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, Styled as _, Window, div, rems,
};
use irori_core::prefix_profiles::{PROFILE_GAMING_ID, PROFILE_NONE_ID, resolve_profile};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, icon_halo};
use serde_json::Value;

use crate::registry::{CustomKind, FieldKind, FieldSection, FieldSpec};
use crate::value::get_path;
use crate::widgets::{
    CAPSULE_RADIUS, RowState, field_row, group_panel, neutral_pill_tag, semantic_pill_tag,
};

use super::SettingsForm;
use super::bento::pack_bento_columns;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChangedBucket {
    Wine,
    DisplayPerf,
    Launch,
    CloudSaves,
    Artwork,
    Other,
}

impl ChangedBucket {
    fn of(section: FieldSection) -> Self {
        match section {
            FieldSection::Wine => Self::Wine,
            FieldSection::Performance | FieldSection::Gpu => Self::DisplayPerf,
            FieldSection::Launch => Self::Launch,
            FieldSection::CloudSaves => Self::CloudSaves,
            FieldSection::Artwork => Self::Artwork,
            _ => Self::Other,
        }
    }

    fn slug(self) -> &'static str {
        match self {
            Self::Wine => "wine",
            Self::DisplayPerf => "display-perf",
            Self::Launch => "launch",
            Self::CloudSaves => "saves",
            Self::Artwork => "artwork",
            Self::Other => "other",
        }
    }

    fn label(self) -> SharedString {
        match self {
            Self::Wine => FieldSection::Wine.label(),
            Self::DisplayPerf => {
                if cfg!(windows) {
                    t("settings.game.section.display_gpu")
                } else {
                    t("settings.game.section.display_perf")
                }
            }
            Self::Launch => FieldSection::Launch.label(),
            Self::CloudSaves => FieldSection::CloudSaves.label(),
            Self::Artwork => FieldSection::Artwork.label(),
            Self::Other => t("settings.page.advanced"),
        }
    }

    fn icon_and_tone(self, cx: &Context<SettingsForm>) -> (IconName, Hsla) {
        let th = cx.theme();
        match self {
            Self::Wine => (IconName::Wine, th.magenta),
            Self::DisplayPerf => (IconName::Gauge, th.cyan),
            Self::Launch => (IconName::Rocket, th.primary),
            Self::CloudSaves => (IconName::Cloud, th.blue),
            Self::Artwork => (IconName::Image, th.green),
            Self::Other => (IconName::SlidersHorizontal, th.muted_foreground),
        }
    }
}

impl SettingsForm {
    /// Human-readable representation of a field's inherited default value.
    fn format_default_value(&self, spec: &FieldSpec, cx: &Context<Self>) -> Option<SharedString> {
        let raw = get_path(&self.defaults_json, spec.path);
        match spec.kind {
            FieldKind::Toggle => {
                let b = raw.and_then(Value::as_bool).unwrap_or(false);
                let shown = if spec.inverted { !b } else { b };
                Some(if shown {
                    t("settings.common.on")
                } else {
                    t("settings.gamescope.off")
                })
            }
            FieldKind::Choice(opts) => {
                let cur = raw.and_then(Value::as_str).unwrap_or_default();
                let found = opts
                    .iter()
                    .find(|o| o.value.key() == cur)
                    .map(|o| o.label.text());
                found.or_else(|| {
                    if cur.is_empty() {
                        Some(t("settings.gamescope.auto_short"))
                    } else {
                        Some(SharedString::from(cur.to_string()))
                    }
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
                if s.is_empty() {
                    Some(t("settings.gamescope.auto_short"))
                } else {
                    Some(SharedString::from(abbreviate_home(&s)))
                }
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
        let reset = Button::new(ElementId::Name(format!("reset-{path}").into()))
            .debug_selector(move || format!("reset-{path}"))
            .ghost()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::RotateCcw)
            .tooltip(t("settings.field.use_default"))
            .on_click(cx.listener(move |this, _, window, cx| this.reset_field(path, window, cx)))
            .into_any_element();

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

        // Keep Prefix Winetricks profile compact in the Changed inspector:
        // show active profile pill + Edit jump to Compatibility instead of
        // embedding the full Custom editor & Winetricks catalog here.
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
            let edit_btn = match &self.target {
                super::FormTarget::Game(_) => Some(
                    Button::new("changed-edit-prefix-profile")
                        .ghost()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Pencil)
                        .tooltip(t("settings.common.edit"))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(super::JumpToField(spec));
                        })),
                ),
                _ => None,
            };
            let control = h_flex()
                .items_center()
                .gap_1p5()
                .child(neutral_pill_tag(badge_text, cx))
                .children(edit_btn)
                .into_any_element();
            let row = RowState {
                label: spec.label_text(),
                help: default_help,
                help_link: None,
                tooltip: (!tooltip.is_empty()).then(|| (SharedString::new_static(path), tooltip)),
                tag: None,
                status: None,
                reset: Some(reset),
                changed_from_default: false,
                hide_overridden_pill: true,
                disabled_reason,
                error: self.errors.get(path).cloned(),
                stacked: false,
            };
            return field_row(row, control, cx).into_any_element();
        }

        let mut row = RowState {
            label: spec.label_text(),
            help: default_help,
            help_link: None,
            tooltip: (!tooltip.is_empty()).then(|| (SharedString::new_static(path), tooltip)),
            tag: spec.tag.map(|tag| tag.text()),
            status: None,
            reset: Some(reset),
            changed_from_default: false,
            hide_overridden_pill: true,
            disabled_reason,
            error: self.errors.get(path).cloned(),
            stacked: path == "winePrefix" || matches!(spec.kind, FieldKind::Choice(_)),
        };
        let control = self.render_control(spec, disabled, false, Some(&mut row), window, cx);
        field_row(row, control, cx).into_any_element()
    }

    fn render_dormant_gamescope_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let gs = &self.effective.gamescope;
        let mut parts: Vec<String> = Vec::new();
        if !gs.window_type.trim().is_empty() && gs.window_type != "fullscreen" {
            parts.push(gs.window_type.clone());
        }
        if !gs.upscale_width.trim().is_empty() || !gs.upscale_height.trim().is_empty() {
            parts.push(format!(
                "{} × {}",
                gs.upscale_width.trim(),
                gs.upscale_height.trim()
            ));
        }
        if !gs.game_width.trim().is_empty() || !gs.game_height.trim().is_empty() {
            parts.push(format!(
                "{} × {}",
                gs.game_width.trim(),
                gs.game_height.trim()
            ));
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
        let summary: SharedString = if parts.is_empty() {
            SharedString::default()
        } else {
            parts.join(" · ").into()
        };
        let warning = cx.theme().warning;
        let reset = Button::new("changed-reset-dormant-gamescope")
            .ghost()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::RotateCcw)
            .label(t("settings.game.reset_all.confirm"))
            .on_click(cx.listener(|this, _, window, cx| {
                if let super::FormTarget::Game(id) = &this.target {
                    backend(cx).settings.set_game_value(id, "gamescope", None);
                    this.reload(window, cx);
                }
            }))
            .into_any_element();

        let row = RowState {
            label: t("settings.game.section.gamescope"),
            help: summary,
            status: Some(
                semantic_pill_tag(t("settings.game.changed.gamescope_inactive"), warning, cx)
                    .into_any_element(),
            ),
            hide_overridden_pill: true,
            ..Default::default()
        };
        field_row(row, reset, cx).into_any_element()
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
            let b = ChangedBucket::of(spec.section);
            if let Some((_, list)) = buckets.iter_mut().find(|(k, _)| *k == b) {
                list.push(spec);
            } else {
                buckets.push((b, vec![spec]));
            }
        }

        let border = hairline_color(cx);
        let gamescope_dormant = !self.bool_value("gamescope.iroriEnabled");

        let mut cards: Vec<(usize, Div)> = Vec::with_capacity(buckets.len());
        for (bucket, list) in buckets {
            let (icon, tone) = bucket.icon_and_tone(cx);
            let mut rows: Vec<AnyElement> = Vec::new();
            let mut dormant_gs_added = false;
            let reset_paths: Vec<&'static str> = list.iter().map(|s| s.path).collect();

            for spec in &list {
                if gamescope_dormant && spec.path.starts_with("gamescope.") {
                    if !dormant_gs_added {
                        rows.push(self.render_dormant_gamescope_row(cx));
                        dormant_gs_added = true;
                    }
                    continue;
                }
                rows.push(self.render_changed_row(spec, window, cx));
            }
            if rows.is_empty() {
                continue;
            }

            let count = rows.len();
            let slug = bucket.slug();
            let header = h_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_2p5()
                .items_center()
                .justify_between()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2p5()
                        .items_center()
                        .child(icon_halo(icon, tone, rems(1.85), cx))
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .min_w_0()
                                .truncate()
                                .child(bucket.label()),
                        )
                        .child(neutral_pill_tag(count.to_string(), cx)),
                )
                .child(
                    Button::new(ElementId::Name(format!("changed-reset-sec-{slug}").into()))
                        .ghost()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::RotateCcw)
                        .label(t("settings.game.reset_all.confirm"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            for p in &reset_paths {
                                this.reset_field(p, window, cx);
                            }
                        })),
                );

            let card = rows
                .into_iter()
                .fold(group_panel(cx).child(header), |panel, row| {
                    panel.child(div().border_t_1().border_color(border).child(row))
                });
            cards.push((count + 1, card));
        }

        let viewport_rem =
            f32::from(irori_ui::style::visible_size(window).width) / f32::from(window.rem_size());
        if cards.len() >= 2 && viewport_rem >= 76.0 {
            let packed = pack_bento_columns(cards, 2);
            let mut row = h_flex().w_full().max_w(rems(84.)).gap_5().items_start();
            for col in packed {
                row = row.child(v_flex().flex_1().min_w_0().gap_4().children(col));
            }
            row
        } else {
            v_flex()
                .w_full()
                .max_w(rems(60.))
                .gap_4()
                .children(cards.into_iter().map(|(_, c)| c))
        }
    }

    pub(crate) fn changed_uses_two_columns(&self, window: &Window) -> bool {
        let viewport_rem =
            f32::from(irori_ui::style::visible_size(window).width) / f32::from(window.rem_size());
        if viewport_rem < 76.0 {
            return false;
        }
        let mut seen: Vec<ChangedBucket> = Vec::new();
        for spec in self.visible_fields() {
            let b = ChangedBucket::of(spec.section);
            if !seen.contains(&b) {
                seen.push(b);
                if seen.len() >= 2 {
                    return true;
                }
            }
        }
        false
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
