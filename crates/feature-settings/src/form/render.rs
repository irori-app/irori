use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonGroup, ButtonVariants as _};
use gpui_kit::component::input::{Input, Textarea, TextareaState};
use gpui_kit::component::link::Link;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::Select;
use gpui_kit::component::slider::Slider;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, StyledExt as _,
    WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Window, div, rems,
};
use irori_core::controller_prefs::{
    DEFAULT_GAME_PROFILE_ID, GAME_PROFILE_OFF, combine_steam_launch_options,
    steam_env_prefix_for_profile_file,
};
use irori_core::hud::resolve_effective_hud;
use irori_core::settings::UiPrefs;
use irori_core::{HostPlatform, HudBackend, Paths, Runner, TrayIconMode};
use irori_runtime::hud::launch_env::steam_launch_snippet;
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, backend, models};
use serde_json::Value;

use crate::registry::{
    ActionKind, ChoiceValue, CustomKind, FieldKind, FieldSpec, PanelKind, TextKind,
};
use crate::widgets::{
    PairedRow, RowState, SegmentedOption, capsule_choice, field_row, group_header, group_panel,
    muted, paired_field_row, panel, section_heading, segmented_choice,
};

use super::SettingsForm;

#[derive(Clone, Copy)]
struct GroupLayout {
    compact_rows: bool,
    narrow_rail: bool,
    side_by_side: bool,
    first_tight: bool,
}

impl SettingsForm {
    /// A field's help, followed by what the displays say about it.
    fn field_help(&self, spec: &FieldSpec) -> SharedString {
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

    fn render_field(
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
        let path = spec.path;
        let reset = overridden.then(|| {
            Button::new(id("reset"))
                .ghost()
                .xsmall()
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
            disabled_reason,
            error: self.errors.get(spec.path).cloned(),
            stacked: narrow_rail && matches!(spec.kind, FieldKind::Choice(_)),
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
        let theme = cx.theme();
        paired_field_row(
            PairedRow {
                label: t(pair.label_key),
                help: help.into(),
                tooltip,
                first_sublabel: t(pair.first_sublabel_key),
                first_ctrl: ctrl_a,
                separator: pair.separator,
                second_sublabel: t(pair.second_sublabel_key),
                second_ctrl: ctrl_b,
                error,
            },
            cx,
        )
        .id(ElementId::Name(format!("pair-{pair_id}").into()))
        .debug_selector(move || format!("pair-{pair_id}"))
        .when(highlighted, |d| {
            d.rounded(theme.radius)
                .bg(theme.primary.opacity(0.14))
                .border_1()
                .border_color(theme.primary.opacity(0.45))
        })
        .into_any_element()
    }

    fn render_control(
        &self,
        spec: &'static FieldSpec,
        disabled: bool,
        compact_pair: bool,
        row: Option<&mut RowState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = |part: &str| ElementId::Name(format!("{part}-{}", spec.path).into());
        let path = spec.path;
        let label = spec.label_text();
        match spec.kind {
            FieldKind::Toggle => {
                let inverted = spec.inverted;
                let checked = if spec.path == "iroriUi.reduceMotion" {
                    self.bool_value("iroriUi.reduceMotion") || self.bool_value("disableAnimations")
                } else {
                    self.bool_value(spec.path)
                } ^ inverted;
                Switch::new(id("field"))
                    .checked(checked)
                    .disabled(disabled)
                    .accessibility_label(label)
                    .on_change(cx.listener(move |this, on: &bool, window, cx| {
                        this.write(path, Value::Bool(*on ^ inverted), window, cx)
                    }))
                    .into_any_element()
            }
            FieldKind::Text(kind) => {
                if let TextKind::Number { min, max } = kind
                    && path == "iroriSteamTagLimit"
                {
                    let current = self
                        .value(path)
                        .and_then(Value::as_u64)
                        .map(|n| (n as u32).clamp(min, max))
                        .unwrap_or(max);
                    let dec = current.saturating_sub(1).max(min);
                    let inc = current.saturating_add(1).min(max);
                    return h_flex()
                        .gap_1()
                        .items_center()
                        .child(
                            Button::new(id("dec"))
                                .outline()
                                .small()
                                .icon(IconName::Minus)
                                .accessibility_label(t("settings.stepper.decrease"))
                                .disabled(disabled || current <= min)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.write(path, Value::from(dec), window, cx);
                                })),
                        )
                        .child(
                            div()
                                .w_10()
                                .text_center()
                                .text_sm()
                                .font_medium()
                                .child(current.to_string()),
                        )
                        .child(
                            Button::new(id("inc"))
                                .outline()
                                .small()
                                .icon(IconName::Plus)
                                .accessibility_label(t("settings.stepper.increase"))
                                .disabled(disabled || current >= max)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.write(path, Value::from(inc), window, cx);
                                })),
                        )
                        .into_any_element();
                }
                let Some(state) = self.texts.get(spec.path) else {
                    return div().into_any_element();
                };
                if path == "steamGridDbApiKey" {
                    let has_key = backend(cx).steamgrid_key_saved_cached();
                    if let Some(row) = row {
                        row.status = Some(
                            if has_key {
                                Tag::success()
                                    .xsmall()
                                    .child(t("settings.steamgriddb.configured"))
                            } else {
                                Tag::secondary()
                                    .xsmall()
                                    .outline()
                                    .child(t("settings.steamgriddb.not_set"))
                            }
                            .into_any_element(),
                        );
                        row.help_link = Some(
                            Link::new("steamgriddb-api-key-link")
                                .href("https://www.steamgriddb.com/profile/preferences/api")
                                .text_xs()
                                .child(t("settings.steamgriddb.get_key"))
                                .into_any_element(),
                        );
                    }
                    let input = Input::new(state)
                        .id(id("field"))
                        .aria_label(label)
                        .disabled(disabled)
                        .mask_toggle()
                        .w_64();
                    return h_flex()
                        .gap_2()
                        .items_center()
                        .child(input)
                        .when(has_key, |r| {
                            r.child(
                                Button::new("steamgriddb-clear")
                                    .ghost()
                                    .small()
                                    .label(t("settings.steamgriddb.clear"))
                                    .disabled(disabled)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.write(path, Value::String(String::new()), window, cx);
                                    })),
                            )
                        })
                        .into_any_element();
                }
                let open_dir = (kind == TextKind::Directory).then(|| {
                    let raw = self
                        .value(path)
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .trim()
                        .to_string();
                    let has_path = !raw.is_empty();
                    Button::new(id("open-dir"))
                        .debug_selector(move || format!("open-dir-{path}"))
                        .ghost()
                        .xsmall()
                        .icon(IconName::ExternalLink)
                        .accessibility_label(t("settings.action.open_folder"))
                        .tooltip(t("settings.action.open_folder"))
                        .disabled(disabled || !has_path)
                        .on_click(move |_, window, cx| {
                            super::open_existing_directory(&raw, window, cx);
                        })
                });
                let picker = matches!(kind, TextKind::Directory | TextKind::File).then(|| {
                    Button::new(id("pick"))
                        .ghost()
                        .xsmall()
                        .icon(IconName::FolderOpen)
                        .tooltip(if kind == TextKind::Directory {
                            t("settings.picker.choose_folder")
                        } else {
                            t("settings.picker.choose_file")
                        })
                        .disabled(disabled)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.pick_path(path, kind == TextKind::Directory, window, cx)
                        }))
                });
                let prefixes = (path == "winePrefix")
                    .then(|| self.prefix_menu(disabled, cx))
                    .flatten();
                let mut suffix_controls: Vec<AnyElement> = Vec::new();
                if let Some(menu) = prefixes {
                    suffix_controls.push(menu.into_any_element());
                }
                if let Some(open) = open_dir {
                    suffix_controls.push(open.into_any_element());
                }
                if let Some(pick) = picker {
                    suffix_controls.push(pick.into_any_element());
                }
                let picker = (!suffix_controls.is_empty()).then(|| {
                    h_flex()
                        .items_center()
                        .children(suffix_controls)
                        .into_any_element()
                });
                let wide = matches!(
                    kind,
                    TextKind::Plain | TextKind::Directory | TextKind::File | TextKind::Secret
                );
                Input::new(state)
                    .id(id("field"))
                    .aria_label(label)
                    .disabled(disabled)
                    .when(kind == TextKind::Secret, Input::mask_toggle)
                    .when(wide && !compact_pair, |i| i.w_80())
                    .when(wide && compact_pair, |i| i.w_48())
                    .when(!wide && !compact_pair, |i| i.w_24())
                    .when(!wide && compact_pair, |i| i.w_20())
                    .when_some(picker, |i, p| i.suffix(p))
                    .into_any_element()
            }
            FieldKind::Choice(options) if crate::layout::is_segmented_choice(spec.path) => {
                let current = self.value(spec.path).cloned().unwrap_or(Value::Null);
                let items = options.iter().map(|opt| {
                    let key = opt.value.key();
                    let seg_id = format!("seg-{path}-{key}");
                    let json = opt.value.to_json();
                    SegmentedOption {
                        id: ElementId::Name(seg_id.clone().into()),
                        debug_id: seg_id,
                        label: opt.label.text(),
                        selected: opt.value.matches(&current),
                        on_click: Box::new(cx.listener(move |this, _, window, cx| {
                            this.write(path, json.clone(), window, cx)
                        })),
                    }
                });
                segmented_choice(items, disabled, cx)
            }
            FieldKind::Choice(options) => {
                if path == "iroriArtCacheLimit" && !compact_pair {
                    let current = self.value(path).cloned().unwrap_or(Value::Null);
                    return h_flex()
                        .gap_1()
                        .flex_wrap()
                        .items_center()
                        .children(options.iter().enumerate().map(|(ix, opt)| {
                            let selected = opt.value.matches(&current);
                            let val = opt.value;
                            Button::new(ElementId::Name(format!("art-cache-{ix}").into()))
                                .outline()
                                .small()
                                .selected(selected)
                                .disabled(disabled)
                                .label(opt.label.text())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.write(path, val.to_json(), window, cx);
                                }))
                        }))
                        .into_any_element();
                }
                match self.choices.get(spec.path) {
                    Some(state) => Select::new(state)
                        .id(id("field"))
                        .accessibility_label(label)
                        .disabled(disabled)
                        .when(compact_pair, |s| s.w_40())
                        .when(!compact_pair, |s| s.w_64())
                        .into_any_element(),
                    None => div().into_any_element(),
                }
            }
            FieldKind::Custom(kind) => {
                let mut fallback = RowState::default();
                let row = row.unwrap_or(&mut fallback);
                if matches!(
                    kind,
                    CustomKind::EnvVars
                        | CustomKind::DllOverrides
                        | CustomKind::Wrappers
                        | CustomKind::GogSaves
                        | CustomKind::ThemeName
                        | CustomKind::AccentColor
                        | CustomKind::DownloadSpeed
                ) {
                    row.stacked = true;
                }
                self.render_custom(spec, kind, row, window, cx)
            }
            FieldKind::Panel(_) => {
                if let Some(row) = row {
                    row.stacked = true;
                }
                match self.panels.get(spec.path) {
                    Some(view) => view.clone().into_any_element(),
                    None => div().into_any_element(),
                }
            }
            FieldKind::Action(action) => {
                if action == ActionKind::ImportHeroic
                    && let Some(summary) = &self.import_summary
                    && let Some(row) = row
                {
                    row.help = summary.clone();
                }
                let (key, danger) = match action {
                    ActionKind::ResetSettings => ("settings.action.reset_settings", true),
                    ActionKind::ImportHeroic
                    | ActionKind::ImportLutris
                    | ActionKind::ImportBottles
                    | ActionKind::ImportFaugus
                    | ActionKind::ImportPlaynite => ("settings.action.import", false),
                    ActionKind::OpenWindowsFiles => ("settings.action.use_irori", false),
                };
                Button::new(id("action"))
                    .label(t(key))
                    .when(danger, |b| b.danger())
                    .loading(self.busy.contains(&action))
                    .disabled(self.busy.contains(&action))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.run_action(action, window, cx)),
                    )
                    .into_any_element()
            }
        }
    }

    fn render_custom(
        &self,
        spec: &'static FieldSpec,
        kind: CustomKind,
        row: &mut RowState,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = spec.path;
        match kind {
            CustomKind::WineVersion => {
                let Some(wine) = &self.wine else {
                    return div().into_any_element();
                };
                let empty = wine.builds.as_ref().is_some_and(|b| b.is_empty())
                    && self
                        .value(path)
                        .and_then(|v| v.get("bin"))
                        .and_then(Value::as_str)
                        .is_none_or(|b| b.is_empty());
                if wine.loading {
                    row.help = t("settings.wine.searching");
                }
                if empty {
                    row.help = t("settings.wine.none_found");
                    return Button::new("open-wine-manager")
                        .label(t("settings.wine.open_manager"))
                        .on_click(|_, _, cx| irori_ui::navigate(Route::WineManager, cx))
                        .into_any_element();
                }
                if let Some(bin) = self
                    .value(path)
                    .and_then(|v| v.get("bin"))
                    .and_then(Value::as_str)
                    && !bin.is_empty()
                    && row.help.is_empty()
                {
                    row.help = bin.to_string().into();
                }
                let select = Select::new(&wine.select)
                    .id("field-wineVersion")
                    .accessibility_label(spec.label_text())
                    .placeholder(if wine.loading {
                        t("settings.common.loading")
                    } else {
                        t("settings.wine.choose_build")
                    })
                    .w_64();
                if matches!(self.target, super::FormTarget::Defaults)
                    && crate::view::SettingsSection::WineManager.supported_on_host()
                {
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(select)
                        .child(
                            Button::new("wine-version-manage")
                                .outline()
                                .small()
                                .label(t("settings.game_defaults.wine.manage"))
                                .on_click(|_, _, cx| irori_ui::navigate(Route::WineManager, cx)),
                        )
                        .into_any_element()
                } else {
                    select.into_any_element()
                }
            }
            CustomKind::ToolVersion(_) => match self.choices.get(path) {
                Some(state) => Select::new(state)
                    .id(path)
                    .accessibility_label(spec.label_text())
                    .w_64()
                    .into_any_element(),
                None => div().into_any_element(),
            },
            CustomKind::GpuCard => match self.choices.get(path) {
                Some(state) => Select::new(state)
                    .id("field-iroriGpu")
                    .accessibility_label(spec.label_text())
                    .placeholder(t("settings.gpu.system_choice"))
                    .disabled(row.disabled_reason.is_some())
                    .w_80()
                    .into_any_element(),
                None => div().into_any_element(),
            },
            CustomKind::HiddenGpu => match self.choices.get(path) {
                Some(state) => Select::new(state)
                    .id("field-iroriHideGpu")
                    .accessibility_label(spec.label_text())
                    .placeholder(t("settings.hide_gpu.none"))
                    .disabled(row.disabled_reason.is_some())
                    .w_80()
                    .into_any_element(),
                None => div().into_any_element(),
            },
            CustomKind::ThemeName | CustomKind::AccentColor | CustomKind::FontFamily => {
                match self.panels.get(path) {
                    Some(view) => view.clone().into_any_element(),
                    None => div().into_any_element(),
                }
            }
            CustomKind::FontSize | CustomKind::Percent => {
                let Some(state) = self.sliders.get(path) else {
                    return div().into_any_element();
                };
                let v = state.read(cx).value().start();
                let label = match kind {
                    CustomKind::FontSize => format!("{:.0}%", v / 16. * 100.),
                    _ => format!("{v:.0}%"),
                };
                let defaults = UiPrefs::default();
                let reset_value = match path {
                    "iroriUi.fontSize" => defaults.font_size,
                    "iroriUi.libraryBackgroundStrength" => {
                        defaults.library_background_strength as f32
                    }
                    _ => defaults.library_background_dim as f32,
                };
                h_flex()
                    .gap_3()
                    .w_80()
                    .child(
                        Slider::new(state)
                            .accessibility_label(spec.label_text())
                            .flex_1(),
                    )
                    .child(
                        div()
                            .w_16()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .text_sm()
                            .text_right()
                            .child(label),
                    )
                    .child(
                        Button::new(ElementId::Name(format!("default-{path}").into()))
                            .ghost()
                            .xsmall()
                            .icon(IconName::RotateCcw)
                            .tooltip(t("settings.field.default_size"))
                            .disabled((v - reset_value).abs() < f32::EPSILON)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(s) = this.sliders.get(path) {
                                    s.update(cx, |s, cx| s.set_value(reset_value, window, cx));
                                }
                                this.slider_changed(path, reset_value, true, window, cx);
                            })),
                    )
                    .into_any_element()
            }
            CustomKind::EnvVars
            | CustomKind::DllOverrides
            | CustomKind::Wrappers
            | CustomKind::GogSaves => self.render_pairs(spec, cx).into_any_element(),
            CustomKind::DownloadSpeed => {
                let Some(state) = self.texts.get(path) else {
                    return div().into_any_element();
                };
                let current = self.value(path).and_then(Value::as_u64).unwrap_or(0);
                let muted_fg = cx.theme().muted_foreground;
                let presets: [(u64, SharedString); 5] = [
                    (0, t("settings.download_speed.unlimited")),
                    (5_120, "5 MB/s".into()),
                    (15_360, "15 MB/s".into()),
                    (30_720, "30 MB/s".into()),
                    (51_200, "50 MB/s".into()),
                ];
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        Input::new(state)
                            .id("field-maxDownloadSpeed")
                            .aria_label(spec.label_text())
                            .w_40()
                            .suffix(div().text_xs().text_color(muted_fg).child("KB/s")),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_1p5()
                            .children(presets.into_iter().map(|(kbps, preset_label)| {
                                let active = current == kbps;
                                Button::new(ElementId::Name(format!("speed-preset-{kbps}").into()))
                                    .debug_selector(move || format!("speed-preset-{kbps}"))
                                    .xsmall()
                                    .when(active, |b| b.primary())
                                    .when(!active, |b| b.outline())
                                    .label(preset_label)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.errors.remove(path);
                                        if let Some(input) = this.texts.get(path) {
                                            input.update(cx, |s, cx| {
                                                s.set_value(kbps.to_string(), window, cx)
                                            });
                                        }
                                        this.write(path, Value::from(kbps), window, cx);
                                    }))
                            })),
                    )
                    .into_any_element()
            }
            CustomKind::NetworkMode => {
                let current = self.value(path).and_then(Value::as_str).unwrap_or("auto");
                row.help = match current {
                    "online" => t("settings.network_mode.hint.online"),
                    "offline" => t("settings.network_mode.hint.offline"),
                    _ => t("settings.network_mode.hint.auto"),
                };
                ButtonGroup::new("field-iroriNetworkMode")
                    .outline()
                    .small()
                    .children(crate::registry::NETWORK_MODE.iter().map(|opt| {
                        let key = match opt.value {
                            ChoiceValue::Str(s) => s,
                            _ => "auto",
                        };
                        Button::new(ElementId::Name(format!("network-mode-{key}").into()))
                            .debug_selector(move || format!("network-mode-{key}"))
                            .label(opt.label.text())
                            .selected(current == key)
                    }))
                    .on_click(cx.listener(|this, ix: &Vec<usize>, window, cx| {
                        if let Some(&i) = ix.first()
                            && let Some(opt) = crate::registry::NETWORK_MODE.get(i)
                        {
                            this.write("iroriNetworkMode", opt.value.to_json(), window, cx);
                        }
                    }))
                    .into_any_element()
            }
            CustomKind::TrayIcon => {
                let host = HostPlatform::current();
                let current = TrayIconMode::from_flags(
                    self.bool_value("noTrayIcon"),
                    self.bool_value("darkTrayIcon"),
                    self.bool_value("iroriGenericTrayIcon"),
                    host,
                );
                row.help = match current {
                    TrayIconMode::Off => t("settings.tray_icon.hint.off"),
                    TrayIconMode::Show => t("settings.tray_icon.hint.show"),
                    TrayIconMode::Generic => t("settings.tray_icon.hint.generic"),
                    TrayIconMode::Silhouette => t("settings.tray_icon.hint.silhouette"),
                };
                let mut options = vec![
                    (TrayIconMode::Off, "off", t("settings.option.tray_icon.off")),
                    (
                        TrayIconMode::Show,
                        "show",
                        t("settings.option.tray_icon.show"),
                    ),
                ];
                if host == HostPlatform::Linux {
                    options.push((
                        TrayIconMode::Generic,
                        "generic",
                        t("settings.option.tray_icon.generic"),
                    ));
                }
                options.push((
                    TrayIconMode::Silhouette,
                    "silhouette",
                    t("settings.option.tray_icon.silhouette"),
                ));
                let items = options.into_iter().map(|(mode, key, label)| {
                    let seg_id = format!("tray-icon-{key}");
                    SegmentedOption {
                        id: ElementId::Name(seg_id.clone().into()),
                        debug_id: seg_id,
                        label,
                        selected: current == mode,
                        on_click: Box::new(cx.listener(move |this, _, window, cx| {
                            this.write_tray_icon_mode(mode, window, cx);
                        })),
                    }
                });
                capsule_choice(items, row.disabled_reason.is_some(), cx)
            }
            CustomKind::ControllerProfile => {
                let controller = models(cx).settings.read(cx).app.controller.clone();
                let current = self
                    .value(path)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                let default_label = t("settings.controller_map.games.profile_default");
                let global_profile_name: SharedString = match controller.active_game_profile_id() {
                    DEFAULT_GAME_PROFILE_ID => default_label.clone(),
                    id => controller
                        .game_profile(id)
                        .map(|p| SharedString::from(p.name.clone()))
                        .unwrap_or_else(|| default_label.clone()),
                };
                let follow_label: SharedString = if controller.game_remap_enabled {
                    t_args(
                        "settings.field.controller_profile.follow_global_active",
                        &[("profile", global_profile_name.as_ref())],
                    )
                } else {
                    t("settings.field.controller_profile.follow_global_off")
                };
                let off_label = t("settings.field.controller_profile.off");
                let selected_label: SharedString = if current.is_empty() {
                    follow_label.clone()
                } else if current == GAME_PROFILE_OFF {
                    off_label.clone()
                } else if current == DEFAULT_GAME_PROFILE_ID {
                    default_label.clone()
                } else {
                    controller
                        .game_profile(&current)
                        .map(|p| SharedString::from(p.name.clone()))
                        .unwrap_or_else(|| SharedString::from(current.clone()))
                };

                let mut choices: Vec<(String, SharedString)> = vec![
                    (String::new(), follow_label),
                    (GAME_PROFILE_OFF.to_owned(), off_label),
                    (DEFAULT_GAME_PROFILE_ID.to_owned(), default_label),
                ];
                for profile in &controller.game_profiles {
                    choices.push((profile.id.clone(), SharedString::from(profile.name.clone())));
                }

                let form = cx.entity().downgrade();
                let current_for_menu = current.clone();
                let dropdown = Button::new("field-iroriControllerProfile")
                    .debug_selector(|| "field-iroriControllerProfile".into())
                    .outline()
                    .small()
                    .dropdown_caret(true)
                    .disabled(row.disabled_reason.is_some())
                    .label(selected_label)
                    .dropdown_menu(move |mut menu, _, _| {
                        for (ix, (val, label)) in choices.iter().enumerate() {
                            if ix == 2 {
                                menu = menu.separator();
                            }
                            let form = form.clone();
                            let val = val.clone();
                            let checked = current_for_menu == val;
                            menu = menu.item(
                                PopupMenuItem::new(label.clone()).checked(checked).on_click(
                                    move |_, window, cx| {
                                        let _ = form.update(cx, |this, cx| {
                                            this.write(
                                                "iroriControllerProfile",
                                                Value::String(val.clone()),
                                                window,
                                                cx,
                                            );
                                        });
                                    },
                                ),
                            );
                        }
                        menu
                    });

                // On Steam games, offer a 1-click Copy for Steam button
                // combining this game's controller profile with its HUD snippet.
                let steam_copy_btn = match &self.target {
                    super::FormTarget::Game(id) if id.runner == Runner::Steam => {
                        let resolved_profile = controller
                            .resolved_profile_id_for_override(
                                (!current.is_empty()).then_some(current.as_str()),
                            )
                            .map(str::to_owned);
                        resolved_profile.map(|profile_id| {
                            let paths = Paths::get();
                            let profile_file = paths.controller_profile_file(&profile_id);
                            let ctrl_prefix = steam_env_prefix_for_profile_file(&profile_file);
                            let app = models(cx).settings.read(cx).app.clone();
                            let game_settings = backend(cx).settings.game(id);
                            let hud_backend = HudBackend::current();
                            let hud_snippet = if hud_backend.is_supported() {
                                let resolved_hud = resolve_effective_hud(
                                    &app.hud,
                                    &game_settings.game_hud,
                                    game_settings.show_mangohud,
                                    game_settings.show_fps,
                                    hud_backend,
                                );
                                let conf_name = if game_settings.game_hud.mode
                                    == irori_core::GameHudMode::Custom
                                {
                                    format!("{}_{}", id.runner.id(), id.app_name)
                                } else {
                                    "global".to_owned()
                                };
                                let has_mangohud_bin =
                                    irori_runtime::hud::hardware_linux::cached_linux_hud_env_effective()
                                        .is_some_and(|e| e.mangohud_bin_path.is_some());
                                steam_launch_snippet(
                                    hud_backend,
                                    &resolved_hud,
                                    &paths.mangohud_config_file(&conf_name),
                                    &paths.mangohud_presets_file(&conf_name),
                                    has_mangohud_bin,
                                )
                            } else {
                                None
                            };
                            let combined = combine_steam_launch_options(
                                Some(&ctrl_prefix),
                                hud_snippet.as_deref(),
                            )
                            .unwrap_or_else(|| format!("{ctrl_prefix} %command%"));
                            let copied_toast = t("settings.controller_map.games.steam_copied");
                            let tip: SharedString = combined.clone().into();
                            let ctrl_for_write = controller.clone();
                            Button::new("field-iroriControllerProfile-steam-copy")
                                .outline()
                                .small()
                                .icon(IconName::Copy)
                                .label(t("settings.controller_map.games.steam_copy"))
                                .tooltip(tip)
                                .on_click(move |_, window, cx| {
                                    let _ = ctrl_for_write
                                        .write_profile_file(&profile_id, &profile_file);
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        combined.clone(),
                                    ));
                                    window.push_notification(
                                        Notification::success(copied_toast.clone()),
                                        cx,
                                    );
                                })
                        })
                    }
                    _ => None,
                };

                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .child(dropdown)
                    .children(steam_copy_btn)
                    .into_any_element()
            }
        }
    }

    fn render_pairs(
        &self,
        spec: &'static FieldSpec,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let path = spec.path;
        let Some(editor) = self.pairs.get(path) else {
            return v_flex();
        };
        if let Some(text) = &editor.text {
            return self.render_env_text(path, text, editor.error.clone(), cx);
        }
        let rows = self.rows(path);
        let sep = match editor.kind {
            CustomKind::EnvVars | CustomKind::DllOverrides => "=",
            _ => " ",
        };
        let theme = cx.theme();
        let (border, muted_fg, danger) = (theme.border, theme.muted_foreground, theme.danger);
        let list = panel(cx).when(rows.is_empty(), |p| {
            p.child(
                div()
                    .p_3()
                    .text_sm()
                    .text_color(muted_fg)
                    .child(t("settings.pairs.empty")),
            )
        });
        let list = rows
            .into_iter()
            .enumerate()
            .fold(list, |list, (ix, (a, b))| {
                let editing = editor.editing == Some(ix);
                list.child(
                    h_flex()
                        .id(ElementId::Name(format!("{path}-row-{ix}").into()))
                        .gap_2()
                        .px_3()
                        .py_1()
                        .when(ix > 0, |r| r.border_t_1().border_color(border))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .font_family(cx.theme().mono_font_family.clone())
                                .when(editing, |d| d.text_color(muted_fg))
                                .child(format!("{a}{sep}{b}")),
                        )
                        .child(
                            Button::new(ElementId::Name(format!("{path}-edit-{ix}").into()))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Pencil)
                                .tooltip(t("settings.common.edit"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.edit_row(path, ix, window, cx)
                                })),
                        )
                        .child(
                            Button::new(ElementId::Name(format!("{path}-remove-{ix}").into()))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Trash)
                                .tooltip(t("settings.common.remove"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.remove_row(path, ix, window, cx)
                                })),
                        ),
                )
            });
        let editing = editor.editing.is_some();
        let add = h_flex()
            .gap_2()
            .child(
                Input::new(&editor.first)
                    .id(ElementId::Name(format!("{path}-first").into()))
                    .flex_1(),
            )
            .child(
                Input::new(&editor.second)
                    .id(ElementId::Name(format!("{path}-second").into()))
                    .flex_1(),
            )
            .child(
                Button::new(ElementId::Name(format!("{path}-add").into()))
                    .icon(if editing {
                        IconName::Check
                    } else {
                        IconName::Plus
                    })
                    .label(if editing {
                        t("settings.common.save")
                    } else {
                        t("settings.common.add")
                    })
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.commit_pair(path, window, cx)),
                    ),
            )
            .when(editing, |r| {
                r.child(
                    Button::new(ElementId::Name(format!("{path}-cancel").into()))
                        .ghost()
                        .label(t("settings.common.cancel"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.cancel_edit(path, window, cx)
                        })),
                )
            })
            .when(editor.kind == CustomKind::EnvVars && !editing, |r| {
                r.child(
                    Button::new(ElementId::Name(format!("{path}-as-text").into()))
                        .ghost()
                        .icon(IconName::Pencil)
                        .label(t("settings.env_text.open"))
                        .tooltip(t("settings.env_text.open_tooltip"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_env_text(path, window, cx)
                        })),
                )
            });
        let hint = (editor.kind == CustomKind::Wrappers)
            .then(|| muted(t("settings.pairs.wrapper_hint"), cx).text_xs());
        v_flex()
            .gap_2()
            .w_full()
            .child(list)
            .child(add)
            .children(hint)
            .when_some(editor.error.clone(), |v, e| {
                v.child(div().text_xs().text_color(danger).child(e))
            })
    }

    /// The environment variables as text, with Apply and Cancel.
    fn render_env_text(
        &self,
        path: &'static str,
        text: &Entity<TextareaState>,
        error: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let danger = cx.theme().danger;
        v_flex()
            .gap_2()
            .w_full()
            .child(
                Textarea::new(text)
                    .aria_label(t("settings.field.environment_options.label"))
                    .font_family(cx.theme().mono_font_family.clone()),
            )
            .child(muted(t("settings.env_text.hint"), cx).text_xs())
            .when_some(error, |v, e| {
                v.child(div().text_xs().text_color(danger).child(e))
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new(ElementId::Name(format!("{path}-text-apply").into()))
                            .primary()
                            .icon(IconName::Check)
                            .label(t("settings.env_text.apply"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_env_text(path, window, cx)
                            })),
                    )
                    .child(
                        Button::new(ElementId::Name(format!("{path}-text-cancel").into()))
                            .ghost()
                            .label(t("settings.common.cancel"))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.close_env_text(path, cx)),
                            ),
                    ),
            )
    }

    fn render_group_panel(
        &self,
        fields: &[&'static FieldSpec],
        layout: GroupLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Div> {
        let first_spec = *fields.first()?;
        let border = cx.theme().border;
        let desc = crate::layout::group_description_key(first_spec.group).map(t);
        let header = group_header(first_spec.group_text(), desc, layout.first_tight, cx);

        let mut rendered_rows: Vec<AnyElement> = Vec::with_capacity(fields.len());
        let mut i = 0;
        while i < fields.len() {
            let spec = fields[i];
            let row_content = if layout.compact_rows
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

        Some(v_flex().w_full().min_w_0().child(header).child(card))
    }

    fn render_controller_responsive(
        &self,
        fields: &[&'static FieldSpec],
        compact_rows: bool,
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Div> {
        let content_rem = (f32::from(window.viewport_size().width) / f32::from(window.rem_size())
            - 18.0)
            .max(0.0);
        if content_rem < 54.0 {
            return None;
        }
        let mut controller_group: Vec<&'static FieldSpec> = Vec::new();
        let mut buttons_group: Vec<&'static FieldSpec> = Vec::new();
        let mut other_group: Vec<&'static FieldSpec> = Vec::new();
        for &spec in fields {
            match spec.group {
                "settings.group.controller" => controller_group.push(spec),
                "settings.group.controller_test" => buttons_group.push(spec),
                _ => other_group.push(spec),
            }
        }
        if buttons_group.is_empty() || !other_group.is_empty() {
            return None;
        }

        if content_rem >= 76.0 {
            // 16:9 Full & Ultrawide: primary button mapper & tester on the left,
            // compact connected controllers list in a right rail.
            let rail_w = if content_rem >= 102.0 { 26.0 } else { 23.5 };
            let left = self.render_group_panel(
                &buttons_group,
                GroupLayout {
                    compact_rows,
                    narrow_rail: false,
                    side_by_side: false,
                    first_tight,
                },
                window,
                cx,
            );
            let right_top = self.render_group_panel(
                &controller_group,
                GroupLayout {
                    compact_rows,
                    narrow_rail: true,
                    side_by_side: false,
                    first_tight,
                },
                window,
                cx,
            );
            return Some(
                h_flex()
                    .w_full()
                    .gap_5()
                    .items_start()
                    .children(left.map(|el| div().flex_1().min_w_0().child(el)))
                    .child(v_flex().w(rems(rail_w)).flex_shrink_0().children(right_top)),
            );
        }

        // 16:9 Notebook / medium window (54..76rem): compact Controller row on top,
        // full-width Button Map & Tester below.
        let top = self.render_group_panel(
            &controller_group,
            GroupLayout {
                compact_rows,
                narrow_rail: false,
                side_by_side: true,
                first_tight,
            },
            window,
            cx,
        );
        let middle = self.render_group_panel(
            &buttons_group,
            GroupLayout {
                compact_rows,
                narrow_rail: false,
                side_by_side: false,
                first_tight: false,
            },
            window,
            cx,
        );
        Some(v_flex().w_full().children(top).children(middle))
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
        if !multi_section
            && fields.iter().any(|f| f.path == "panel.controller-test")
            && let Some(layout) =
                self.render_controller_responsive(fields, compact_rows, first_tight, window, cx)
        {
            return layout;
        }
        let border = cx.theme().border;
        let mut body = v_flex().w_full();
        // Rows of the current group, gathered into one panel.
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
            if !multi_section
                && matches!(
                    spec.kind,
                    FieldKind::Panel(PanelKind::ButtonMap | PanelKind::GameRemaps)
                )
            {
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
                body = body.child(section_heading(spec.group_text()));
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
            let row_content = if matches!(
                spec.kind,
                FieldKind::Panel(PanelKind::LibraryLookShortcut | PanelKind::Replay)
            ) {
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
                .when(!first, |d| d.border_t_1().border_color(border))
                .child(row_content);
            rows = Some(rows.unwrap_or_else(|| group_panel(cx)).child(row));
        }
        body.children(rows)
    }
}
