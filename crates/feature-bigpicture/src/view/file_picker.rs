//! Controller-driven 10-foot folder and drive picker (`Overlay::FilePicker`).
//!
//! Avoids spawning native OS file dialogs (GTK / Win32 / NSOpenPanel) that
//! steal gamepad focus in fullscreen Big Picture mode. Directory enumeration
//! and drive probing run off the UI thread.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Task, Window, div, rems,
};
use irori_core::{GameId, InstallPlatform};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::overlay::step_index;
use super::row_helpers::{bp_centered_overlay, bp_h_box, bp_muted_xs, bp_trunc};
use super::tab_rail::bp_sheet_box;
use super::{BigPictureView, Colors, Overlay};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;

#[derive(Debug, Clone)]
pub(crate) struct DriveChoice {
    pub(crate) label: SharedString,
    pub(crate) path: PathBuf,
    pub(crate) free: Option<u64>,
}

/// What happens when the user confirms a folder in the 10-foot picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FilePickerTarget {
    /// Custom destination folder for the currently open 10-foot Install Sheet.
    InstallDir,
    /// Move an installed game to the selected base folder.
    MoveInstall(GameId),
    /// Import an already-installed game from the selected folder.
    ImportGame(GameId, InstallPlatform),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PickerRow {
    /// Confirm the current folder immediately.
    SelectCurrent,
    /// Jump up to the parent directory.
    Parent(PathBuf),
    /// Quick-jump to a mounted drive or configured library folder.
    Drive {
        label: SharedString,
        path: PathBuf,
        free_bytes: Option<u64>,
    },
    /// Descend into a child directory of `current`.
    Subdir { name: SharedString, path: PathBuf },
}

pub(crate) struct FilePickerState {
    pub title: SharedString,
    pub target: FilePickerTarget,
    pub current: PathBuf,
    pub drives: Vec<DriveChoice>,
    pub subdirs: Vec<(SharedString, PathBuf)>,
    pub loading: bool,
    pub ix: usize,
    _task: Option<Task<()>>,
}

impl FilePickerState {
    pub(crate) fn rows(&self) -> Vec<PickerRow> {
        let mut out = vec![PickerRow::SelectCurrent];
        if let Some(parent) = self.current.parent()
            && parent != self.current
        {
            out.push(PickerRow::Parent(parent.to_path_buf()));
        }
        out.extend(self.drives.iter().map(|d| PickerRow::Drive {
            label: d.label.clone(),
            path: d.path.clone(),
            free_bytes: d.free,
        }));
        out.extend(self.subdirs.iter().map(|(name, path)| PickerRow::Subdir {
            name: name.clone(),
            path: path.clone(),
        }));
        out
    }
}

/// Deduplicated list of `first` followed by all configured library folders.
pub(super) fn configured_install_folders(first: PathBuf, cx: &gpui_kit::App) -> Vec<PathBuf> {
    let app = &models(cx).settings.read(cx).app;
    let mut configured = vec![first];
    for f in &app.library_folders {
        let p = irori_core::paths::expand_home(&f.path);
        if !configured.contains(&p) {
            configured.push(p);
        }
    }
    configured
}

/// Probe configured library folders and extra mounted drives.
pub(super) fn probe_drive_choices(configured: Vec<PathBuf>) -> Vec<DriveChoice> {
    let probe = irori_services::drives::probe_install_drives(&configured);
    let mut out: Vec<_> = configured
        .into_iter()
        .enumerate()
        .map(|(ix, path)| DriveChoice {
            label: probe
                .configured_labels
                .get(ix)
                .and_then(|l| l.clone())
                .unwrap_or_else(|| path.display().to_string())
                .into(),
            free: probe
                .configured_space
                .get(ix)
                .and_then(|s| s.map(|(f, _)| f)),
            path,
        })
        .collect();
    out.extend(probe.extras.into_iter().map(|extra| DriveChoice {
        label: extra.disk_label.into(),
        path: PathBuf::from(extra.suggested_base),
        free: Some(extra.free),
    }));
    out
}

/// Read visible subdirectories of `dir`, sorted case-insensitively. Blocking.
pub(crate) fn list_subdirs(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            (path.is_dir() && !name.starts_with('.')).then_some((name, path))
        })
        .collect();
    dirs.sort_by_key(|(name, _)| name.to_ascii_lowercase());
    dirs
}

impl BigPictureView {
    pub(crate) fn open_file_picker(
        &mut self,
        title: SharedString,
        initial: PathBuf,
        target: FilePickerTarget,
        cx: &mut Context<Self>,
    ) {
        let start = if initial.as_os_str().is_empty() {
            irori_core::paths::expand_home("~")
        } else {
            initial
        };
        let first =
            irori_core::paths::expand_home(&models(cx).settings.read(cx).app.default_install_path);
        let configured = configured_install_folders(first, cx);

        self.file_picker = Some(FilePickerState {
            title,
            target,
            current: start.clone(),
            drives: Vec::new(),
            subdirs: Vec::new(),
            loading: true,
            ix: 0,
            _task: None,
        });
        self.overlay = Some(Overlay::FilePicker);
        self.load_picker_dir(start, Some(configured), cx);
        cx.notify();
    }

    fn load_picker_dir(
        &mut self,
        dir: PathBuf,
        probe_configured: Option<Vec<PathBuf>>,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        let dir_clone = dir.clone();
        let task = irori_ui::run(cx, async move {
            b.spawn_blocking(move || {
                (
                    list_subdirs(&dir_clone),
                    probe_configured.map(probe_drive_choices),
                )
            })
            .await
            .map_err(Into::into)
        });
        let ui_task = cx.spawn(async move |this, cx| {
            if let Ok((subdirs, drives)) = task.await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(fp) = &mut this.file_picker {
                        fp.current = dir;
                        fp.subdirs = subdirs.into_iter().map(|(n, p)| (n.into(), p)).collect();
                        if let Some(drives) = drives {
                            fp.drives = drives;
                        }
                        fp.loading = false;
                        fp.ix = 0;
                        cx.notify();
                    }
                });
            }
        });
        if let Some(fp) = &mut self.file_picker {
            fp.loading = true;
            fp._task = Some(ui_task);
        }
    }

    pub(crate) fn file_picker_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(fp) = &mut self.file_picker else {
            self.overlay = None;
            return;
        };
        let rows = fp.rows();
        if let Some(next) = step_index(fp.ix, rows.len(), input) {
            fp.ix = next;
        } else {
            match input {
                GamepadInput::Alt => {
                    let (chosen, target) = (fp.current.clone(), fp.target.clone());
                    self.finish_file_picker(chosen, target, window, cx);
                }
                GamepadInput::Confirm => {
                    if let Some(row) = rows.get(fp.ix).cloned() {
                        self.activate_picker_row(row, window, cx);
                    }
                }
                GamepadInput::Back => {
                    let target = fp.target.clone();
                    self.file_picker = None;
                    self.overlay = match target {
                        FilePickerTarget::InstallDir if self.install_sheet.is_some() => {
                            Some(Overlay::InstallSheet { ix: 0 })
                        }
                        _ => None,
                    };
                }
                _ => {}
            }
        }
        cx.notify();
    }

    fn activate_picker_row(&mut self, row: PickerRow, window: &mut Window, cx: &mut Context<Self>) {
        match row {
            PickerRow::SelectCurrent => {
                if let Some(fp) = self.file_picker.as_ref() {
                    let (chosen, target) = (fp.current.clone(), fp.target.clone());
                    self.finish_file_picker(chosen, target, window, cx);
                }
            }
            PickerRow::Parent(p)
            | PickerRow::Drive { path: p, .. }
            | PickerRow::Subdir { path: p, .. } => self.load_picker_dir(p, None, cx),
        }
    }

    fn finish_file_picker(
        &mut self,
        chosen: PathBuf,
        target: FilePickerTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.file_picker = None;
        match target {
            FilePickerTarget::InstallDir => {
                if let Some(sheet) = &mut self.install_sheet {
                    sheet.set_custom_path(chosen);
                    self.overlay = Some(Overlay::InstallSheet { ix: 0 });
                } else {
                    self.overlay = None;
                }
            }
            FilePickerTarget::MoveInstall(id) => {
                self.overlay = None;
                self.move_game_install(id, chosen, window, cx);
            }
            FilePickerTarget::ImportGame(id, platform) => {
                self.overlay = None;
                self.import_game_folder(id, chosen, platform, window, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn render_file_picker(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(fp) = &self.file_picker else {
            return div().into_any_element();
        };
        let rows = fp.rows();
        let ix = fp.ix.min(rows.len().saturating_sub(1));
        let path_text: SharedString = fp.current.display().to_string().into();

        let row_els: Vec<AnyElement> = rows
            .into_iter()
            .enumerate()
            .map(|(i, row)| {
                let (id, icon, label): (SharedString, IconName, SharedString) = match &row {
                    PickerRow::SelectCurrent => (
                        "bp-fp-select".into(),
                        IconName::Check,
                        t("bigpicture.picker.select_folder"),
                    ),
                    PickerRow::Parent(_) => ("bp-fp-parent".into(), IconName::ArrowUp, "..".into()),
                    PickerRow::Drive {
                        label, free_bytes, ..
                    } => (
                        format!("bp-fp-drive-{i}").into(),
                        IconName::HardDrive,
                        match free_bytes {
                            Some(b) => {
                                format!("{label} · {}", irori_core::util::format_bytes(*b)).into()
                            }
                            None => label.clone(),
                        },
                    ),
                    PickerRow::Subdir { name, .. } => (
                        format!("bp-fp-dir-{i}").into(),
                        IconName::FolderOpen,
                        name.clone(),
                    ),
                };
                Self::simple_row(
                    id,
                    icon,
                    label,
                    i == ix,
                    c,
                    move |this, window, cx| {
                        this.activate_picker_row(row.clone(), window, cx);
                    },
                    cx,
                )
            })
            .collect();

        let dialog = bp_sheet_box(
            "bp-file-picker",
            Role::Dialog,
            fp.title.clone(),
            42.0,
            m.width - 2.0 * m.gutter,
            c,
        )
        .max_h(rems((m.height - 6.0).max(20.0)))
        .p_6()
        .gap_4()
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_3()
                .child(div().text_2xl().font_bold().child(fp.title.clone()))
                .when(fp.loading, |d| d.child(Spinner::new())),
        )
        .child(
            bp_h_box(999.0, c.foreground.opacity(0.06), c.border)
                .rounded_full()
                .px_3()
                .py_2()
                .gap_2()
                .child(Icon::new(IconName::FolderOpen).text_color(c.muted_foreground))
                .child(bp_trunc(path_text, c.muted_foreground).text_sm()),
        )
        .child(
            v_flex()
                .id("bp-fp-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap_1()
                .children(row_els),
        )
        .child(bp_muted_xs(
            t_args(
                "bigpicture.picker.count",
                &[("count", fp.subdirs.len().to_string().as_str())],
            ),
            c,
        ));

        bp_centered_overlay("bp-file-picker-in", dialog.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_subdirs_skips_hidden_and_files_and_sorts() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("Zeta")).unwrap();
        std::fs::create_dir(dir.path().join("alpha")).unwrap();
        std::fs::create_dir(dir.path().join(".hidden")).unwrap();
        std::fs::write(dir.path().join("file.txt"), "hi").unwrap();
        let names: Vec<String> = list_subdirs(dir.path())
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        assert_eq!(names, vec!["alpha", "Zeta"]);
    }
}
