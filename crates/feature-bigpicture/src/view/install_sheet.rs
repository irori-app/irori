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
use irori_ui::motion::fade_in;

use super::file_picker::FilePickerTarget;
use super::{BigPictureView, Colors, Overlay};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::model::{default_platform, install_platforms};

#[derive(Debug, Clone)]
pub(crate) struct DriveChoice {
    pub(crate) label: SharedString,
    pub(crate) path: PathBuf,
    pub(crate) free: Option<u64>,
}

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
            .map(|d| d.path.clone())
            .unwrap_or_else(|| irori_core::paths::expand_home("~"))
    }

    pub(crate) fn set_custom_path(&mut self, path: PathBuf) {
        if let Some(ix) = self.drives.iter().position(|d| d.path == path) {
            self.drive_ix = ix;
        } else {
            self.drives.push(DriveChoice {
                label: SharedString::from(path.display().to_string()),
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
            for i in 0..info.dlcs.len() {
                rows.push(InstallRow::Dlc(i));
            }
        }
        rows.push(InstallRow::ImportExisting);
        rows
    }

    pub(crate) fn build_request(&self) -> (InstallRequest, u64) {
        let dir = self.current_path();
        if let Some(info) = &self.info {
            let mut req = InstallRequest::with_defaults(info, &dir, self.platform);
            req.dlcs = self.selected_dlcs.iter().cloned().collect();
            if let Some(lang) = info.languages.get(self.language_ix) {
                req.language = Some(lang.clone());
            }
            if let Some(branch) = info.branches.get(self.branch_ix) {
                req.branch = Some(branch.clone());
            }
            (req, info.download_size)
        } else {
            (
                InstallRequest {
                    path: dir,
                    platform: self.platform,
                    ..Default::default()
                },
                0,
            )
        }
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
        let app = models(cx).settings.read(cx).app.clone();
        let default_dir = irori_core::paths::expand_home(&app.install_folder(id.runner));
        let mut configured = vec![default_dir.clone()];
        for f in &app.library_folders {
            let p = irori_core::paths::expand_home(&f.path);
            if !configured.contains(&p) {
                configured.push(p);
            }
        }
        let initial_drives = configured
            .iter()
            .map(|p| DriveChoice {
                label: SharedString::from(p.display().to_string()),
                path: p.clone(),
                free: None,
            })
            .collect();

        self.install_sheet = Some(InstallSheetState {
            game,
            platform: chosen_platform,
            platforms,
            drives: initial_drives,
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
        let task = irori_ui::run(cx, async move {
            let probe_handle = b.spawn_blocking(move || {
                let probe = irori_services::drives::probe_install_drives(&configured);
                let mut out = Vec::new();
                for (ix, path) in configured.into_iter().enumerate() {
                    let label = probe
                        .configured_labels
                        .get(ix)
                        .and_then(|l| l.clone())
                        .unwrap_or_else(|| path.display().to_string());
                    let free = probe
                        .configured_space
                        .get(ix)
                        .and_then(|s| s.map(|(f, _)| f));
                    out.push(DriveChoice {
                        label: SharedString::from(label),
                        path,
                        free,
                    });
                }
                for extra in probe.extras {
                    out.push(DriveChoice {
                        label: SharedString::from(extra.disk_label),
                        path: PathBuf::from(extra.suggested_base),
                        free: Some(extra.free),
                    });
                }
                out
            });
            let info_res = if let Some(store) = b.store(id.runner) {
                store
                    .install_info(
                        &id.app_name,
                        platform,
                        &irori_core::InstallInfoQuery::default(),
                    )
                    .await
                    .map(Some)
            } else {
                Ok(None)
            };
            let drives = probe_handle.await.unwrap_or_default();
            Ok((drives, info_res))
        });

        let ui_task = cx.spawn(async move |this, cx| {
            if let Ok((drives, info_res)) = task.await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(sheet) = &mut this.install_sheet {
                        if !drives.is_empty() {
                            sheet.drives = drives;
                            sheet.drive_ix =
                                sheet.drive_ix.min(sheet.drives.len().saturating_sub(1));
                        }
                        match info_res {
                            Ok(info) => {
                                sheet.info = info;
                                sheet.error = None;
                            }
                            Err(e) => {
                                sheet.error = Some(SharedString::from(format!("{e:#}")));
                            }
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
        let last = rows.len().saturating_sub(1);
        let ix = ix.min(last);
        match input {
            GamepadInput::Up => {
                self.overlay = Some(Overlay::InstallSheet {
                    ix: ix.saturating_sub(1),
                });
            }
            GamepadInput::Down => {
                self.overlay = Some(Overlay::InstallSheet {
                    ix: (ix + 1).min(last),
                });
            }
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
        cx.notify();
    }

    pub(crate) fn apply_install_choice(
        &mut self,
        row: crate::view::picker::InstallChoiceRow,
        ix: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(sheet) = &mut self.install_sheet else {
            return;
        };
        match row {
            crate::view::picker::InstallChoiceRow::Platform => {
                if let Some(&next) = sheet.platforms.get(ix)
                    && next != sheet.platform
                {
                    sheet.platform = next;
                    let id = sheet.game.id();
                    let configured: Vec<PathBuf> =
                        sheet.drives.iter().map(|d| d.path.clone()).collect();
                    self.load_install_sheet_info(id, next, configured, cx);
                }
            }
            crate::view::picker::InstallChoiceRow::Language => {
                if let Some(info) = &sheet.info
                    && ix < info.languages.len()
                {
                    sheet.language_ix = ix;
                }
            }
            crate::view::picker::InstallChoiceRow::Branch => {
                if let Some(info) = &sheet.info
                    && ix < info.branches.len()
                {
                    sheet.branch_ix = ix;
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
                    let id = sheet.game.id();
                    let title = sheet.game.title.clone();
                    irori_ui::backend(cx).enqueue_install(id, title, req, size);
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
                    let initial = sheet.current_path();
                    let id = sheet.game.id();
                    let platform = sheet.platform;
                    self.open_file_picker(
                        t("bigpicture.manage.import"),
                        initial,
                        FilePickerTarget::ImportGame(id, platform),
                        cx,
                    );
                }
            }
            InstallRow::Platform => {
                if self
                    .install_sheet
                    .as_ref()
                    .is_some_and(|s| s.platforms.len() > 1)
                {
                    self.open_picker(
                        crate::view::picker::PickerKind::InstallChoice {
                            row: crate::view::picker::InstallChoiceRow::Platform,
                        },
                        cx,
                    );
                }
            }
            InstallRow::Language => {
                if self
                    .install_sheet
                    .as_ref()
                    .and_then(|s| s.info.as_ref())
                    .is_some_and(|inf| inf.languages.len() > 1)
                {
                    self.open_picker(
                        crate::view::picker::PickerKind::InstallChoice {
                            row: crate::view::picker::InstallChoiceRow::Language,
                        },
                        cx,
                    );
                }
            }
            InstallRow::Branch => {
                if self
                    .install_sheet
                    .as_ref()
                    .and_then(|s| s.info.as_ref())
                    .is_some_and(|inf| inf.branches.len() > 1)
                {
                    self.open_picker(
                        crate::view::picker::PickerKind::InstallChoice {
                            row: crate::view::picker::InstallChoiceRow::Branch,
                        },
                        cx,
                    );
                }
            }
            InstallRow::Dlc(i) => {
                if let Some(sheet) = &mut self.install_sheet
                    && let Some(dlc) = sheet.info.as_ref().and_then(|inf| inf.dlcs.get(i))
                {
                    if sheet.selected_dlcs.contains(&dlc.app_name) {
                        sheet.selected_dlcs.remove(&dlc.app_name);
                    } else {
                        sheet.selected_dlcs.insert(dlc.app_name.clone());
                    }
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

        let row_els: Vec<AnyElement> = rows
            .into_iter()
            .enumerate()
            .map(|(i, row)| {
                let (id, icon, label) = match &row {
                    InstallRow::Confirm => (
                        SharedString::from("bp-inst-confirm"),
                        IconName::Download,
                        t("bigpicture.action.install"),
                    ),
                    InstallRow::Folder => {
                        let drive = sheet.drives.get(sheet.drive_ix);
                        let val = match drive {
                            Some(d) => match d.free {
                                Some(f) => {
                                    format!("{} ({})", d.label, irori_core::util::format_bytes(f))
                                }
                                None => d.label.to_string(),
                            },
                            None => sheet.current_path().display().to_string(),
                        };
                        (
                            SharedString::from("bp-inst-folder"),
                            IconName::HardDrive,
                            t_args("bigpicture.install.folder", &[("value", val.as_str())]),
                        )
                    }
                    InstallRow::Platform => (
                        SharedString::from("bp-inst-platform"),
                        IconName::Monitor,
                        t_args(
                            "bigpicture.install.platform",
                            &[("value", sheet.platform.label())],
                        ),
                    ),
                    InstallRow::Language => {
                        let lang = sheet
                            .info
                            .as_ref()
                            .and_then(|inf| inf.languages.get(sheet.language_ix))
                            .map(String::as_str)
                            .unwrap_or("Default");
                        (
                            SharedString::from("bp-inst-lang"),
                            IconName::Globe,
                            t_args("bigpicture.install.language", &[("value", lang)]),
                        )
                    }
                    InstallRow::Branch => {
                        let br = sheet
                            .info
                            .as_ref()
                            .and_then(|inf| inf.branches.get(sheet.branch_ix))
                            .map(String::as_str)
                            .unwrap_or("Default");
                        (
                            SharedString::from("bp-inst-branch"),
                            IconName::Layers,
                            t_args("bigpicture.install.branch", &[("value", br)]),
                        )
                    }
                    InstallRow::Dlc(dlc_ix) => {
                        let dlc = sheet.info.as_ref().and_then(|inf| inf.dlcs.get(*dlc_ix));
                        let name = dlc.map(|d| d.title.as_str()).unwrap_or("DLC");
                        let on = dlc.is_some_and(|d| sheet.selected_dlcs.contains(&d.app_name));
                        let state = t(if on {
                            "bigpicture.toggle.on"
                        } else {
                            "bigpicture.toggle.off"
                        });
                        (
                            SharedString::from(format!("bp-inst-dlc-{dlc_ix}")),
                            if on { IconName::Check } else { IconName::Plus },
                            SharedString::from(format!("{name}: {state}")),
                        )
                    }
                    InstallRow::ImportExisting => (
                        SharedString::from("bp-inst-import"),
                        IconName::FolderOpen,
                        t("bigpicture.manage.import"),
                    ),
                };
                Self::overlay_row(
                    id,
                    icon,
                    label,
                    i == ix,
                    false,
                    false,
                    c,
                    move |this, window, cx| {
                        this.overlay = Some(Overlay::InstallSheet { ix: i });
                        this.activate_install_row(row.clone(), window, cx);
                    },
                    cx,
                )
            })
            .collect();

        let dialog = v_flex()
            .id("bp-install-sheet")
            .role(Role::Dialog)
            .aria_label(sheet.game.title.clone())
            .w(rems(42.0))
            .max_w(rems(m.width - 2.0 * m.gutter))
            .max_h(rems((m.height - 6.0).max(20.0)))
            .p_6()
            .gap_4()
            .rounded(c.radius_lg)
            .bg(c.popover)
            .border_1()
            .border_color(c.border)
            .shadow_lg()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_2xl()
                            .font_bold()
                            .child(sheet.game.title.clone()),
                    )
                    .when(sheet.loading, |d| d.child(Spinner::new()))
                    .when_some(size_note, |d, note| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .px_2p5()
                                .py_0p5()
                                .rounded_full()
                                .bg(c.foreground.opacity(0.08))
                                .text_sm()
                                .text_color(c.muted_foreground)
                                .child(note),
                        )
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

        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(fade_in("bp-install-sheet-in", dialog))
            .into_any_element()
    }
}
