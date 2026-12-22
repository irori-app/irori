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
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Task, Window, div,
    rems,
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

mod drives;
pub(crate) use drives::DriveChoice;
pub(super) use drives::{configured_install_folders, probe_drive_choices};

/// Selection mode of the 10-foot [`FilePickerState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FilePickerMode {
    /// Pick an existing folder.
    Directory,
    /// Pick an existing file matching one of `extensions` (lowercase suffixes with leading dot).
    OpenFile { extensions: &'static [&'static str] },
    /// Choose a destination folder and editable filename (with OSK support).
    SaveFile {
        filename: String,
        extension: &'static str,
    },
}

/// What happens when the user confirms a folder or file in the 10-foot picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FilePickerTarget {
    /// Custom destination folder for the currently open 10-foot Install Sheet.
    InstallDir,
    /// Move an installed game to the selected base folder.
    MoveInstall(GameId),
    /// Import an already-installed game from the selected folder.
    ImportGame(GameId, InstallPlatform),
    /// Export per-game settings JSON to the chosen save file path.
    ExportGameSettings(GameId),
    /// Import per-game settings JSON from the chosen file path.
    ImportGameSettings(GameId),
    /// Back up a Wine/Proton prefix to the chosen `.tar.zst` save file path.
    BackupPrefix {
        prefix: PathBuf,
        skip_install_dirs: bool,
        skip_caches: bool,
        stop_running: bool,
    },
    /// Choose a `.tar.zst` archive to restore for `GameId`.
    RestorePrefixArchive(GameId),
    /// Choose a custom destination folder when restoring `archive` for `GameId`.
    RestorePrefixDest { id: GameId, archive: PathBuf },
    /// Pick a local preview video file for `GameId`.
    PreviewVideo(GameId),
    /// Pick a local theme music file for `GameId`.
    ThemeMusic(GameId),
    /// Pick a single audio file or folder for a collection.
    CollectionMusic(irori_services::CategoryRef),
    /// Pick a single audio file or folder for library-wide music.
    LibraryMusic,
}

impl FilePickerTarget {
    fn allows_folder(&self) -> bool {
        !matches!(self, Self::PreviewVideo(_))
    }

    fn is_audio_folder(&self) -> bool {
        matches!(
            self,
            Self::ThemeMusic(_) | Self::CollectionMusic(_) | Self::LibraryMusic
        )
    }

    fn file_extensions(&self) -> &'static [&'static str] {
        match self {
            Self::PreviewVideo(_) => irori_core::settings::VIDEO_EXTENSIONS,
            Self::ThemeMusic(_) | Self::CollectionMusic(_) | Self::LibraryMusic => {
                irori_core::settings::AUDIO_EXTENSIONS
            }
            _ => &[],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PickerRow {
    /// Remove the currently saved media path for this slot.
    Clear,
    /// Confirm the current folder (or save into the current folder) immediately.
    SelectCurrent,
    /// Open the OSK to edit the save filename (`FilePickerMode::SaveFile`).
    EditFilename,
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
    /// Select a matching file inside `current`.
    File { name: SharedString, path: PathBuf },
}

pub(crate) struct FilePickerState {
    pub title: SharedString,
    pub target: FilePickerTarget,
    pub mode: FilePickerMode,
    pub current: PathBuf,
    pub drives: Vec<DriveChoice>,
    pub subdirs: Vec<(SharedString, PathBuf)>,
    pub files: Vec<(SharedString, PathBuf)>,
    pub error: Option<SharedString>,
    pub osk: Option<crate::osk::OskState>,
    pub scroll: ScrollHandle,
    pub audio_count: usize,
    pub has_current: bool,
    pub loading: bool,
    pub ix: usize,
    _task: Option<Task<()>>,
}

/// Strip a configured file extension (case-insensitively) from a suggested name
/// so the 10-foot OSK edits only the stem without producing `.tar.zst-v2.tar.zst`.
pub(crate) fn strip_save_extension(name: &str, extension: &str) -> String {
    let lower = name.to_ascii_lowercase();
    let ext_lower = extension.to_ascii_lowercase();
    let stripped = if !ext_lower.is_empty() && lower.ends_with(&ext_lower) {
        let keep = name.len().saturating_sub(extension.len());
        name.get(..keep).unwrap_or(name)
    } else {
        name
    };
    stripped.trim_matches([' ', '.']).to_string()
}

impl FilePickerState {
    pub(crate) fn normalized_save_filename(&self) -> Option<String> {
        let FilePickerMode::SaveFile {
            filename,
            extension,
        } = &self.mode
        else {
            return None;
        };
        let stem_raw = strip_save_extension(filename.trim(), extension);
        let clean = irori_core::paths::sanitize(&stem_raw);
        let trimmed = clean.trim_matches(['_', ' ', '.']);
        let base = if trimmed.is_empty() {
            "backup"
        } else {
            trimmed
        };
        Some(format!("{base}{extension}"))
    }

    pub(crate) fn rows(&self) -> Vec<PickerRow> {
        let mut out = Vec::new();
        if self.has_current {
            out.push(PickerRow::Clear);
        }
        match &self.mode {
            FilePickerMode::Directory => {
                if self.target.allows_folder() {
                    out.push(PickerRow::SelectCurrent);
                }
            }
            FilePickerMode::SaveFile { .. } => {
                out.push(PickerRow::SelectCurrent);
                out.push(PickerRow::EditFilename);
            }
            FilePickerMode::OpenFile { .. } => {}
        }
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
        out.extend(self.files.iter().map(|(name, path)| PickerRow::File {
            name: name.clone(),
            path: path.clone(),
        }));
        out
    }
}

pub(crate) type DirEntryList = Vec<(String, PathBuf)>;

/// Read visible subdirectories and optionally matching files in `dir`, sorted
/// case-insensitively. Blocking.
pub(crate) fn list_dir_entries(
    dir: &Path,
    extensions: Option<&[&str]>,
) -> Result<(DirEntryList, DirEntryList), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut dirs: DirEntryList = Vec::new();
    let mut files: DirEntryList = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            dirs.push((name, path));
        } else if let Some(exts) = extensions
            && path.is_file()
        {
            let lower = name.to_ascii_lowercase();
            let matches = exts.iter().any(|ext| {
                if ext.starts_with('.') {
                    lower.ends_with(ext)
                } else {
                    path.extension()
                        .and_then(|x| x.to_str())
                        .is_some_and(|x| x.eq_ignore_ascii_case(ext))
                }
            });
            if matches {
                files.push((name, path));
            }
        }
    }
    dirs.sort_by_key(|(name, _)| name.to_ascii_lowercase());
    files.sort_by_key(|(name, _)| name.to_ascii_lowercase());
    Ok((dirs, files))
}

/// Read visible subdirectories of `dir`, sorted case-insensitively. Blocking.
#[cfg(test)]
pub(crate) fn list_subdirs(dir: &Path) -> DirEntryList {
    list_dir_entries(dir, None)
        .map(|(d, _)| d)
        .unwrap_or_default()
}

impl BigPictureView {
    pub(crate) fn open_file_picker(
        &mut self,
        title: SharedString,
        initial: PathBuf,
        target: FilePickerTarget,
        cx: &mut Context<Self>,
    ) {
        self.open_file_picker_with_mode(title, initial, target, FilePickerMode::Directory, cx);
    }

    pub(crate) fn open_file_picker_with_mode(
        &mut self,
        title: SharedString,
        initial: PathBuf,
        target: FilePickerTarget,
        mode: FilePickerMode,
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

        let mode = match mode {
            FilePickerMode::SaveFile {
                filename,
                extension,
            } => FilePickerMode::SaveFile {
                filename: strip_save_extension(&filename, extension),
                extension,
            },
            other => other,
        };
        let has_current = super::ambient::has_existing_media_target(&target, cx);
        self.file_picker = Some(FilePickerState {
            title,
            target,
            mode,
            current: start.clone(),
            drives: Vec::new(),
            subdirs: Vec::new(),
            files: Vec::new(),
            error: None,
            osk: None,
            scroll: ScrollHandle::new(),
            audio_count: 0,
            has_current,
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
        let extensions = self.file_picker.as_ref().and_then(|fp| match fp.mode {
            FilePickerMode::OpenFile { extensions } => Some(extensions),
            _ => None,
        });
        let target_exts = self
            .file_picker
            .as_ref()
            .map_or(&[][..], |fp| fp.target.file_extensions());
        let effective_exts = if !target_exts.is_empty() {
            Some(target_exts)
        } else {
            extensions
        };
        let b = irori_ui::backend(cx);
        let dir_clone = dir.clone();
        let task = irori_ui::run(cx, async move {
            b.spawn_blocking(move || {
                (
                    list_dir_entries(&dir_clone, effective_exts),
                    probe_configured.map(probe_drive_choices),
                )
            })
            .await
            .map_err(Into::into)
        });
        let ui_task = cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(fp) = &mut this.file_picker {
                    match res {
                        Ok((Ok((subdirs, files)), drives)) => {
                            fp.current = dir;
                            fp.audio_count = if fp.target.file_extensions().is_empty() {
                                0
                            } else {
                                files.len()
                            };
                            fp.subdirs = subdirs.into_iter().map(|(n, p)| (n.into(), p)).collect();
                            fp.files = files.into_iter().map(|(n, p)| (n.into(), p)).collect();
                            fp.error = None;
                            if let Some(drives) = drives {
                                fp.drives = drives;
                            }
                            fp.ix = 0;
                            fp.scroll.scroll_to_item(0);
                        }
                        Ok((Err(msg), drives)) => {
                            fp.current = dir;
                            fp.audio_count = 0;
                            fp.subdirs.clear();
                            fp.files.clear();
                            fp.error = Some(msg.into());
                            if let Some(drives) = drives {
                                fp.drives = drives;
                            }
                            fp.ix = 0;
                            fp.scroll.scroll_to_item(0);
                        }
                        Err(e) => {
                            fp.error = Some(format!("{e:#}").into());
                        }
                    }
                    fp.loading = false;
                    cx.notify();
                }
            });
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
        if self.file_picker.as_ref().is_some_and(|fp| fp.osk.is_some()) {
            self.osk_input(input, window, cx);
            return;
        }
        let Some(fp) = &mut self.file_picker else {
            self.overlay = None;
            return;
        };
        let rows = fp.rows();
        if let Some(next) = step_index(fp.ix, rows.len(), input) {
            fp.ix = next;
            fp.scroll.scroll_to_item(next);
        } else {
            match input {
                GamepadInput::Alt => match &fp.mode {
                    FilePickerMode::Directory
                        if fp.target.allows_folder()
                            && (!fp.target.is_audio_folder() || fp.audio_count > 0) =>
                    {
                        let (chosen, target) = (fp.current.clone(), fp.target.clone());
                        self.finish_file_picker(chosen, target, window, cx);
                    }
                    FilePickerMode::SaveFile { .. } => {
                        if let Some(name) = fp.normalized_save_filename() {
                            let (chosen, target) = (fp.current.join(name), fp.target.clone());
                            self.finish_file_picker(chosen, target, window, cx);
                        }
                    }
                    _ => {}
                },
                GamepadInput::Confirm => {
                    if let Some(row) = rows.get(fp.ix).cloned() {
                        self.activate_picker_row(row, window, cx);
                    }
                }
                GamepadInput::Back => {
                    let target = fp.target.clone();
                    self.file_picker = None;
                    self.restore_picker_parent(target);
                }
                _ => {}
            }
        }
        cx.notify();
    }

    fn restore_picker_parent(&mut self, target: FilePickerTarget) {
        self.overlay = match target {
            FilePickerTarget::InstallDir if self.install_sheet.is_some() => {
                Some(Overlay::InstallSheet { ix: 0 })
            }
            FilePickerTarget::BackupPrefix { .. } | FilePickerTarget::RestorePrefixDest { .. }
                if self.transfer_sheet.is_some() =>
            {
                Some(Overlay::TransferSheet)
            }
            FilePickerTarget::PreviewVideo(id) | FilePickerTarget::ThemeMusic(id) => {
                Some(Overlay::ManageGame { id, ix: 0 })
            }
            FilePickerTarget::CollectionMusic(_) | FilePickerTarget::LibraryMusic => {
                self.quick_tab = crate::quick_access::QuickTab::Audio;
                Some(Overlay::Menu { ix: 0 })
            }
            _ => None,
        };
    }

    fn clear_file_picker_target(&mut self, target: FilePickerTarget, cx: &mut Context<Self>) {
        self.file_picker = None;
        self.clear_media_picker_target(&target, cx);
        self.restore_picker_parent(target);
        cx.notify();
    }

    fn activate_picker_row(&mut self, row: PickerRow, window: &mut Window, cx: &mut Context<Self>) {
        match row {
            PickerRow::Clear => {
                if let Some(fp) = self.file_picker.as_ref() {
                    let target = fp.target.clone();
                    self.clear_file_picker_target(target, cx);
                }
            }
            PickerRow::SelectCurrent => {
                if let Some(fp) = self.file_picker.as_ref()
                    && (!fp.target.is_audio_folder() || fp.audio_count > 0)
                {
                    let chosen = match &fp.mode {
                        FilePickerMode::SaveFile { .. } => fp
                            .normalized_save_filename()
                            .map(|n| fp.current.join(n))
                            .unwrap_or_else(|| fp.current.clone()),
                        _ => fp.current.clone(),
                    };
                    let target = fp.target.clone();
                    self.finish_file_picker(chosen, target, window, cx);
                }
            }
            PickerRow::EditFilename => {
                if let Some(fp) = &mut self.file_picker {
                    fp.osk = Some(crate::osk::OskState::default());
                    cx.notify();
                }
            }
            PickerRow::Parent(p)
            | PickerRow::Drive { path: p, .. }
            | PickerRow::Subdir { path: p, .. } => self.load_picker_dir(p, None, cx),
            PickerRow::File { path, .. } => {
                if let Some(fp) = self.file_picker.as_ref() {
                    let target = fp.target.clone();
                    self.finish_file_picker(path, target, window, cx);
                }
            }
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
            FilePickerTarget::ExportGameSettings(id) => {
                self.overlay = None;
                self.run_bp_export_settings(id, chosen, window, cx);
            }
            FilePickerTarget::ImportGameSettings(id) => {
                self.overlay = None;
                self.run_bp_import_settings_file(id, chosen, window, cx);
            }
            FilePickerTarget::BackupPrefix {
                prefix,
                skip_install_dirs,
                skip_caches,
                stop_running,
            } => {
                self.transfer_sheet = None;
                self.overlay = None;
                self.run_bp_start_prefix_backup(
                    irori_services_backups::PrefixBackupRequest {
                        prefix,
                        dest_archive: chosen,
                        options: irori_services_backups::PrefixBackupOptions {
                            skip_install_dirs,
                            skip_caches,
                            ..Default::default()
                        },
                        stop_running,
                    },
                    window,
                    cx,
                );
            }
            FilePickerTarget::RestorePrefixArchive(id) => {
                self.open_bp_restore_prefix_preview(id, chosen, None, window, cx);
            }
            FilePickerTarget::RestorePrefixDest { id, archive } => {
                self.update_bp_restore_prefix_dest(id, archive, chosen, window, cx);
            }
            target @ (FilePickerTarget::PreviewVideo(_)
            | FilePickerTarget::ThemeMusic(_)
            | FilePickerTarget::CollectionMusic(_)
            | FilePickerTarget::LibraryMusic) => {
                self.finish_media_picker_target(chosen, target, cx);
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
                    PickerRow::Clear => (
                        "bp-fp-clear".into(),
                        IconName::Trash,
                        t("bigpicture.media.clear_current"),
                    ),
                    PickerRow::SelectCurrent => {
                        let label = if fp.target.is_audio_folder() {
                            if fp.audio_count == 0 {
                                t("bigpicture.media.no_audio_tracks")
                            } else {
                                let s = fp.audio_count.to_string();
                                let key = if fp.audio_count == 1 {
                                    "bigpicture.media.use_folder_one"
                                } else {
                                    "bigpicture.media.use_folder_other"
                                };
                                t_args(key, &[("count", s.as_str())])
                            }
                        } else if let Some(name) = fp.normalized_save_filename() {
                            t_args("bigpicture.picker.save_as", &[("name", &name)])
                        } else {
                            t("bigpicture.picker.select_folder")
                        };
                        ("bp-fp-select".into(), IconName::Check, label)
                    }
                    PickerRow::EditFilename => (
                        "bp-fp-filename".into(),
                        IconName::Pencil,
                        t_args(
                            "bigpicture.picker.edit_filename",
                            &[(
                                "name",
                                fp.normalized_save_filename().as_deref().unwrap_or(""),
                            )],
                        ),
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
                    PickerRow::File { name, .. } => (
                        format!("bp-fp-file-{i}").into(),
                        if matches!(fp.target, FilePickerTarget::PreviewVideo(_)) {
                            IconName::Video
                        } else if fp.target.is_audio_folder() {
                            IconName::Music
                        } else {
                            IconName::FileArchive
                        },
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

        let footer_text = match &fp.mode {
            FilePickerMode::OpenFile { .. } => t_args(
                "bigpicture.picker.count_files_folders",
                &[
                    ("files", fp.files.len().to_string().as_str()),
                    ("folders", fp.subdirs.len().to_string().as_str()),
                ],
            ),
            _ => t_args(
                "bigpicture.picker.count",
                &[("count", fp.subdirs.len().to_string().as_str())],
            ),
        };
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
                .min_w_0()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_2xl()
                        .font_bold()
                        .truncate()
                        .child(fp.title.clone()),
                )
                .when(fp.loading, |d| {
                    d.child(div().flex_shrink_0().child(Spinner::new()))
                }),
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
        .when_some(fp.error.clone(), |d, err| {
            d.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_xs()
                    .text_color(c.danger)
                    .truncate()
                    .child(err),
            )
        })
        .child(
            v_flex()
                .id("bp-fp-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&fp.scroll)
                .gap_1()
                .children(row_els),
        )
        .child(bp_muted_xs(footer_text, c));

        bp_centered_overlay("bp-file-picker-in", dialog.into_any_element())
    }
}

#[cfg(test)]
mod tests;
