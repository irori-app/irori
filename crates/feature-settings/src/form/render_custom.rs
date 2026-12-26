//! Rendering for custom settings form fields.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::select::Select;
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, Size, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_core::controller_prefs::{DEFAULT_GAME_PROFILE_ID, GAME_PROFILE_OFF};
use irori_core::settings::UiPrefs;
use irori_core::{HostPlatform, TrayIconMode};
use irori_ui::components::CapsuleBtnVariant;
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, models};
use serde_json::Value;

use crate::registry::{ChoiceValue, CustomKind, FieldSpec};
use crate::widgets::{
    CAPSULE_RADIUS, RowState, SegmentedOption, capsule_choice, capsule_input_shell,
};

use super::SettingsForm;
use super::render::capsule_btn;

impl SettingsForm {
    fn render_slider(
        &self,
        spec: &'static FieldSpec,
        kind: CustomKind,
        row: &RowState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = spec.path;
        let Some(state) = self.sliders.get(path) else {
            return div().into_any_element();
        };
        let v = state.read(cx).value().start();
        let label = match kind {
            CustomKind::FontSize => format!("{:.0}%", v / 16. * 100.),
            _ => format!("{v:.0}%"),
        };
        let defaults = UiPrefs::default();
        let ambient = irori_core::settings::AmbientMediaPrefs::default();
        let reset_value = match path {
            "iroriUi.fontSize" => defaults.font_size,
            "iroriUi.libraryBackgroundStrength" => defaults.library_background_strength as f32,
            "iroriAmbientMedia.previewVolume" => ambient.preview_volume as f32,
            "iroriAmbientMedia.musicVolume" => ambient.music_volume as f32,
            _ => defaults.library_background_dim as f32,
        };
        let mut reset_btn = capsule_btn(
            ElementId::Name(format!("default-{path}").into()),
            CapsuleBtnVariant::Ghost,
            Size::XSmall,
            Some(IconName::RotateCcw),
            None,
            Box::new(cx.listener(move |this, _, window, cx| {
                if let Some(s) = this.sliders.get(path) {
                    s.update(cx, |s, cx| s.set_value(reset_value, window, cx));
                }
                this.slider_changed(path, reset_value, true, window, cx);
            })),
        );
        reset_btn.tooltip = Some(t("settings.field.default_size"));
        let inactive = path.starts_with("iroriAmbientMedia.") && row.disabled_reason.is_some();
        reset_btn.disabled = inactive || (v - reset_value).abs() < f32::EPSILON;
        h_flex()
            .gap_3()
            .w_80()
            .child(if inactive {
                Slider::new(state)
                    .disabled(true)
                    .accessibility_label(spec.label_text())
                    .flex_1()
                    .into_any_element()
            } else {
                self.keyboard_slider(spec, state, window, cx)
            })
            .child(
                div()
                    .w_16()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .text_sm()
                    .text_right()
                    .child(label),
            )
            .child(reset_btn)
            .into_any_element()
    }

    fn keyboard_slider(
        &self,
        spec: &'static FieldSpec,
        state: &gpui_kit::Entity<SliderState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use irori_ui::style::KeyboardFocusable as _;
        let path = spec.path;
        let focus = window
            .use_keyed_state(("slider-focus", state.entity_id()), cx, |_, cx| {
                cx.focus_handle()
            })
            .read(cx)
            .clone();
        h_flex()
            .id(("slider-keys", state.entity_id()))
            .track_focus(&focus)
            .keyboard_focusable(cx)
            .debug_selector(move || format!("slider-{path}"))
            .on_mouse_down(gpui_kit::MouseButton::Left, move |_, w, cx| {
                focus.focus(w, cx)
            })
            .capture_key_down(cx.listener(
                move |this, event: &gpui_kit::KeyDownEvent, window, cx| {
                    if event.keystroke.modifiers != Default::default() {
                        return;
                    }
                    let Some(slider) = this.sliders.get(path) else {
                        return;
                    };
                    let live = slider.read(cx);
                    let (min, max, step, current) = (
                        live.min_value(),
                        live.max_value(),
                        live.step_value(),
                        live.value().start(),
                    );
                    let next = match event.keystroke.key.as_str() {
                        "home" => min,
                        "end" => max,
                        "up" | "right" => (current + step).min(max),
                        "down" | "left" => (current - step).max(min),
                        _ => return,
                    };
                    cx.stop_propagation();
                    window.prevent_default();
                    slider.update(cx, |s, cx| s.set_value(next, window, cx));
                    this.slider_changed(path, next, true, window, cx);
                },
            ))
            .flex_1()
            .child(
                Slider::new(state)
                    .accessibility_label(spec.label_text())
                    .flex_1(),
            )
            .into_any_element()
    }

    pub(super) fn render_custom(
        &self,
        spec: &'static FieldSpec,
        kind: CustomKind,
        row: &mut RowState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = spec.path;
        match kind {
            CustomKind::WineVersion => {
                let Some(wine) = &self.wine else {
                    return div().into_any_element();
                };
                let bin = self
                    .value(path)
                    .and_then(|v| v.get("bin"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if wine.loading {
                    row.help = t("settings.wine.searching");
                } else if cfg!(target_os = "linux") {
                    row.help = t("settings.wine.latest_note");
                }
                if wine.builds.as_ref().is_some_and(|b| b.is_empty()) && bin.is_empty() {
                    let manager_label = t(if cfg!(target_os = "macos") {
                        "settings.page.wine_manager_macos"
                    } else {
                        "settings.page.wine_manager"
                    });
                    row.help = t_args("settings.wine.none_found", &[("manager", &manager_label)]);
                    return capsule_btn(
                        "open-wine-manager",
                        CapsuleBtnVariant::Outline,
                        Size::Medium,
                        None,
                        Some(manager_label),
                        Box::new(|_, _, cx| irori_ui::navigate(Route::WineManager, cx)),
                    )
                    .into_any_element();
                }
                if !bin.is_empty() {
                    if let Some(source) = wine.sources.get(bin) {
                        row.tag = Some(SharedString::new_static(source.label()));
                    }
                    row.tooltip = Some(match row.tooltip.take() {
                        Some((key, existing)) => (key, format!("{existing}\n{bin}").into()),
                        None => (SharedString::new_static(path), bin.to_string().into()),
                    });
                }
                row.stacked = true;
                if !bin.is_empty() && !wine.loading {
                    let name = self
                        .value(path)
                        .and_then(|v| v.get("name"))
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let automatic = name.to_ascii_lowercase().ends_with("-latest")
                        || bin
                            .split('/')
                            .any(|part| part.to_ascii_lowercase().ends_with("-latest"));
                    if automatic || name.chars().any(|c| c.is_ascii_digit()) {
                        let badge = t(if automatic {
                            "settings.controller_map.automatic"
                        } else {
                            "settings.controller_map.overview.fixed"
                        });
                        row.tag = Some(wine.sources.get(bin).map(|s| s.label()).map_or_else(
                            || badge.clone(),
                            |src| format!("{src} · {badge}").into(),
                        ));
                    }
                    if self.is_overridden(spec) && !self.defaults.wine_version.name.is_empty() {
                        row.help = format!(
                            "{}{}",
                            row.help,
                            format_args!(
                                " · {}",
                                t_args(
                                    "settings.game.changed.default_val",
                                    &[("value", &self.defaults.wine_version.name)]
                                )
                            )
                        )
                        .into();
                    }
                }
                let select = capsule_input_shell(cx)
                    .flex_1()
                    .min_w_0()
                    .h(rems(2.85))
                    .child(
                        Select::new(&wine.select)
                            .id("field-wineVersion")
                            .appearance(false)
                            .accessibility_label(spec.label_text())
                            .placeholder(t(if wine.loading {
                                "settings.common.loading"
                            } else {
                                "settings.wine.choose_build"
                            })),
                    );
                if matches!(self.target, super::FormTarget::Defaults)
                    && crate::view::SettingsSection::WineManager.supported_on_host()
                {
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .gap_2()
                        .items_center()
                        .child(select)
                        .child(capsule_btn(
                            "wine-version-manage",
                            CapsuleBtnVariant::Outline,
                            Size::Small,
                            None,
                            Some(t("settings.game_defaults.wine.manage")),
                            Box::new(|_, _, cx| irori_ui::navigate(Route::WineManager, cx)),
                        ))
                        .into_any_element()
                } else {
                    h_flex().w_full().child(select).into_any_element()
                }
            }
            CustomKind::ToolVersion(_) | CustomKind::DxmtVersion => match self.choices.get(path) {
                Some(state) => capsule_input_shell(cx)
                    .w_64()
                    .child(
                        Select::new(state)
                            .id(path)
                            .appearance(false)
                            .disabled(row.disabled_reason.is_some())
                            .accessibility_label(spec.label_text()),
                    )
                    .into_any_element(),
                None => div().into_any_element(),
            },
            CustomKind::GpuCard | CustomKind::HiddenGpu => {
                let (sel_id, placeholder) = if kind == CustomKind::GpuCard {
                    ("field-iroriGpu", "settings.gpu.system_choice")
                } else {
                    ("field-iroriHideGpu", "settings.hide_gpu.none")
                };
                match self.choices.get(path) {
                    Some(state) => capsule_input_shell(cx)
                        .w_80()
                        .child(
                            Select::new(state)
                                .id(sel_id)
                                .appearance(false)
                                .accessibility_label(spec.label_text())
                                .placeholder(t(placeholder))
                                .disabled(row.disabled_reason.is_some()),
                        )
                        .into_any_element(),
                    None => div().into_any_element(),
                }
            }
            CustomKind::ThemeName
            | CustomKind::AccentColor
            | CustomKind::FontFamily
            | CustomKind::PrefixProfile => self.panels.get(path).map_or_else(
                || div().into_any_element(),
                |v| v.clone().into_any_element(),
            ),
            CustomKind::FontSize | CustomKind::Percent => {
                self.render_slider(spec, kind, row, window, cx)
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
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        capsule_input_shell(cx).w(rems(9.)).flex_shrink_0().child(
                            Input::new(state)
                                .id("field-maxDownloadSpeed")
                                .appearance(false)
                                .aria_label(spec.label_text())
                                .suffix(div().text_xs().text_color(muted_fg).child("KB/s")),
                        ),
                    )
                    .child(capsule_choice(
                        presets.into_iter().map(|(kbps, preset_label)| {
                            let seg_id = format!("speed-preset-{kbps}");
                            SegmentedOption {
                                id: ElementId::Name(seg_id.clone().into()),
                                debug_id: seg_id,
                                label: preset_label,
                                tooltip: None,
                                selected: current == kbps,
                                on_click: Box::new(cx.listener(move |this, _, window, cx| {
                                    this.errors.remove(path);
                                    if let Some(input) = this.texts.get(path) {
                                        input.update(cx, |s, cx| {
                                            s.set_value(kbps.to_string(), window, cx)
                                        });
                                    }
                                    this.write(path, Value::from(kbps), window, cx);
                                })),
                            }
                        }),
                        false,
                        cx,
                    ))
                    .into_any_element()
            }
            CustomKind::NetworkMode => {
                let current = self.value(path).and_then(Value::as_str).unwrap_or("auto");
                row.help = t(match current {
                    "online" => "settings.network_mode.hint.online",
                    "offline" => "settings.network_mode.hint.offline",
                    _ => "settings.network_mode.hint.auto",
                });
                self.write_str_rail(
                    "network-mode",
                    "iroriNetworkMode",
                    current,
                    crate::registry::NETWORK_MODE.iter().map(|opt| {
                        let key = match opt.value {
                            ChoiceValue::Str(s) => s,
                            _ => "auto",
                        };
                        (key.to_string(), opt.label.text(), None, false)
                    }),
                    row.disabled_reason.is_some(),
                    cx,
                )
            }
            CustomKind::TrayIcon => self.render_tray_icon(row, cx),
            CustomKind::ControllerProfile => {
                self.render_controller_profile(path, row.disabled_reason.is_some(), cx)
            }
            CustomKind::ScControllerProfile => {
                self.render_sc_controller_profile(path, row.disabled_reason.is_some(), cx)
            }
            CustomKind::VirtualXboxPad => {
                self.render_virtual_xbox_pad(path, row.disabled_reason.is_some(), cx)
            }
            CustomKind::BigPictureLayout
            | CustomKind::BigPictureCoverShape
            | CustomKind::BigPictureTheme
            | CustomKind::BigPictureAccent
            | CustomKind::BigPictureSoundPack => self.render_bp_appearance(kind, path, window, cx),
        }
    }

    fn render_tray_icon(&self, row: &mut RowState, cx: &mut Context<Self>) -> AnyElement {
        row.stacked = true;
        let host = HostPlatform::current();
        let current = TrayIconMode::from_flags(
            self.bool_value("noTrayIcon"),
            self.bool_value("darkTrayIcon"),
            self.bool_value("iroriGenericTrayIcon"),
            host,
        );
        row.help = t(match current {
            TrayIconMode::Off => "settings.tray_icon.hint.off",
            TrayIconMode::Show => "settings.tray_icon.hint.show",
            TrayIconMode::Generic => "settings.tray_icon.hint.generic",
            TrayIconMode::Silhouette => "settings.tray_icon.hint.silhouette",
        });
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
        capsule_choice(
            options.into_iter().map(|(mode, key, label)| {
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
            }),
            row.disabled_reason.is_some(),
            cx,
        )
    }

    fn render_bp_appearance(
        &self,
        kind: CustomKind,
        path: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let field = match kind {
            CustomKind::BigPictureLayout => irori_ui::hooks::BpAppearanceField::Layout,
            CustomKind::BigPictureCoverShape => irori_ui::hooks::BpAppearanceField::CoverShape,
            CustomKind::BigPictureTheme => irori_ui::hooks::BpAppearanceField::Theme,
            CustomKind::BigPictureAccent => irori_ui::hooks::BpAppearanceField::Accent,
            _ => irori_ui::hooks::BpAppearanceField::SoundPack,
        };
        let current = self.string_value(path);
        let form = cx.entity().downgrade();
        let write: irori_ui::hooks::SettingsWriteFn =
            std::rc::Rc::new(move |key, value, window, cx| {
                if let Err(err) = form.update(cx, |this, cx| {
                    this.write(key, value, window, cx);
                }) {
                    tracing::debug!(?err, "settings form dropped before BP appearance write");
                }
            });
        irori_ui::hooks::render_bp_appearance_field(field, path, current, write, window, cx)
            .unwrap_or_else(|| div().into_any_element())
    }

    fn render_controller_profile(
        &self,
        path: &'static str,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let controller = models(cx).settings.read(cx).app.controller.clone();
        let current = self.string_value(path);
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
        choices.extend(
            controller
                .game_profiles
                .iter()
                .map(|p| (p.id.clone(), SharedString::from(p.name.clone()))),
        );

        let form = cx.entity().downgrade();
        let dropdown = Button::new("field-iroriControllerProfile")
            .debug_selector(|| "field-iroriControllerProfile".into())
            .outline()
            .small()
            .rounded(CAPSULE_RADIUS)
            .dropdown_caret(true)
            .disabled(disabled)
            .label(selected_label)
            .dropdown_menu(move |mut menu, _, _| {
                for (ix, (val, label)) in choices.iter().enumerate() {
                    if ix == 2 {
                        menu = menu.separator();
                    }
                    let form = form.clone();
                    let val = val.clone();
                    let checked = current == val;
                    menu = menu.item(PopupMenuItem::new(label.clone()).checked(checked).on_click(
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
                    ));
                }
                menu
            });
        h_flex()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(dropdown)
            .into_any_element()
    }

    fn render_sc_controller_profile(
        &self,
        path: &'static str,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current = self.string_value(path);
        let none_label = t("settings.field.sc_controller_profile.none");
        let selected_label: SharedString = if current.is_empty() {
            none_label.clone()
        } else {
            SharedString::from(current.clone())
        };
        let mut choices: Vec<(Option<String>, SharedString)> = vec![(None, none_label)];
        for name in &self.sc_controller.profiles {
            choices.push((Some(name.clone()), SharedString::from(name.clone())));
        }
        if !current.is_empty() && !self.sc_controller.profiles.iter().any(|p| p == &current) {
            choices.push((Some(current.clone()), SharedString::from(current.clone())));
        }
        let form = cx.entity().downgrade();
        let dropdown = Button::new("field-iroriScControllerProfile")
            .debug_selector(|| "field-iroriScControllerProfile".into())
            .outline()
            .small()
            .rounded(CAPSULE_RADIUS)
            .dropdown_caret(true)
            .disabled(disabled)
            .label(selected_label)
            .dropdown_menu(move |mut menu, _, _| {
                for (val, label) in &choices {
                    let form = form.clone();
                    let val = val.clone();
                    let checked = match &val {
                        None => current.is_empty(),
                        Some(s) => current == *s,
                    };
                    menu = menu.item(PopupMenuItem::new(label.clone()).checked(checked).on_click(
                        move |_, window, cx| {
                            if let Err(err) = form.update(cx, |this, cx| {
                                let json = match &val {
                                    Some(s) => Value::String(s.clone()),
                                    None => Value::Null,
                                };
                                this.write("iroriScControllerProfile", json, window, cx);
                            }) {
                                tracing::debug!(
                                    ?err,
                                    "settings form dropped before SC Controller write"
                                );
                            }
                        },
                    ));
                }
                menu
            });
        h_flex()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(dropdown)
            .into_any_element()
    }

    fn render_virtual_xbox_pad(
        &self,
        path: &'static str,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let global_on = models(cx).settings.read(cx).app.controller.virtual_xbox_pad;
        let current = self.value(path).and_then(Value::as_bool);
        let follow_label = if global_on {
            t("settings.field.virtual_xbox_pad.follow_on")
        } else {
            t("settings.field.virtual_xbox_pad.follow_off")
        };
        let on_label = t("settings.preview.on");
        let off_label = t("settings.preview.off");
        let selected_label = match current {
            None => follow_label.clone(),
            Some(true) => on_label.clone(),
            Some(false) => off_label.clone(),
        };
        let choices = [
            (None, follow_label),
            (Some(true), on_label),
            (Some(false), off_label),
        ];
        let form = cx.entity().downgrade();
        let dropdown = Button::new("field-iroriVirtualXboxPad")
            .debug_selector(|| "field-iroriVirtualXboxPad".into())
            .outline()
            .small()
            .rounded(CAPSULE_RADIUS)
            .dropdown_caret(true)
            .disabled(disabled)
            .label(selected_label)
            .dropdown_menu(move |mut menu, _, _| {
                for (val, label) in &choices {
                    let form = form.clone();
                    let val = *val;
                    menu = menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(current == val)
                            .on_click(move |_, window, cx| {
                                if let Err(err) = form.update(cx, |this, cx| {
                                    let json = match val {
                                        Some(flag) => Value::Bool(flag),
                                        None => Value::Null,
                                    };
                                    this.write("iroriVirtualXboxPad", json, window, cx);
                                }) {
                                    tracing::debug!(
                                        ?err,
                                        "settings form dropped before virtual Xbox pad write"
                                    );
                                }
                            }),
                    );
                }
                menu
            });
        h_flex()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(dropdown)
            .into_any_element()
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
        Some(
            v_flex()
                .w_full()
                .gap_1p5()
                .pt_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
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
                            let mut btn = capsule_btn(
                                ElementId::Name(format!("detected-proxy-dll-{lower}").into()),
                                if added {
                                    CapsuleBtnVariant::Ghost
                                } else {
                                    CapsuleBtnVariant::Outline
                                },
                                Size::XSmall,
                                Some(if added {
                                    IconName::Check
                                } else {
                                    IconName::Plus
                                }),
                                Some(format!("{dll}=n,b").into()),
                                Box::new(cx.listener(move |this, _, window, cx| {
                                    this.add_detected_proxy_dll(&dll_click, window, cx);
                                })),
                            );
                            btn.disabled = added;
                            btn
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
