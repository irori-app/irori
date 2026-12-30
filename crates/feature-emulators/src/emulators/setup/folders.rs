//! Per-folder system override selectors and unrecognized-file diagnostics for
//! the ROM folder setup dialog.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Window, div, rems,
};
use irori_engines::systems::{self, System};
use irori_settings_schema::AppSettings;
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::emulation::FolderScanSummary;
use irori_ui::theme::UiColors;

use super::SetupGuide;
use crate::emulators::ui::icon_btn;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct FolderSystemChoice {
    pub value: SharedString,
    pub title: SharedString,
}

impl SelectItem for FolderSystemChoice {
    type Value = SharedString;
    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &SharedString {
        &self.value
    }
}

#[derive(Debug, Clone)]
pub(super) struct FolderRowData {
    pub display_path: String,
    pub key_path: PathBuf,
    pub remove_key: Option<String>,
    pub is_subfolder: bool,
    pub auto_system: Option<&'static System>,
    pub override_system: Option<String>,
    pub unrecognized_no_folder: usize,
    pub unrecognized_ambiguous: usize,
}

impl FolderRowData {
    pub(super) fn fingerprint(&self) -> String {
        format!(
            "{}:{}",
            self.auto_system.map_or("", |s| s.id.as_str()),
            self.override_system.as_deref().unwrap_or("")
        )
    }

    pub(super) fn unrecognized_total(&self) -> usize {
        self.unrecognized_no_folder + self.unrecognized_ambiguous
    }
}

fn auto_system_for(path: &std::path::Path) -> Option<&'static System> {
    path.file_name()
        .and_then(|n| systems::by_folder(&n.to_string_lossy()))
}

/// Build the ordered list of folder rows (configured roots plus any subfolders
/// with unrecognized files or active user overrides). Pure in-memory.
pub(super) fn collect_folder_rows(
    app: &AppSettings,
    report: &[FolderScanSummary],
) -> Vec<FolderRowData> {
    let find_override = |path: &PathBuf| -> Option<String> {
        app.rom_folder_systems
            .iter()
            .find(|(k, v)| !v.trim().is_empty() && irori_core::paths::expand_home(k) == *path)
            .map(|(_, v)| v.trim().to_string())
    };

    let mut rows = Vec::new();
    for raw in app.rom_folders.iter().filter(|r| !r.trim().is_empty()) {
        let expanded = irori_core::paths::expand_home(raw);
        let root_summary = report.iter().find(|s| s.path == expanded);
        rows.push(FolderRowData {
            display_path: raw.clone(),
            key_path: expanded.clone(),
            remove_key: Some(raw.clone()),
            is_subfolder: false,
            auto_system: auto_system_for(&expanded),
            override_system: find_override(&expanded),
            unrecognized_no_folder: root_summary.map_or(0, |s| s.unrecognized_no_folder_system),
            unrecognized_ambiguous: root_summary.map_or(0, |s| s.unrecognized_ambiguous),
        });

        for sub in report.iter().filter(|sub| {
            sub.root == expanded
                && sub.path != expanded
                && (sub.unrecognized() > 0 || sub.overridden)
        }) {
            let display_path = sub
                .path
                .strip_prefix(&expanded)
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| sub.path.display().to_string());
            rows.push(FolderRowData {
                display_path,
                key_path: sub.path.clone(),
                remove_key: None,
                is_subfolder: true,
                auto_system: auto_system_for(&sub.path),
                override_system: find_override(&sub.path),
                unrecognized_no_folder: sub.unrecognized_no_folder_system,
                unrecognized_ambiguous: sub.unrecognized_ambiguous,
            });
        }
    }
    rows
}

pub(super) fn system_choices(auto_system: Option<&'static System>) -> Vec<FolderSystemChoice> {
    let auto_title = match auto_system {
        Some(sys) => t_args(
            "manage.setup.folders.system_auto_detected",
            &[("system", &sys.name)],
        ),
        None => t("manage.setup.folders.system_auto"),
    };
    let mut items = Vec::with_capacity(systems::all().len() + 1);
    items.push(FolderSystemChoice {
        value: SharedString::new_static(""),
        title: auto_title,
    });
    let mut all_sys: Vec<&'static System> = systems::all().iter().collect();
    irori_core::util::sort_by_key(&mut all_sys, |s| s.name.to_lowercase());
    items.extend(all_sys.into_iter().map(|sys| FolderSystemChoice {
        value: SharedString::from(sys.id.clone()),
        title: SharedString::from(sys.name.clone()),
    }));
    items
}

pub(super) fn unrecognized_summary(no_folder: usize, ambiguous: usize) -> Option<SharedString> {
    let total = no_folder + ambiguous;
    if total == 0 {
        return None;
    }
    Some(if no_folder > 0 && ambiguous == 0 {
        if total == 1 {
            t("manage.setup.folders.unrecognized_no_folder_one")
        } else {
            t_args(
                "manage.setup.folders.unrecognized_no_folder_other",
                &[("count", &total.to_string())],
            )
        }
    } else if ambiguous > 0 && no_folder == 0 {
        if total == 1 {
            t("manage.setup.folders.unrecognized_ambiguous_one")
        } else {
            t_args(
                "manage.setup.folders.unrecognized_ambiguous_other",
                &[("count", &total.to_string())],
            )
        }
    } else {
        t_args(
            "manage.setup.folders.unrecognized_mixed",
            &[
                ("count", &total.to_string()),
                ("no_folder", &no_folder.to_string()),
                ("ambiguous", &ambiguous.to_string()),
            ],
        )
    })
}

impl SetupGuide {
    pub(super) fn ensure_folder_select(
        &mut self,
        row: &FolderRowData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SelectState<Vec<FolderSystemChoice>>> {
        let fp = row.fingerprint();
        if let Some((cached_fp, select, _)) = self.folder_selects.get(&row.key_path)
            && *cached_fp == fp
        {
            return select.clone();
        }
        let items = system_choices(row.auto_system);
        let selected_val = row.override_system.as_deref().unwrap_or("");
        let selected_ix = items
            .iter()
            .position(|c| c.value.as_ref() == selected_val)
            .map(|r| IndexPath::default().row(r))
            .or_else(|| Some(IndexPath::default().row(0)));
        let select = cx.new(|cx| SelectState::new(items, selected_ix, window, cx));
        let folder_path = row.key_path.clone();
        let sub = cx.subscribe_in(
            &select,
            window,
            move |this, _, event: &SelectEvent<Vec<FolderSystemChoice>>, window, cx| {
                if let SelectEvent::Confirm(Some(value)) = event {
                    let next = (!value.is_empty()).then(|| value.to_string());
                    this.set_folder_system(folder_path.clone(), next, window, cx);
                }
            },
        );
        self.folder_selects
            .insert(row.key_path.clone(), (fp, select.clone(), sub));
        select
    }

    pub(super) fn render_folder_rows(
        &mut self,
        rows: &[FolderRowData],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let active_paths: std::collections::HashSet<&PathBuf> =
            rows.iter().map(|r| &r.key_path).collect();
        self.folder_selects
            .retain(|path, _| active_paths.contains(path));

        let c = UiColors::of(cx);
        let scanning = self.scanning;

        rows.iter()
            .enumerate()
            .map(|(ix, row)| {
                let select = self.ensure_folder_select(row, window, cx);
                let unrec_msg =
                    unrecognized_summary(row.unrecognized_no_folder, row.unrecognized_ambiguous);
                let has_warn = row.unrecognized_total() > 0;
                let remove_btn = row.remove_key.clone().map(|path| {
                    icon_btn(
                        ElementId::Name(format!("setup-remove-folder-{ix}").into()),
                        IconName::X,
                        t("manage.setup.folders.remove"),
                    )
                    .disabled(scanning)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.remove_folder(path.clone(), window, cx);
                    }))
                });
                v_flex()
                    .id(ElementId::Name(format!("setup-folder-row-{ix}").into()))
                    .gap_1()
                    .px_3()
                    .py_2()
                    .when(row.is_subfolder, |d| d.pl_6())
                    .when(has_warn, |d| d.bg(c.warning.opacity(0.06)))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .flex_wrap()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w(rems(10.))
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        Icon::new(if row.is_subfolder {
                                            IconName::FolderOpen
                                        } else {
                                            IconName::Folder
                                        })
                                        .small()
                                        .flex_shrink_0()
                                        .text_color(if has_warn { c.warning } else { c.muted }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_xs()
                                            .truncate()
                                            .child(row.display_path.clone()),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .gap_1p5()
                                    .items_center()
                                    .child(
                                        div()
                                            .w(rems(13.))
                                            .max_w_full()
                                            .child(Select::new(&select).small().disabled(scanning)),
                                    )
                                    .children(remove_btn),
                            ),
                    )
                    .when_some(unrec_msg, |col, msg| {
                        col.child(
                            h_flex()
                                .gap_1p5()
                                .items_center()
                                .pl_5()
                                .child(
                                    Icon::new(IconName::TriangleAlert)
                                        .xsmall()
                                        .flex_shrink_0()
                                        .text_color(c.warning),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_xs()
                                        .text_color(c.warn_fg)
                                        .child(msg),
                                ),
                        )
                    })
                    .into_any_element()
            })
            .collect()
    }
}
