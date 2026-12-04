//! Rendering for custom settings form fields.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonGroup, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::Select;
use gpui_kit::component::slider::Slider;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Window, div,
};
use irori_core::controller_prefs::{DEFAULT_GAME_PROFILE_ID, GAME_PROFILE_OFF};
use irori_core::settings::UiPrefs;
use irori_core::{HostPlatform, Runner, TrayIconMode};
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, models};
use serde_json::Value;

use crate::registry::{ChoiceValue, CustomKind, FieldSpec};
use crate::widgets::{RowState, SegmentedOption, capsule_choice};

use super::SettingsForm;

impl SettingsForm {
    pub(super) fn render_custom(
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
            CustomKind::ToolVersion(_) | CustomKind::DxmtVersion => match self.choices.get(path) {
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
            CustomKind::ThemeName
            | CustomKind::AccentColor
            | CustomKind::FontFamily
            | CustomKind::PrefixProfile => match self.panels.get(path) {
                Some(view) => view.clone().into_any_element(),
                None => div().into_any_element(),
            },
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
                        tooltip: None,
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

                // On Steam games, offer a 1-click Copy for Steam button using
                // the single canonical composer (Controller + HUD + Frame Gen + vkBasalt + Args).
                let steam_copy_btn = match &self.target {
                    super::FormTarget::Game(id) if id.runner == Runner::Steam => {
                        let scope = irori_services::steam_launch_compose::SteamLaunchScope::PerGame(
                            id.clone(),
                        );
                        let comp = crate::steam_launch_bar::compose_for_ui(&scope, &[], cx);
                        comp.command.clone().map(|combined| {
                            let copied_toast = t("settings.controller_map.games.steam_copied");
                            let tip: SharedString = combined.clone().into();
                            let comp_click = comp.clone();
                            let scope_click = scope.clone();
                            Button::new("field-iroriControllerProfile-steam-copy")
                                .outline()
                                .small()
                                .rounded(crate::widgets::CAPSULE_RADIUS)
                                .icon(IconName::Copy)
                                .label(t("settings.controller_map.games.steam_copy"))
                                .tooltip(tip)
                                .on_click(move |_, window, cx| {
                                    crate::steam_launch_bar::flush_sidecars(
                                        &comp_click,
                                        &scope_click,
                                        cx,
                                    );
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

    /// 1-click chips for local proxy DLLs detected inside the game folder,
    /// allowing users to pin `<dll>=n,b` into `iroriDllOverrides` without typing.
    pub(super) fn render_detected_proxy_dlls(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dlls = self
            .detected_proxy_dlls
            .as_ref()
            .filter(|d| !d.is_empty())?;
        let existing: std::collections::HashSet<String> = self
            .rows("iroriDllOverrides")
            .into_iter()
            .map(|(k, _)| k.to_ascii_lowercase())
            .collect();
        let muted_fg = cx.theme().muted_foreground;
        Some(
            v_flex()
                .w_full()
                .gap_1p5()
                .pt_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(muted_fg)
                        .child(t("settings.dll_overrides.detected_label")),
                )
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .gap_1p5()
                        .children(dlls.iter().map(|dll| {
                            let lower = dll.to_ascii_lowercase();
                            let added = existing.contains(&lower);
                            let dll_click = dll.clone();
                            let label: SharedString = format!("{dll}=n,b").into();
                            let btn = Button::new(ElementId::Name(
                                format!("detected-proxy-dll-{lower}").into(),
                            ))
                            .xsmall()
                            .rounded(crate::widgets::CAPSULE_RADIUS)
                            .icon(if added {
                                IconName::Check
                            } else {
                                IconName::Plus
                            })
                            .label(label)
                            .disabled(added)
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.add_detected_proxy_dll(&dll_click, window, cx);
                                },
                            ));
                            if added {
                                btn.ghost().into_any_element()
                            } else {
                                btn.outline().into_any_element()
                            }
                        })),
                )
                .into_any_element(),
        )
    }

    fn add_detected_proxy_dll(&mut self, dll: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut rows = self
            .value("iroriDllOverrides")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if rows.iter().any(|r| {
            r.get("dll")
                .and_then(Value::as_str)
                .is_some_and(|d| d.eq_ignore_ascii_case(dll))
        }) {
            return;
        }
        rows.push(serde_json::json!({ "dll": dll, "mode": "n,b" }));
        self.write("iroriDllOverrides", Value::Array(rows), window, cx);
    }
}
