//! Full 10-foot Install Sheet (`Overlay::InstallSheet`): drive/folder selection
//! with free space, platform, language, branch, optional DLC toggles, and
//! importing an existing folder via the 10-foot File Picker.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Task, Window, div, rems,
};
use irori_core::{GameId, GameInfo, InstallInfo, InstallPlatform, InstallRequest};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::file_picker::{
    DriveChoice, FilePickerTarget, configured_install_folders, probe_drive_choices_with_extras,
};
use super::overlay::step_index;
use super::row_helpers::{bp_centered_overlay, bp_trunc};
use super::tab_rail::{bp_neutral_pill, bp_sheet_box};
use super::{BigPictureView, Colors, Overlay, PickerKind};
use crate::layout::Metrics;
use crate::model::{default_platform, install_platforms};
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::types::InstallChoiceRow;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum InstallRow {
    Confirm,
    Folder,
    Platform,
    Language,
    Branch,
    Dlc(usize),
    ImportExisting,
}

pub(crate) struct InstallSheetState {
    pub(crate) game: Arc<GameInfo>,
    pub(crate) platform: InstallPlatform,
    pub(crate) platforms: Vec<InstallPlatform>,
    pub(crate) drives: Vec<DriveChoice>,
    pub(crate) drive_ix: usize,
    pub(crate) info: Option<InstallInfo>,
    pub(crate) language_ix: usize,
    pub(crate) branch_ix: usize,
    pub(crate) selected_dlcs: HashSet<String>,
    pub(crate) loading: bool,
    pub(crate) error: Option<SharedString>,
    _task: Option<Task<()>>,
}

impl InstallSheetState {
    pub(crate) fn current_path(&self) -> PathBuf {
        self.drives
            .get(self.drive_ix)
            .map_or_else(|| irori_core::paths::expand_home("~"), |d| d.path.clone())
    }

    pub(crate) fn set_custom_path(&mut self, path: PathBuf) {
        if let Some(ix) = self.drives.iter().position(|d| d.path == path) {
            self.drive_ix = ix;
        } else {
            self.drives.push(DriveChoice {
                label: path.display().to_string().into(),
                path,
                free: None,
            });
            self.drive_ix = self.drives.len().saturating_sub(1);
        }
    }

    pub(crate) fn rows(&self) -> Vec<InstallRow> {
        let mut rows = vec![InstallRow::Confirm, InstallRow::Folder];
        if self.platforms.len() > 1 {
            rows.push(InstallRow::Platform);
        }
        if let Some(info) = &self.info {
            if info.languages.len() > 1 {
                rows.push(InstallRow::Language);
            }
            if info.branches.len() > 1 {
                rows.push(InstallRow::Branch);
            }
            rows.extend((0..info.dlcs.len()).map(InstallRow::Dlc));
        }
        rows.push(InstallRow::ImportExisting);
        rows
    }

    pub(crate) fn build_request(&self) -> (InstallRequest, u64) {
        let dir = self.current_path();
        let Some(info) = &self.info else {
            return (
                InstallRequest {
                    path: dir,
                    platform: self.platform,
                    ..Default::default()
                },
                0,
            );
        };
        let mut req = InstallRequest::with_defaults(info, &dir, self.platform);
        req.dlcs = self.selected_dlcs.iter().cloned().collect();
        req.language = info.languages.get(self.language_ix).cloned();
        req.branch = info.branches.get(self.branch_ix).cloned();
        (req, info.download_size)
    }
}

impl BigPictureView {
    pub(crate) fn open_install_sheet(
        &mut self,
        game: Arc<GameInfo>,
        platform: Option<InstallPlatform>,
        cx: &mut Context<Self>,
    ) {
        let id = game.id();
        let chosen_platform = platform.unwrap_or_else(|| default_platform(&game));
        let platforms = install_platforms(&game);
        let configured = if id.runner == irori_core::Runner::Steam {
            let steam_libs = irori_ui::store_ports::steam_port(cx)
                .map(|p| p.steam_library_folders())
                .unwrap_or_default();
            if steam_libs.is_empty() {
                vec![irori_core::paths::expand_home(
                    &models(cx).settings.read(cx).app.install_folder(&id.runner),
                )]
            } else {
                steam_libs
            }
        } else {
            let default_dir = irori_core::paths::expand_home(
                &models(cx).settings.read(cx).app.install_folder(&id.runner),
            );
            configured_install_folders(default_dir, cx)
        };
        let drives = configured
            .iter()
            .map(|p| DriveChoice {
                label: p.display().to_string().into(),
                path: p.clone(),
                free: None,
            })
            .collect();

        self.install_sheet = Some(InstallSheetState {
            game,
            platform: chosen_platform,
            platforms,
            drives,
            drive_ix: 0,
            info: None,
            language_ix: 0,
            branch_ix: 0,
            selected_dlcs: HashSet::new(),
            loading: true,
            error: None,
            _task: None,
        });
        self.overlay = Some(Overlay::InstallSheet { ix: 0 });
        self.load_install_sheet_info(id, chosen_platform, configured, cx);
        cx.notify();
    }

    fn load_install_sheet_info(
        &mut self,
        id: GameId,
        platform: InstallPlatform,
        configured: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        let include_extras = id.runner != irori_core::Runner::Steam;
        let task = irori_ui::run(cx, async move {
            let probe_handle = b.spawn_blocking(move || {
                probe_drive_choices_with_extras(configured, include_extras)
            });
            let info_res = match b.store(&id.runner) {
                Some(store) => store
                    .install_info(
                        &id.app_name,
                        platform,
                        &irori_core::InstallInfoQuery::default(),
                    )
                    .await
                    .map(Some),
                None => Ok(None),
            };
            Ok((probe_handle.await.unwrap_or_default(), info_res))
        });

        let ui_task = cx.spawn(async move |this, cx| {
            if let Ok((drives, info_res)) = task.await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(sheet) = &mut this.install_sheet {
                        let user_changed = sheet.drive_ix != 0;
                        if !drives.is_empty() {
                            sheet.drives = drives;
                            sheet.drive_ix =
                                sheet.drive_ix.min(sheet.drives.len().saturating_sub(1));
                        }
                        match info_res {
                            Ok(info) => {
                                if !user_changed
                                    && let Some(default_dir) = info
                                        .as_ref()
                                        .and_then(|i| i.default_install_dir.as_ref())
                                        .filter(|p| !p.as_os_str().is_empty())
                                {
                                    sheet.set_custom_path(default_dir.clone());
                                }
                                sheet.info = info;
                                sheet.error = None;
                            }
                            Err(e) => sheet.error = Some(format!("{e:#}").into()),
                        }
                        sheet.loading = false;
                        cx.notify();
                    }
                });
            }
        });
        if let Some(sheet) = &mut self.install_sheet {
            sheet.loading = true;
            sheet._task = Some(ui_task);
        }
    }

    pub(crate) fn install_sheet_input(
        &mut self,
        ix: usize,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sheet) = &mut self.install_sheet else {
            self.overlay = None;
            return;
        };
        let rows = sheet.rows();
        let ix = ix.min(rows.len().saturating_sub(1));
        if let Some(next) = step_index(ix, rows.len(), input) {
            self.overlay = Some(Overlay::InstallSheet { ix: next });
        } else {
            match input {
                GamepadInput::Confirm | GamepadInput::Alt => {
                    if let Some(row) = rows.get(ix).cloned() {
                        self.activate_install_row(row, window, cx);
                    }
                }
                GamepadInput::Back | GamepadInput::Menu => {
                    self.install_sheet = None;
                    self.overlay = None;
                }
                _ => {}
            }
        }
        cx.notify();
    }

    pub(crate) fn apply_install_choice(
        &mut self,
        row: InstallChoiceRow,
        ix: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(sheet) = &mut self.install_sheet else {
            return;
        };
        match row {
            InstallChoiceRow::Platform => {
                if let Some(&next) = sheet.platforms.get(ix)
                    && next != sheet.platform
                {
                    sheet.platform = next;
                    let id = sheet.game.id();
                    let configured = sheet.drives.iter().map(|d| d.path.clone()).collect();
                    self.load_install_sheet_info(id, next, configured, cx);
                }
            }
            InstallChoiceRow::Language | InstallChoiceRow::Branch => {
                if let Some(inf) = &sheet.info {
                    let (len, slot) = if matches!(row, InstallChoiceRow::Language) {
                        (inf.languages.len(), &mut sheet.language_ix)
                    } else {
                        (inf.branches.len(), &mut sheet.branch_ix)
                    };
                    if ix < len {
                        *slot = ix;
                    }
                }
            }
        }
        cx.notify();
    }

    fn activate_install_row(
        &mut self,
        row: InstallRow,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match row {
            InstallRow::Confirm => {
                if let Some(sheet) = self.install_sheet.take() {
                    let (req, size) = sheet.build_request();
                    irori_ui::backend(cx).enqueue_install(
                        sheet.game.id(),
                        sheet.game.title.clone(),
                        req,
                        size,
                    );
                    self.overlay = None;
                    cx.notify();
                }
            }
            InstallRow::Folder => {
                let initial = self
                    .install_sheet
                    .as_ref()
                    .map(InstallSheetState::current_path)
                    .unwrap_or_default();
                self.open_file_picker(
                    t("bigpicture.install.pick_folder"),
                    initial,
                    FilePickerTarget::InstallDir,
                    cx,
                );
            }
            InstallRow::ImportExisting => {
                if let Some(sheet) = self.install_sheet.take() {
                    self.open_file_picker(
                        t("bigpicture.manage.import"),
                        sheet.current_path(),
                        FilePickerTarget::ImportGame(sheet.game.id(), sheet.platform),
                        cx,
                    );
                }
            }
            InstallRow::Platform | InstallRow::Language | InstallRow::Branch => {
                let Some(sheet) = self.install_sheet.as_ref() else {
                    return;
                };
                let (choice, count) = match row {
                    InstallRow::Platform => (InstallChoiceRow::Platform, sheet.platforms.len()),
                    InstallRow::Language => (
                        InstallChoiceRow::Language,
                        sheet.info.as_ref().map_or(0, |i| i.languages.len()),
                    ),
                    _ => (
                        InstallChoiceRow::Branch,
                        sheet.info.as_ref().map_or(0, |i| i.branches.len()),
                    ),
                };
                if count > 1 {
                    self.open_picker(PickerKind::InstallChoice { row: choice }, cx);
                }
            }
            InstallRow::Dlc(i) => {
                if let Some(sheet) = &mut self.install_sheet
                    && let Some(dlc) = sheet.info.as_ref().and_then(|inf| inf.dlcs.get(i))
                    && !sheet.selected_dlcs.remove(&dlc.app_name)
                {
                    sheet.selected_dlcs.insert(dlc.app_name.clone());
                }
            }
        }
    }

    pub(crate) fn render_install_sheet(
        &self,
        ix: usize,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(sheet) = &self.install_sheet else {
            return div().into_any_element();
        };
        let rows = sheet.rows();
        let ix = ix.min(rows.len().saturating_sub(1));
        let size_note = sheet.info.as_ref().and_then(|inf| {
            (inf.download_size > 0 || inf.disk_size > 0).then(|| {
                let dl = irori_core::util::format_bytes(inf.download_size);
                let disk = irori_core::util::format_bytes(inf.disk_size.max(inf.download_size));
                SharedString::from(format!("{dl} · {disk}"))
            })
        });

        let info_val = |get: fn(&InstallInfo) -> &[String], idx: usize| {
            sheet
                .info
                .as_ref()
                .and_then(|inf| get(inf).get(idx))
                .map_or("Default", String::as_str)
        };
        let row_els: Vec<AnyElement> = rows
            .into_iter()
            .enumerate()
            .map(|(i, row)| {
                let (id, icon, label): (SharedString, IconName, SharedString) = match &row {
                    InstallRow::Confirm => (
                        "bp-inst-confirm".into(),
                        IconName::Download,
                        t("bigpicture.action.install"),
                    ),
                    InstallRow::Folder => {
                        let val = sheet.drives.get(sheet.drive_ix).map_or_else(
                            || sheet.current_path().display().to_string(),
                            |d| match d.free {
                                Some(f) => {
                                    format!("{} ({})", d.label, irori_core::util::format_bytes(f))
                                }
                                None => d.label.to_string(),
                            },
                        );
                        (
                            "bp-inst-folder".into(),
                            IconName::HardDrive,
                            t_args("bigpicture.install.folder", &[("value", val.as_str())]),
                        )
                    }
                    InstallRow::Platform => (
                        "bp-inst-platform".into(),
                        IconName::Monitor,
                        t_args(
                            "bigpicture.install.platform",
                            &[("value", sheet.platform.label())],
                        ),
                    ),
                    InstallRow::Language => (
                        "bp-inst-lang".into(),
                        IconName::Globe,
                        t_args(
                            "bigpicture.install.language",
                            &[("value", info_val(|i| &i.languages, sheet.language_ix))],
                        ),
                    ),
                    InstallRow::Branch => (
                        "bp-inst-branch".into(),
                        IconName::Layers,
                        t_args(
                            "bigpicture.install.branch",
                            &[("value", info_val(|i| &i.branches, sheet.branch_ix))],
                        ),
                    ),
                    InstallRow::Dlc(dlc_ix) => {
                        let dlc = sheet.info.as_ref().and_then(|inf| inf.dlcs.get(*dlc_ix));
                        let name = dlc.map_or("DLC", |d| d.title.as_str());
                        let on = dlc.is_some_and(|d| sheet.selected_dlcs.contains(&d.app_name));
                        let state = t(if on {
                            "bigpicture.toggle.on"
                        } else {
                            "bigpicture.toggle.off"
                        });
                        (
                            format!("bp-inst-dlc-{dlc_ix}").into(),
                            if on { IconName::Check } else { IconName::Plus },
                            format!("{name}: {state}").into(),
                        )
                    }
                    InstallRow::ImportExisting => (
                        "bp-inst-import".into(),
                        IconName::FolderOpen,
                        t("bigpicture.manage.import"),
                    ),
                };
                Self::simple_row(
                    id,
                    icon,
                    label,
                    i == ix,
                    c,
                    move |this, window, cx| {
                        this.overlay = Some(Overlay::InstallSheet { ix: i });
                        this.activate_install_row(row.clone(), window, cx);
                    },
                    cx,
                )
            })
            .collect();

        let dialog = bp_sheet_box(
            "bp-install-sheet",
            Role::Dialog,
            sheet.game.title.clone().into(),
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
                .child(
                    bp_trunc(sheet.game.title.clone().into(), c.foreground)
                        .text_2xl()
                        .font_bold(),
                )
                .when(sheet.loading, |d| d.child(Spinner::new()))
                .when_some(size_note, |d, note| {
                    d.child(bp_neutral_pill(note, c).flex_shrink_0())
                }),
        )
        .when_some(sheet.error.clone(), |d, err| {
            d.child(div().text_sm().text_color(c.danger).child(err))
        })
        .child(
            v_flex()
                .id("bp-inst-rows")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap_1p5()
                .children(row_els),
        );

        bp_centered_overlay("bp-install-sheet-in", dialog.into_any_element())
    }
}
