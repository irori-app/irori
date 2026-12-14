//! Individual control renderers for [`SettingsForm`] (`Toggle`, `Text`,
//! `Choice`, `Custom`, `Panel`, `Action`).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, Window, div, rems,
};
use irori_ui::backend;
use irori_ui::i18n::t;
use serde_json::Value;

use crate::registry::{ActionKind, CustomKind, FieldKind, FieldSpec, TextKind};
use crate::widgets::{
    CAPSULE_RADIUS, RowState, SegmentedOption, capsule_choice, capsule_input_shell,
    neutral_pill_tag, segmented_choice, semantic_pill_tag,
};

use super::SettingsForm;

impl SettingsForm {
    pub(super) fn render_control(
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
                if path == "checkForUpdatesOnStartup"
                    && let Some(row) = row
                {
                    row.help_link = Some(
                        Button::new("updates-open-about")
                            .debug_selector(|| "updates-open-about".into())
                            .ghost()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::ExternalLink)
                            .label(t("settings.updates.app_updates_about"))
                            .on_click(|_, _, cx| {
                                irori_ui::navigate(irori_ui::Route::Settings("about".into()), cx);
                            })
                            .into_any_element(),
                    );
                } else if path == "useGameMode"
                    && checked
                    && self.gamemode_available == Some(false)
                    && let Some(row) = row
                {
                    let warning = cx.theme().warning;
                    row.status = Some(
                        semantic_pill_tag(t("settings.field.use_game_mode.skipped"), warning, cx)
                            .into_any_element(),
                    );
                }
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
                                .rounded(CAPSULE_RADIUS)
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
                                .rounded(CAPSULE_RADIUS)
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
                    let has_typed = !state.read(cx).value().trim().is_empty();
                    if let Some(row) = row {
                        row.stacked = true;
                        row.status = Some(
                            if has_key {
                                semantic_pill_tag(
                                    t("settings.steamgriddb.configured"),
                                    cx.theme().success,
                                    cx,
                                )
                            } else {
                                neutral_pill_tag(t("settings.steamgriddb.not_set"), cx)
                            }
                            .into_any_element(),
                        );
                    }
                    let input = capsule_input_shell(cx)
                        .flex_1()
                        .min_w(rems(15.))
                        .max_w(rems(24.))
                        .child(
                            Input::new(state)
                                .id(id("field"))
                                .appearance(false)
                                .aria_label(label)
                                .disabled(disabled)
                                .mask_toggle()
                                .w_full(),
                        );
                    return h_flex()
                        .w_full()
                        .flex_wrap()
                        .gap_2()
                        .items_center()
                        .child(input)
                        .child(
                            Button::new("steamgriddb-save")
                                .primary()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::Check)
                                .label(t("settings.steamgriddb.save"))
                                .disabled(disabled || !has_typed)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.commit_text(path, window, cx);
                                })),
                        )
                        .child(
                            Button::new("steamgriddb-api-key-link")
                                .ghost()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::ExternalLink)
                                .label(t("settings.steamgriddb.get_key"))
                                .on_click(|_, _, cx| {
                                    cx.open_url(
                                        "https://www.steamgriddb.com/profile/preferences/api",
                                    )
                                }),
                        )
                        .when(has_key, |r| {
                            r.child(
                                Button::new("steamgriddb-clear")
                                    .ghost()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .label(t("settings.steamgriddb.clear"))
                                    .disabled(disabled)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.write(path, Value::String(String::new()), window, cx);
                                    })),
                            )
                        })
                        .into_any_element();
                }
                if path == "githubApiToken" {
                    return self.render_github_token_control(state, row, label, disabled, cx);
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
                        .rounded(CAPSULE_RADIUS)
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
                        .rounded(CAPSULE_RADIUS)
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
                let executables = (path == "targetExe")
                    .then(|| self.executable_menu(disabled, cx))
                    .flatten();
                let mut suffix_controls: Vec<AnyElement> = Vec::new();
                if let Some(menu) = prefixes {
                    suffix_controls.push(menu.into_any_element());
                }
                if let Some(menu) = executables {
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
                let full_path = matches!(
                    path,
                    "winePrefix" | "beforeLaunchScriptPath" | "afterLaunchScriptPath"
                ) || (path == "language" && compact_pair);
                capsule_input_shell(cx)
                    .when(full_path, |d| d.w_full())
                    .when(!full_path && wide && !compact_pair, |d| d.w_80())
                    .when(!full_path && wide && compact_pair, |d| d.w_48())
                    .when(!wide && !compact_pair, |d| d.w_24())
                    .when(!wide && compact_pair, |d| d.w_20())
                    .child(
                        Input::new(state)
                            .id(id("field"))
                            .appearance(false)
                            .aria_label(label)
                            .disabled(disabled)
                            .when(kind == TextKind::Secret, Input::mask_toggle)
                            .when_some(picker, |i, p| i.suffix(p)),
                    )
                    .into_any_element()
            }
            FieldKind::Choice(options) if crate::layout::is_segmented_choice(spec.path) => {
                let current = self.value(spec.path).cloned().unwrap_or(Value::Null);
                let items = options.iter().map(|opt| {
                    let key = opt.value.key();
                    let seg_id = format!("seg-{path}-{key}");
                    let json = opt.value.to_json();
                    let (label, tooltip) = if path == "iroriLudusaviInterval" {
                        let short = match key.as_ref() {
                            "0" => t("settings.option.ludusavi_interval_short.0"),
                            "15" => t("settings.option.ludusavi_interval_short.15"),
                            "30" => t("settings.option.ludusavi_interval_short.30"),
                            "60" => t("settings.option.ludusavi_interval_short.60"),
                            "120" => t("settings.option.ludusavi_interval_short.120"),
                            _ => opt.label.text(),
                        };
                        (short, Some(opt.label.text()))
                    } else {
                        (opt.label.text(), None)
                    };
                    SegmentedOption {
                        id: ElementId::Name(seg_id.clone().into()),
                        debug_id: seg_id,
                        label,
                        tooltip,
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
                    if let Some(row) = row {
                        row.stacked = true;
                    }
                    let current = self.value(path).cloned().unwrap_or(Value::Null);
                    let items = options.iter().enumerate().map(|(ix, opt)| {
                        let val = opt.value;
                        let chip_id = format!("art-cache-{ix}");
                        SegmentedOption {
                            id: ElementId::Name(chip_id.clone().into()),
                            debug_id: chip_id,
                            label: opt.label.text(),
                            tooltip: None,
                            selected: opt.value.matches(&current),
                            on_click: Box::new(cx.listener(move |this, _, window, cx| {
                                this.write(path, val.to_json(), window, cx);
                            })),
                        }
                    });
                    return h_flex()
                        .w_full()
                        .min_w_0()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(capsule_choice(items, disabled, cx))
                        .child(
                            Button::new("advanced-open-storage")
                                .debug_selector(|| "advanced-open-storage".into())
                                .outline()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::HardDrive)
                                .label(t("settings.advanced.manage_in_storage"))
                                .on_click(|_, _, cx| {
                                    irori_ui::navigate(
                                        irori_ui::Route::Settings("storage-caches".into()),
                                        cx,
                                    );
                                }),
                        )
                        .into_any_element();
                }
                match self.choices.get(spec.path) {
                    Some(state) => capsule_input_shell(cx)
                        .when(compact_pair, |d| d.w_40())
                        .when(!compact_pair, |d| d.w_64())
                        .child(
                            Select::new(state)
                                .id(id("field"))
                                .appearance(false)
                                .accessibility_label(label)
                                .disabled(disabled),
                        )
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
                        | CustomKind::PrefixProfile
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
                let (key, danger) = match action {
                    ActionKind::ResetSettings => ("settings.action.reset_settings", true),
                    ActionKind::OpenWindowsFiles => ("settings.action.use_irori", false),
                };
                Button::new(id("action"))
                    .rounded(CAPSULE_RADIUS)
                    .when(danger, |b| b.danger().icon(IconName::RotateCcw))
                    .label(t(key))
                    .loading(self.busy.contains(&action))
                    .disabled(self.busy.contains(&action))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.run_action(action, window, cx)),
                    )
                    .into_any_element()
            }
        }
    }
}
