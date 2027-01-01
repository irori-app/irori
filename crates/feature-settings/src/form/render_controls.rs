//! Individual control renderers for [`SettingsForm`] (`Toggle`, `Text`,
//! `Choice`, `Custom`, `Panel`, `Action`).

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Size, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement, ParentElement as _, SharedString, Styled as _,
    Window, div, rems,
};
use irori_ui::backend;
use irori_ui::components::CapsuleBtnVariant;
use irori_ui::i18n::t;
use serde_json::Value;

use crate::registry::{ActionKind, FieldKind, FieldSpec, TextKind};
use crate::widgets::{
    RowState, SegmentedOption, capsule_choice, capsule_input_shell, neutral_pill_tag,
    segmented_choice, semantic_pill_tag,
};

use super::SettingsForm;
use super::render::capsule_btn;

pub(super) fn full_width_text(path: &str) -> bool {
    matches!(
        path,
        "iroriUi.libraryBackgroundPicture"
            | "winePrefix"
            | "beforeLaunchScriptPath"
            | "afterLaunchScriptPath"
            | "launcherArgs"
            | "language"
            | "targetExe"
            | "iroriWorkingDir"
            | "iroriWebDownloads.defaultFolder"
            | "iroriWebDownloads.aria2Path"
            | "iroriSunshine.address"
            | "discordClientId"
            | "iroriSessionTrackProcess"
            | "iroriSessionTrackFolder"
    )
}

fn is_stacked_custom_kind(kind: crate::registry::CustomKind) -> bool {
    use crate::registry::CustomKind as K;
    matches!(
        kind,
        K::EnvVars
            | K::DllOverrides
            | K::Wrappers
            | K::GogSaves
            | K::ThemeName
            | K::AccentColor
            | K::DownloadSpeed
            | K::PrefixProfile
            | K::BigPictureLayout
            | K::BigPictureCoverShape
            | K::BigPictureTheme
            | K::BigPictureAccent
    )
}

impl SettingsForm {
    fn render_segmented_or_trigger(
        &self,
        spec: &'static FieldSpec,
        disabled: bool,
        row: Option<&mut RowState>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = spec.path;
        match spec.kind {
            FieldKind::Choice(options) if path == "iroriUi.sidebarGameArt" && !disabled => {
                use irori_ui::components::{CapsuleTab, CapsuleTabs, GameCover};
                let games = crate::appearance::AppearancePreview::games(cx);
                let sample = games
                    .iter()
                    .find(|g| g.art_icon.is_some() && g.cover_art().is_some())
                    .or(games.first());
                let current = self.value(path).unwrap_or(&Value::Null);
                let selected = options
                    .iter()
                    .position(|o| o.value.matches(current))
                    .unwrap_or_default();
                let items = options.iter().map(|opt| {
                    let preview = sample.map(|game| {
                        if opt.value == crate::registry::ChoiceValue::Str("icon") {
                            irori_ui_dialogs::library_icon::list_thumbnail(
                                game, 1.5, 2.1, window, cx,
                            )
                        } else {
                            GameCover::new(game.clone())
                                .width(rems(1.0))
                                .into_any_element()
                        }
                    });
                    CapsuleTab::new(opt.label.text()).opt_suffix(preview)
                });
                CapsuleTabs::new("sidebar-game-art")
                    .children(items)
                    .selected_index(selected)
                    .on_click(cx.listener(move |this, ix: &usize, window, cx| {
                        if let Some(opt) = options.get(*ix) {
                            this.write(path, opt.value.to_json(), window, cx)
                        }
                    }))
                    .into_any_element()
            }
            FieldKind::Choice(_)
                if matches!(
                    path,
                    "iroriUi.bigPictureHoldButton" | "iroriOverlay.toggleTrigger"
                ) =>
            {
                use irori_ui::gamepad::{ControllerKind, bindings::ButtonMap};
                use irori_ui_dialogs::controller_ui::overlay_shortcuts::{
                    open_big_picture_description, render_open_big_picture_dropdown,
                };
                let prefs = backend(cx).settings.app();
                let actual = irori_ui_dialogs::controller_ui::active_controller(cx)
                    .map(|pad| pad.kind)
                    .unwrap_or(ControllerKind::Xbox);
                let shown = ButtonMap::from_prefs(&prefs.controller).display_kind(actual);
                if path == "iroriOverlay.toggleTrigger" {
                    use irori_ui_dialogs::controller_ui::overlay_shortcuts::{
                        overlay_trigger_description, render_overlay_trigger_dropdown,
                    };
                    let in_steam = irori_core::platform::in_steam_game_mode();
                    if let Some(row) = row {
                        row.help = overlay_trigger_description(&prefs.overlay, shown, in_steam);
                    }
                    return render_overlay_trigger_dropdown(&prefs.overlay, shown, in_steam, cx);
                }
                let button = prefs.ui.big_picture_hold_button;
                if let Some(row) = row {
                    row.help = open_big_picture_description(button, shown);
                    row.tooltip = None;
                }
                render_open_big_picture_dropdown(button, shown, cx)
            }
            FieldKind::Choice(options) if path == "iroriUi.bigPictureScale" => {
                if let Some(row) = row {
                    row.stacked = true;
                }
                let prefs = &backend(cx).settings.app().ui;
                let auto = prefs.big_picture_scale_auto;
                let scale = prefs.big_picture_scale;
                let mut items = vec![SegmentedOption {
                    id: "scale-auto".into(),
                    debug_id: "scale-auto".into(),
                    label: t("settings.option.focus_columns.auto"),
                    tooltip: None,
                    selected: auto,
                    on_click: Box::new(
                        cx.listener(move |this, _, window, cx| this.reset_field(path, window, cx)),
                    ),
                }];
                for opt in options {
                    let value = opt.value.to_json();
                    let id = format!("screen-scale-{}", opt.value.key());
                    items.push(SegmentedOption {
                        id: ElementId::Name(id.clone().into()),
                        debug_id: id,
                        label: opt.label.text(),
                        tooltip: None,
                        selected: !auto && value == scale,
                        on_click: Box::new(cx.listener(move |this, _, window, cx| {
                            this.write(path, value.clone(), window, cx)
                        })),
                    });
                }
                segmented_choice(items, disabled, cx)
            }
            FieldKind::Choice(options) => {
                let current = self.value(path).cloned().unwrap_or(Value::Null);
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
            _ => unreachable!("expected a choice field"),
        }
    }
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
                let checked = if path == "iroriUi.reduceMotion" {
                    self.bool_value("iroriUi.reduceMotion") || self.bool_value("disableAnimations")
                } else {
                    self.bool_value(path)
                } ^ inverted;
                if path == "checkForUpdatesOnStartup"
                    && let Some(row) = row
                {
                    let mut btn = capsule_btn(
                        "updates-open-about",
                        CapsuleBtnVariant::Ghost,
                        Size::XSmall,
                        Some(IconName::ExternalLink),
                        Some(t("settings.updates.app_updates_about")),
                        Box::new(|_, _, cx| {
                            irori_ui::navigate(irori_ui::Route::Settings("about".into()), cx);
                        }),
                    );
                    btn.debug_id = Some(SharedString::new_static("updates-open-about"));
                    row.help_link = Some(btn.into_any_element());
                } else if path == "useGameMode"
                    && checked
                    && self.gamemode_available == Some(false)
                    && let Some(row) = row
                {
                    row.status = Some(
                        semantic_pill_tag(
                            t("settings.field.use_game_mode.skipped"),
                            cx.theme().warning,
                            cx,
                        )
                        .into_any_element(),
                    );
                }
                let toggle = Switch::new(id("field"))
                    .checked(checked)
                    .disabled(disabled)
                    .accessibility_label(label)
                    .on_change(cx.listener(move |this, on: &bool, window, cx| {
                        this.toggle_preference(path, *on ^ inverted, window, cx)
                    }));
                if !disabled && self.prefs_scroll.focus_requested.get() == Some(path) {
                    self.focus_search_control(path, div().child(toggle), window, cx)
                        .into_any_element()
                } else {
                    toggle.into_any_element()
                }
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
                    let step =
                        |part: &str, icon: IconName, a11y: &'static str, next: u32, dis: bool| {
                            let mut b = capsule_btn(
                                id(part),
                                CapsuleBtnVariant::Outline,
                                Size::Small,
                                Some(icon),
                                None,
                                Box::new(cx.listener(move |this, _, window, cx| {
                                    this.write(path, Value::from(next), window, cx);
                                })),
                            );
                            b.a11y_label = Some(t(a11y));
                            b.disabled = disabled || dis;
                            b
                        };
                    return h_flex()
                        .gap_1()
                        .items_center()
                        .child(step(
                            "dec",
                            IconName::Minus,
                            "settings.stepper.decrease",
                            current.saturating_sub(1).max(min),
                            current <= min,
                        ))
                        .child(
                            div()
                                .w_10()
                                .text_center()
                                .text_sm()
                                .font_medium()
                                .child(current.to_string()),
                        )
                        .child(step(
                            "inc",
                            IconName::Plus,
                            "settings.stepper.increase",
                            current.saturating_add(1).min(max),
                            current >= max,
                        ))
                        .into_any_element();
                }
                let Some(state) = self.texts.get(path) else {
                    return div().into_any_element();
                };
                if path == "steamGridDbApiKey" {
                    let has_key = backend(cx).metadata.steamgrid_key_saved_cached();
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
                    let mut save_btn = capsule_btn(
                        "steamgriddb-save",
                        CapsuleBtnVariant::Primary,
                        Size::Small,
                        Some(IconName::Check),
                        Some(t("settings.steamgriddb.save")),
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.commit_text(path, window, cx);
                        })),
                    );
                    save_btn.disabled = disabled || !has_typed;
                    let clear_btn = has_key.then(|| {
                        let mut b = capsule_btn(
                            "steamgriddb-clear",
                            CapsuleBtnVariant::Ghost,
                            Size::Small,
                            None,
                            Some(t("settings.steamgriddb.clear")),
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.write(path, Value::String(String::new()), window, cx);
                            })),
                        );
                        b.disabled = disabled;
                        b
                    });
                    return h_flex()
                        .w_full()
                        .flex_wrap()
                        .gap_2()
                        .items_center()
                        .child(
                            capsule_input_shell(cx)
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
                                ),
                        )
                        .child(save_btn)
                        .child(capsule_btn(
                            "steamgriddb-api-key-link",
                            CapsuleBtnVariant::Ghost,
                            Size::Small,
                            Some(IconName::ExternalLink),
                            Some(t("settings.steamgriddb.get_key")),
                            Box::new(|_, _, cx| {
                                cx.open_url("https://www.steamgriddb.com/profile/preferences/api");
                            }),
                        ))
                        .children(clear_btn)
                        .into_any_element();
                }
                if path == "githubApiToken" {
                    return self.render_github_token_control(state, row, label, disabled, cx);
                }
                let mut suffix_controls: Vec<AnyElement> = Vec::new();
                if path == "winePrefix"
                    && let Some(menu) = self.prefix_menu(disabled, cx)
                {
                    suffix_controls.push(menu.into_any_element());
                }
                if path == "targetExe"
                    && let Some(menu) = self.executable_menu(disabled, cx)
                {
                    suffix_controls.push(menu.into_any_element());
                }
                if kind == TextKind::Directory {
                    let raw = self.string_value(path);
                    let mut open = capsule_btn(
                        id("open-dir"),
                        CapsuleBtnVariant::Ghost,
                        Size::XSmall,
                        Some(IconName::ExternalLink),
                        None,
                        Box::new(move |_, window, cx| {
                            super::open_existing_directory(&raw, window, cx);
                        }),
                    );
                    open.debug_id = Some(format!("open-dir-{path}").into());
                    open.a11y_label = Some(t("settings.action.open_folder"));
                    open.tooltip = Some(t("settings.action.open_folder"));
                    open.disabled = disabled || self.string_value(path).is_empty();
                    suffix_controls.push(open.into_any_element());
                }
                if matches!(kind, TextKind::Directory | TextKind::File) {
                    let is_dir = kind == TextKind::Directory;
                    let mut pick = capsule_btn(
                        id("pick"),
                        CapsuleBtnVariant::Ghost,
                        Size::XSmall,
                        Some(IconName::FolderOpen),
                        None,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.pick_path(path, is_dir, window, cx)
                        })),
                    );
                    pick.tooltip = Some(t(if is_dir {
                        "settings.picker.choose_folder"
                    } else {
                        "settings.picker.choose_file"
                    }));
                    pick.disabled = disabled;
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
                let full_path = full_width_text(path);
                capsule_input_shell(cx)
                    .when(full_path, |d| d.w_full())
                    .when(!full_path && wide && !compact_pair, |d| d.w_80())
                    .when(!full_path && wide && compact_pair, |d| d.w_48())
                    .when(!full_path && !wide && !compact_pair, |d| d.w_24())
                    .when(!full_path && !wide && compact_pair, |d| d.w_20())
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
            FieldKind::Choice(_)
                if matches!(
                    path,
                    "iroriUi.bigPictureHoldButton"
                        | "iroriOverlay.toggleTrigger"
                        | "iroriUi.bigPictureScale"
                ) || crate::layout::is_segmented_choice(path) =>
            {
                self.render_segmented_or_trigger(spec, disabled, row, window, cx)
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
                    let mut storage_btn = capsule_btn(
                        "advanced-open-storage",
                        CapsuleBtnVariant::Outline,
                        Size::Small,
                        Some(IconName::HardDrive),
                        Some(t("settings.advanced.manage_in_storage")),
                        Box::new(|_, _, cx| {
                            irori_ui::navigate(
                                irori_ui::Route::Settings("storage-caches".into()),
                                cx,
                            );
                        }),
                    );
                    storage_btn.debug_id = Some(SharedString::new_static("advanced-open-storage"));
                    return h_flex()
                        .w_full()
                        .min_w_0()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(capsule_choice(items, disabled, cx))
                        .child(storage_btn)
                        .into_any_element();
                }
                match self.choices.get(path) {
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
                if is_stacked_custom_kind(kind) {
                    row.stacked = true;
                }
                self.render_custom(spec, kind, row, window, cx)
            }
            FieldKind::Panel(_) => {
                if let Some(row) = row {
                    row.stacked = true;
                }
                self.panels.get(path).map_or_else(
                    || div().into_any_element(),
                    |v| v.clone().into_any_element(),
                )
            }
            FieldKind::Action(action) => {
                let (key, danger) = match action {
                    ActionKind::ResetSettings => ("settings.action.reset_settings", true),
                    ActionKind::OpenWindowsFiles => ("settings.action.use_irori", false),
                };
                let mut btn = capsule_btn(
                    id("action"),
                    if danger {
                        CapsuleBtnVariant::Danger
                    } else {
                        CapsuleBtnVariant::Outline
                    },
                    Size::Medium,
                    danger.then_some(IconName::RotateCcw),
                    Some(t(key)),
                    Box::new(
                        cx.listener(move |this, _, window, cx| this.run_action(action, window, cx)),
                    ),
                );
                let busy = self.busy.contains(&action);
                btn.loading = busy;
                btn.disabled = busy;
                btn.into_any_element()
            }
        }
    }
}
