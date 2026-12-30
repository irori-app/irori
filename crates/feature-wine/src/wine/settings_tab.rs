//! The Wine & Proton manager's `Settings` tab: Steam & Proton integration
//! (Linux-only), custom folder overrides (`Download folder`, `Prefixes folder`,
//! macOS `CrossOver bottles`), and the global `Tool updates` link.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::select::SelectItem;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{IndexPath, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, PathPromptOptions, SharedString, Styled as _, Window, div, px,
    rems,
};
use irori_core::{Event, Paths};
use irori_runtime::manager::wants_x86_64_v3;
use irori_settings_schema::{AppSettings, ProtonCpuLevel};
use irori_ui::components::{Pill, PillTone, SectionCard, SettingRow, label_with_tooltip};
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, models};

use super::WineManagerView;
use super::ui::{page_scroll_wrap, pill_btn, wine_capsule_select, wine_folder_capsule_input};
use crate::common::backend_op;

const CROSSOVER_DEFAULT_PLACEHOLDER: &str = "~/Library/Application Support/CrossOver/Bottles";
const OPTIONS_TWO_COL_REM: f32 = 76.;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CpuLevelChoice {
    pub value: ProtonCpuLevel,
    pub title: SharedString,
}

impl SelectItem for CpuLevelChoice {
    type Value = ProtonCpuLevel;
    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &ProtonCpuLevel {
        &self.value
    }
}

pub(super) fn cpu_level_choices() -> Vec<CpuLevelChoice> {
    let detected = if wants_x86_64_v3(ProtonCpuLevel::Auto) {
        "x86-64-v3"
    } else {
        "x86-64"
    };
    vec![
        CpuLevelChoice {
            value: ProtonCpuLevel::Auto,
            title: t_args("manage.wine.settings.cpu_auto", &[("arch", detected)]),
        },
        CpuLevelChoice {
            value: ProtonCpuLevel::Baseline,
            title: "x86-64".into(),
        },
        CpuLevelChoice {
            value: ProtonCpuLevel::V3,
            title: "x86-64-v3".into(),
        },
    ]
}

pub(super) fn cpu_level_index(level: ProtonCpuLevel) -> IndexPath {
    let row = match level {
        ProtonCpuLevel::Auto => 0,
        ProtonCpuLevel::Baseline => 1,
        ProtonCpuLevel::V3 => 2,
    };
    IndexPath::default().row(row)
}

#[derive(Clone, Copy)]
pub(super) enum FolderField {
    CompatTools,
    PrefixDir,
    CrossoverBottles,
}

impl FolderField {
    fn id(self) -> &'static str {
        match self {
            Self::CompatTools => "wine-folder-compat",
            Self::PrefixDir => "wine-folder-prefixes",
            Self::CrossoverBottles => "wine-folder-crossover",
        }
    }

    fn label(self) -> SharedString {
        match self {
            Self::CompatTools => t("manage.wine.settings.download_folder"),
            Self::PrefixDir => t("manage.wine.settings.prefixes_folder"),
            Self::CrossoverBottles => t("manage.wine.settings.crossover_bottles"),
        }
    }

    fn tip(self) -> SharedString {
        match self {
            Self::CompatTools => t("manage.wine.settings.download_folder_info"),
            Self::PrefixDir => t("manage.wine.settings.prefixes_folder_info"),
            Self::CrossoverBottles => t("manage.wine.settings.crossover_bottles_info"),
        }
    }
}

/// Whether any tunable setting in `Wine Manager -> Settings` differs from
/// `AppSettings::default()` on this host.
pub(super) fn wine_settings_changed(app: &AppSettings) -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    let def = AppSettings::default();
    app.download_proton_to_steam != def.download_proton_to_steam
        || app.show_valve_proton != def.show_valve_proton
        || app.proton_cpu_level != def.proton_cpu_level
}

fn reset_setting_btn(
    id: &'static str,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let tip = t("manage.wine.settings.reset_default");
    Button::new(id)
        .debug_selector(move || id.into())
        .ghost()
        .xsmall()
        .rounded_full()
        .icon(IconName::RotateCcw)
        .tooltip(tip.clone())
        .accessibility_label(tip)
        .on_click(move |_, w, cx| on_click(w, cx))
        .into_any_element()
}

struct SwitchRowSpec {
    id: &'static str,
    title: SharedString,
    tip_key: &'static str,
    tip: SharedString,
    status: Option<AnyElement>,
    checked: bool,
    changed_from_default: bool,
    reset: Option<AnyElement>,
}

fn switch_setting(
    spec: SwitchRowSpec,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let id = spec.id;
    let sw = div()
        .debug_selector(move || id.into())
        .child(Switch::new(id).checked(spec.checked).on_change(on_change))
        .into_any_element();
    let mut row = SettingRow::new(spec.title, sw).tooltip(spec.tip_key.into(), spec.tip);
    row.status = spec.status;
    row.changed_from_default = spec.changed_from_default;
    row.reset = spec.reset;
    row.into_any_element()
}

impl WineManagerView {
    pub(super) fn sync_settings_controls(&self, window: &mut Window, cx: &mut Context<Self>) {
        let app = models(cx).settings.read(cx).app.clone();
        self.cpu_level_select.update(cx, |sel, cx| {
            sel.set_selected_index(Some(cpu_level_index(app.proton_cpu_level)), window, cx);
        });
        sync_input_if_unfocused(&self.compat_tools_input, &app.compat_tools_path, window, cx);
        sync_input_if_unfocused(
            &self.prefix_dir_input,
            &app.default_wine_prefix_dir,
            window,
            cx,
        );
        sync_input_if_unfocused(
            &self.crossover_bottles_input,
            &app.crossover_bottles_path,
            window,
            cx,
        );
        sync_input_if_unfocused(&self.shared_prefix_input, &app.game.wine_prefix, window, cx);
    }

    pub(super) fn commit_all_folder_fields(&self, cx: &mut Context<Self>) {
        for field in [
            FolderField::CompatTools,
            FolderField::PrefixDir,
            FolderField::CrossoverBottles,
        ] {
            let raw = self.folder_input(field).read(cx).value().to_string();
            self.commit_folder_field(field, &raw, cx);
        }
    }

    pub(super) fn commit_folder_field(
        &self,
        field: FolderField,
        raw: &str,
        cx: &mut Context<Self>,
    ) {
        let value = raw.trim().to_string();
        let current = {
            let app = &models(cx).settings.read(cx).app;
            match field {
                FolderField::CompatTools => &app.compat_tools_path,
                FolderField::PrefixDir => &app.default_wine_prefix_dir,
                FolderField::CrossoverBottles => &app.crossover_bottles_path,
            }
            .clone()
        };
        if current == value {
            return;
        }
        backend_op(cx, move |b| {
            b.settings.update_app(|s| match field {
                FolderField::CompatTools => s.compat_tools_path = value,
                FolderField::PrefixDir => s.default_wine_prefix_dir = value,
                FolderField::CrossoverBottles => s.crossover_bottles_path = value,
            });
            if matches!(
                field,
                FolderField::CompatTools | FolderField::CrossoverBottles
            ) {
                b.bus.emit(Event::WineVersionsChanged);
            }
        });
    }

    fn browse_folder(
        &mut self,
        field: FolderField,
        prompt: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let path = path.to_string_lossy().into_owned();
            let _ = this.update_in(cx, |this, window, cx| {
                this.folder_input(field)
                    .update(cx, |s, cx| s.set_value(path.clone(), window, cx));
                this.commit_folder_field(field, &path, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn reset_folder(&mut self, field: FolderField, window: &mut Window, cx: &mut Context<Self>) {
        self.folder_input(field)
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.commit_folder_field(field, "", cx);
        cx.notify();
    }

    fn folder_input(&self, field: FolderField) -> Entity<InputState> {
        match field {
            FolderField::CompatTools => self.compat_tools_input.clone(),
            FolderField::PrefixDir => self.prefix_dir_input.clone(),
            FolderField::CrossoverBottles => self.crossover_bottles_input.clone(),
        }
    }

    fn render_folder_row(
        &self,
        field: FolderField,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (id, label, tip) = (field.id(), field.label(), field.tip());
        let input = self.folder_input(field);
        let raw_val = input.read(cx).value().trim().to_owned();
        let customized = !raw_val.is_empty();
        let prompt = label.clone();
        let reset_sel: SharedString = format!("{id}-reset").into();
        let reset_tip = t("manage.wine.settings.reset_default");
        let app = models(cx).settings.read(cx).app.clone();
        let open_target = if customized {
            irori_core::paths::expand_home(&raw_val)
        } else {
            match field {
                FolderField::CompatTools => Paths::get().tools_dir(),
                FolderField::PrefixDir => app.wine_prefixes_root(),
                FolderField::CrossoverBottles => {
                    irori_core::paths::expand_home(CROSSOVER_DEFAULT_PLACEHOLDER)
                }
            }
        };

        let mut suffix: Vec<AnyElement> = Vec::with_capacity(3);
        if customized {
            suffix.push(
                Button::new(ElementId::Name(reset_sel.clone()))
                    .debug_selector(move || reset_sel.to_string())
                    .ghost()
                    .xsmall()
                    .rounded_full()
                    .icon(IconName::RotateCcw)
                    .tooltip(reset_tip.clone())
                    .accessibility_label(reset_tip)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.reset_folder(field, window, cx);
                    }))
                    .into_any_element(),
            );
        }
        suffix.push(
            Button::new(ElementId::Name(format!("{id}-open").into()))
                .ghost()
                .xsmall()
                .rounded_full()
                .icon(IconName::ExternalLink)
                .tooltip(t("manage.wine.open_folder"))
                .accessibility_label(t("manage.wine.open_folder"))
                .on_click(move |_, _, cx| cx.open_with_system(&open_target))
                .into_any_element(),
        );
        suffix.push(
            Button::new(ElementId::Name(format!("{id}-browse").into()))
                .ghost()
                .xsmall()
                .rounded_full()
                .icon(IconName::FolderOpen)
                .tooltip(t("manage.wine.settings.browse"))
                .accessibility_label(t("manage.wine.settings.browse"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.browse_folder(field, prompt.clone(), window, cx);
                }))
                .into_any_element(),
        );

        v_flex()
            .w_full()
            .px_4()
            .py_3()
            .gap_1p5()
            .child(label_with_tooltip(label, Some((id.into(), tip)), cx))
            .child(wine_folder_capsule_input(&input, suffix, window, cx))
            .into_any_element()
    }

    fn render_steam_section(
        &self,
        app: &AppSettings,
        irori_protons: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !cfg!(target_os = "linux") {
            return None;
        }
        let highlight_on = app.ui.highlight_changed_settings;
        let def_app = highlight_on.then(AppSettings::default);
        let share_changed = def_app
            .as_ref()
            .is_some_and(|d| app.download_proton_to_steam != d.download_proton_to_steam);
        let valve_changed = def_app
            .as_ref()
            .is_some_and(|d| app.show_valve_proton != d.show_valve_proton);
        let cpu_changed = def_app
            .as_ref()
            .is_some_and(|d| app.proton_cpu_level != d.proton_cpu_level);
        let linked_pill = (app.download_proton_to_steam && irori_protons > 0).then(|| {
            Pill::tonal(
                t_args(
                    "manage.wine.settings.steam_linked",
                    &[("count", &irori_protons.to_string())],
                ),
                PillTone::Info,
            )
            .into_any_element()
        });
        let mut cpu_row = SettingRow::new(
            t("manage.wine.settings.cpu_level"),
            div()
                .w(rems(11.5))
                .flex_shrink_0()
                .child(wine_capsule_select(
                    &self.cpu_level_select,
                    true,
                    window,
                    cx,
                ))
                .into_any_element(),
        )
        .tooltip(
            "wine-settings-cpu-level".into(),
            t("manage.wine.settings.cpu_level_info"),
        );
        cpu_row.changed_from_default = cpu_changed;
        cpu_row.reset = cpu_changed.then(|| {
            let def_level = AppSettings::default().proton_cpu_level;
            reset_setting_btn("reset-wine-cpu-level", move |_, cx| {
                backend_op(cx, move |b| {
                    b.settings
                        .update_app(move |s| s.proton_cpu_level = def_level);
                });
            })
        });
        Some(
            SectionCard::new()
                .first(true)
                .title(t("manage.wine.settings.group.steam_proton"))
                .row(switch_setting(
                    SwitchRowSpec {
                        id: "wine-share-steam",
                        title: t("manage.wine.controls.share_steam"),
                        tip_key: "wine-settings-share-steam",
                        tip: t("manage.wine.controls.share_steam_info"),
                        status: linked_pill,
                        checked: app.download_proton_to_steam,
                        changed_from_default: share_changed,
                        reset: share_changed.then(|| {
                            let def_val = AppSettings::default().download_proton_to_steam;
                            reset_setting_btn("reset-wine-share-steam", move |_, cx| {
                                backend_op(cx, move |b| {
                                    b.settings
                                        .update_app(move |s| s.download_proton_to_steam = def_val);
                                });
                            })
                        }),
                    },
                    |v, _, cx| {
                        let v = *v;
                        backend_op(cx, move |b| {
                            b.settings
                                .update_app(move |s| s.download_proton_to_steam = v);
                        });
                    },
                ))
                .row(switch_setting(
                    SwitchRowSpec {
                        id: "wine-show-valve-proton",
                        title: t("manage.wine.settings.show_valve_proton"),
                        tip_key: "wine-settings-valve-proton",
                        tip: t("manage.wine.settings.show_valve_proton_info"),
                        status: None,
                        checked: app.show_valve_proton,
                        changed_from_default: valve_changed,
                        reset: valve_changed.then(|| {
                            let def_val = AppSettings::default().show_valve_proton;
                            reset_setting_btn("reset-wine-show-valve-proton", move |_, cx| {
                                backend_op(cx, move |b| {
                                    b.settings
                                        .update_app(move |s| s.show_valve_proton = def_val);
                                    b.bus.emit(Event::WineVersionsChanged);
                                });
                            })
                        }),
                    },
                    |v, _, cx| {
                        let v = *v;
                        backend_op(cx, move |b| {
                            b.settings.update_app(move |s| s.show_valve_proton = v);
                            b.bus.emit(Event::WineVersionsChanged);
                        });
                    },
                ))
                .row(cpu_row.into_any_element())
                .into_any_element(),
        )
    }

    pub(super) fn render_settings_tab(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let app = models(cx).settings.read(cx).app.clone();
        let (_, irori_protons) = self.build_counts();
        let width = self.viewport_dims(window).width;
        let two_col = width == px(0.) || width / window.rem_size() >= OPTIONS_TWO_COL_REM;

        let steam_section = self.render_steam_section(&app, irori_protons, window, cx);

        let prefix_mode_card =
            self.render_prefix_mode_card(two_col || !cfg!(target_os = "linux"), window, cx);

        let folders_card = SectionCard::new()
            .first(two_col && !cfg!(target_os = "linux"))
            .title(t("manage.wine.settings.group.folders"))
            .row(self.render_folder_row(FolderField::CompatTools, window, cx))
            .row(self.render_folder_row(FolderField::PrefixDir, window, cx))
            .opt_row(
                cfg!(target_os = "macos")
                    .then(|| self.render_folder_row(FolderField::CrossoverBottles, window, cx)),
            );

        let updates_pill = if app.auto_update_components {
            Pill::tonal(t("manage.wine.settings.state_on"), PillTone::Success)
        } else {
            Pill::neutral(t("manage.wine.settings.state_off"))
        };
        let mut updates_row = SettingRow::new(
            t("manage.wine.settings.tool_updates"),
            pill_btn(
                "wine-open-downloads-settings",
                t("manage.wine.settings.open_downloads"),
            )
            .debug_selector(|| "wine-open-downloads-settings".into())
            .outline()
            .icon(IconName::ExternalLink)
            .on_click(|_, _, cx| {
                irori_ui::navigate(Route::Settings("general/downloads".into()), cx);
            })
            .into_any_element(),
        )
        .tooltip(
            "wine-settings-tool-updates".into(),
            t("manage.wine.settings.tool_updates_info"),
        );
        updates_row.status = Some(updates_pill.into_any_element());
        let updates_card = SectionCard::new()
            .title(t("manage.wine.settings.group.updates"))
            .row(updates_row.into_any_element());

        #[cfg(target_os = "linux")]
        let next_panel = self.next_panel.clone();
        #[cfg(not(target_os = "linux"))]
        let next_panel = None::<AnyElement>;
        let wrap = if two_col {
            let (left_col, right_col) = if let Some(steam) = steam_section {
                (
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .child(steam)
                        .child(updates_card)
                        .children(next_panel),
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .child(prefix_mode_card)
                        .child(folders_card),
                )
            } else {
                (
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .child(prefix_mode_card)
                        .child(updates_card)
                        .children(next_panel),
                    v_flex().flex_1().min_w_0().gap_2().child(folders_card),
                )
            };
            h_flex()
                .id("wine-settings-content")
                .debug_selector(|| "wine-settings-content".into())
                .w_full()
                .max_w(rems(84.))
                .px_6()
                .py_4()
                .pb_8()
                .gap_5()
                .items_start()
                .child(left_col)
                .child(right_col)
                .into_any_element()
        } else {
            v_flex()
                .id("wine-settings-content")
                .debug_selector(|| "wine-settings-content".into())
                .w_full()
                .max_w(rems(52.))
                .px_6()
                .py_4()
                .pb_8()
                .gap_2()
                .children(steam_section)
                .child(prefix_mode_card)
                .child(folders_card)
                .child(updates_card)
                .children(next_panel)
                .into_any_element()
        };

        page_scroll_wrap("wine-settings-scroll", wrap)
    }
}

pub(super) fn crossover_placeholder() -> &'static str {
    CROSSOVER_DEFAULT_PLACEHOLDER
}

fn sync_input_if_unfocused(
    input: &Entity<InputState>,
    expected: &str,
    window: &mut Window,
    cx: &mut App,
) {
    if !input.focus_handle(cx).is_focused(window) && input.read(cx).value().as_ref() != expected {
        let value = expected.to_string();
        input.update(cx, |state, cx| state.set_value(value, window, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_level_choices_cover_all_variants_and_indices() {
        crate::i18n::register();
        let choices = cpu_level_choices();
        assert_eq!(choices.len(), 3);
        assert_eq!(choices[0].value, ProtonCpuLevel::Auto);
        assert!(choices[0].title.contains("x86-64"));
        assert_eq!(choices[1].value, ProtonCpuLevel::Baseline);
        assert_eq!(choices[1].title, "x86-64");
        assert_eq!(choices[2].value, ProtonCpuLevel::V3);
        assert_eq!(choices[2].title, "x86-64-v3");
        assert_eq!(cpu_level_index(ProtonCpuLevel::Auto).row, 0);
        assert_eq!(cpu_level_index(ProtonCpuLevel::Baseline).row, 1);
        assert_eq!(cpu_level_index(ProtonCpuLevel::V3).row, 2);
    }
}
