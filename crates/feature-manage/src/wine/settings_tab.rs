//! The Wine & Proton manager's `Settings` tab: Steam & Proton integration
//! (Linux-only), custom folder overrides (`Download folder`, `Prefixes folder`,
//! macOS `CrossOver bottles`), and the global `Tool updates` link.

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::select::SelectItem;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, SharedString, Styled as _, Window, div, rems,
};
use irori_core::{Event, ProtonCpuLevel};
use irori_runtime::manager::wants_x86_64_v3;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;
use irori_ui::{Route, models};

use super::WineManagerView;
use super::ui::{PillTone, page_scroll_wrap, pill, wine_capsule_input, wine_capsule_select};
use crate::common::{backend_op, info_tip};

const CROSSOVER_DEFAULT_PLACEHOLDER: &str = "~/Library/Application Support/CrossOver/Bottles";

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

fn group_panel(cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .w_full()
        .rounded(theme.radius_lg)
        .overflow_hidden()
        .bg(theme.secondary)
        .border_1()
        .border_color(hairline_color(cx))
}

fn field_row(first: bool, cx: &App) -> Div {
    let hairline = hairline_color(cx);
    h_flex()
        .w_full()
        .px_4()
        .py_3()
        .gap_3()
        .items_center()
        .justify_between()
        .flex_wrap()
        .when(!first, |row| row.border_t_1().border_color(hairline))
}

fn label_col(
    label: SharedString,
    tip_id: &'static str,
    tip_text: SharedString,
    badge: Option<AnyElement>,
    cx: &App,
) -> Div {
    let fg = cx.theme().foreground;
    h_flex()
        .flex_1()
        .min_w(rems(11.))
        .gap_1p5()
        .items_center()
        .child(
            div()
                .text_sm()
                .font_medium()
                .text_color(fg)
                .truncate()
                .child(label),
        )
        .children(badge)
        .child(info_tip(tip_id, tip_text, cx))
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
                FolderField::CompatTools => app.compat_tools_path.as_str(),
                FolderField::PrefixDir => app.default_wine_prefix_dir.as_str(),
                FolderField::CrossoverBottles => app.crossover_bottles_path.as_str(),
            }
            .to_string()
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
                let input = this.folder_input(field);
                input.update(cx, |s, cx| s.set_value(path.clone(), window, cx));
                this.commit_folder_field(field, &path, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn reset_folder(&mut self, field: FolderField, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.folder_input(field);
        input.update(cx, |s, cx| s.set_value("", window, cx));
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
        first: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (id, label, tip) = (field.id(), field.label(), field.tip());
        let input = self.folder_input(field);
        let customized = !input.read(cx).value().trim().is_empty();
        let prompt = label.clone();
        field_row(first, cx)
            .child(label_col(label, id, tip, None, cx))
            .child(
                h_flex()
                    .w(rems(24.))
                    .max_w_full()
                    .gap_1p5()
                    .items_center()
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(wine_capsule_input(&input, false, false, true, window, cx)),
                    )
                    .when(customized, |row| {
                        row.child(
                            Button::new(gpui_kit::ElementId::Name(format!("{id}-reset").into()))
                                .debug_selector(move || format!("{id}-reset"))
                                .ghost()
                                .small()
                                .rounded_full()
                                .icon(IconName::RotateCcw)
                                .tooltip(t("manage.wine.settings.reset_default"))
                                .accessibility_label(t("manage.wine.settings.reset_default"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.reset_folder(field, window, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new(gpui_kit::ElementId::Name(format!("{id}-browse").into()))
                            .outline()
                            .small()
                            .rounded_full()
                            .label(t("manage.wine.settings.browse"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.browse_folder(field, prompt.clone(), window, cx);
                            })),
                    ),
            )
    }

    pub(super) fn render_settings_tab(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let app = models(cx).settings.read(cx).app.clone();
        let (_, irori_protons) = self.build_counts();
        let mut wrap = v_flex()
            .id("wine-settings-content")
            .debug_selector(|| "wine-settings-content".into())
            .w_full()
            .max_w(rems(52.))
            .px_6()
            .py_4()
            .pb_8()
            .gap_2();

        if cfg!(target_os = "linux") {
            let linked_pill = (app.download_proton_to_steam && irori_protons > 0).then(|| {
                pill(
                    t_args(
                        "manage.wine.settings.steam_linked",
                        &[("count", &irori_protons.to_string())],
                    ),
                    PillTone::Info,
                    false,
                    cx,
                )
                .into_any_element()
            });
            let steam_panel = group_panel(cx)
                .child(
                    field_row(true, cx)
                        .child(label_col(
                            t("manage.wine.controls.share_steam"),
                            "wine-settings-share-steam",
                            t("manage.wine.controls.share_steam_info"),
                            linked_pill,
                            cx,
                        ))
                        .child(
                            div().debug_selector(|| "wine-share-steam".into()).child(
                                Switch::new("wine-share-steam")
                                    .checked(app.download_proton_to_steam)
                                    .on_change(|v, _, cx| {
                                        let v = *v;
                                        backend_op(cx, move |b| {
                                            b.settings.update_app(move |s| {
                                                s.download_proton_to_steam = v
                                            });
                                        });
                                    }),
                            ),
                        ),
                )
                .child(
                    field_row(false, cx)
                        .child(label_col(
                            t("manage.wine.settings.show_valve_proton"),
                            "wine-settings-valve-proton",
                            t("manage.wine.settings.show_valve_proton_info"),
                            None,
                            cx,
                        ))
                        .child(
                            div()
                                .debug_selector(|| "wine-show-valve-proton".into())
                                .child(
                                    Switch::new("wine-show-valve-proton")
                                        .checked(app.show_valve_proton)
                                        .on_change(|v, _, cx| {
                                            let v = *v;
                                            backend_op(cx, move |b| {
                                                b.settings
                                                    .update_app(move |s| s.show_valve_proton = v);
                                                b.bus.emit(Event::WineVersionsChanged);
                                            });
                                        }),
                                ),
                        ),
                )
                .child(
                    field_row(false, cx)
                        .child(label_col(
                            t("manage.wine.settings.cpu_level"),
                            "wine-settings-cpu-level",
                            t("manage.wine.settings.cpu_level_info"),
                            None,
                            cx,
                        ))
                        .child(
                            div()
                                .w(rems(11.5))
                                .flex_shrink_0()
                                .child(wine_capsule_select(
                                    &self.cpu_level_select,
                                    true,
                                    window,
                                    cx,
                                )),
                        ),
                );
            wrap = wrap
                .child(div().px_1().pt_1().child(irori_ui::style::caption(
                    t("manage.wine.settings.group.steam_proton"),
                    cx,
                )))
                .child(steam_panel);
        }

        let folders_panel = group_panel(cx)
            .child(self.render_folder_row(FolderField::CompatTools, true, window, cx))
            .child(self.render_folder_row(FolderField::PrefixDir, false, window, cx))
            .when(cfg!(target_os = "macos"), |panel| {
                panel.child(self.render_folder_row(
                    FolderField::CrossoverBottles,
                    false,
                    window,
                    cx,
                ))
            });

        let updates_pill = if app.auto_update_components {
            pill(
                t("manage.wine.settings.state_on"),
                PillTone::Success,
                false,
                cx,
            )
        } else {
            pill(
                t("manage.wine.settings.state_off"),
                PillTone::Muted,
                false,
                cx,
            )
        };
        let updates_panel = group_panel(cx).child(
            field_row(true, cx)
                .child(label_col(
                    t("manage.wine.settings.tool_updates"),
                    "wine-settings-tool-updates",
                    t("manage.wine.settings.tool_updates_info"),
                    Some(updates_pill.into_any_element()),
                    cx,
                ))
                .child(
                    Button::new("wine-open-downloads-settings")
                        .debug_selector(|| "wine-open-downloads-settings".into())
                        .outline()
                        .small()
                        .rounded_full()
                        .icon(IconName::ExternalLink)
                        .label(t("manage.wine.settings.open_downloads"))
                        .on_click(|_, _, cx| {
                            irori_ui::navigate(Route::Settings("general/downloads".into()), cx);
                        }),
                ),
        );

        wrap = wrap
            .child(
                div()
                    .px_1()
                    .when(cfg!(target_os = "linux"), |d| d.pt_3())
                    .when(!cfg!(target_os = "linux"), |d| d.pt_1())
                    .child(irori_ui::style::caption(
                        t("manage.wine.settings.group.folders"),
                        cx,
                    )),
            )
            .child(folders_panel)
            .child(div().px_1().pt_3().child(irori_ui::style::caption(
                t("manage.wine.settings.group.updates"),
                cx,
            )))
            .child(updates_panel);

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
    if input.focus_handle(cx).is_focused(window) {
        return;
    }
    if input.read(cx).value().as_ref() != expected {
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
