//! 10-foot Manage Game Hub (`Overlay::ManageGame`): Play Status, Verify/Repair,
//! Move install, Import existing folder, Uninstall via external client,
//! Diagnostics, and Mod Store.

use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt as _, v_flex};
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::{ClientAction, GameId, Runner};
use irori_services::PlayStatus;
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::fade_in;

use super::file_picker::FilePickerTarget;
use super::{BigPictureView, Colors, Overlay};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::model::default_platform;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ManageRow {
    PlayStatus,
    BackupSaves,
    Repair,
    MoveInstall,
    ImportExisting,
    ClientUninstall,
    Diagnostics,
    Mods,
}

pub(crate) fn step_play_status(current: Option<PlayStatus>, step: isize) -> Option<PlayStatus> {
    let mut slots: Vec<Option<PlayStatus>> = vec![None];
    slots.extend(PlayStatus::ALL.into_iter().map(Some));
    let ix = slots.iter().position(|s| *s == current).unwrap_or(0) as isize;
    let len = slots.len() as isize;
    slots[(ix + step).rem_euclid(len) as usize]
}

impl BigPictureView {
    pub(crate) fn open_manage_sheet(&mut self, id: GameId, cx: &mut Context<Self>) {
        self.overlay = Some(Overlay::ManageGame { id, ix: 0 });
        cx.notify();
    }

    pub(crate) fn manage_rows(&self, id: &GameId, cx: &App) -> Vec<ManageRow> {
        let Some(game) = self.find_game(id) else {
            return vec![ManageRow::PlayStatus];
        };
        let managed = irori_ui::backend(cx).store_manages_installs(id.runner);
        let playing = irori_ui::models(cx).statuses.read(cx).is_playing(id);
        let mut rows = vec![ManageRow::PlayStatus];
        if game.is_installed && !playing {
            rows.push(ManageRow::BackupSaves);
            if managed && !matches!(id.runner, Runner::Sideload | Runner::Emulation) {
                rows.push(ManageRow::Repair);
                rows.push(ManageRow::MoveInstall);
            } else if !managed && matches!(id.runner, Runner::Steam | Runner::Launchers) {
                rows.push(ManageRow::Repair);
                rows.push(ManageRow::ClientUninstall);
            }
        } else if !game.is_installed
            && managed
            && !matches!(id.runner, Runner::Sideload | Runner::Emulation)
        {
            rows.push(ManageRow::ImportExisting);
        }
        if game.is_installed {
            rows.push(ManageRow::Diagnostics);
            rows.push(ManageRow::Mods);
        }
        rows
    }

    pub(crate) fn manage_sheet_input(
        &mut self,
        id: GameId,
        ix: usize,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = self.manage_rows(&id, cx);
        let last = rows.len().saturating_sub(1);
        let ix = ix.min(last);
        match input {
            GamepadInput::Up => {
                self.overlay = Some(Overlay::ManageGame {
                    id,
                    ix: ix.saturating_sub(1),
                });
            }
            GamepadInput::Down => {
                self.overlay = Some(Overlay::ManageGame {
                    id,
                    ix: (ix + 1).min(last),
                });
            }
            GamepadInput::Left | GamepadInput::Right
                if rows.get(ix) == Some(&ManageRow::PlayStatus) =>
            {
                let step = if input == GamepadInput::Right { 1 } else { -1 };
                let next = step_play_status(irori_ui::play_status::of(&id, cx), step);
                irori_ui::play_status::set(&id, next, cx);
            }
            GamepadInput::Confirm | GamepadInput::Alt => {
                if let Some(&row) = rows.get(ix) {
                    self.activate_manage_row(id, row, window, cx);
                }
            }
            GamepadInput::Back | GamepadInput::Menu => self.overlay = None,
            _ => {}
        }
        cx.notify();
    }

    fn activate_manage_row(
        &mut self,
        id: GameId,
        row: ManageRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match row {
            ManageRow::PlayStatus => {
                let next = step_play_status(irori_ui::play_status::of(&id, cx), 1);
                irori_ui::play_status::set(&id, next, cx);
            }
            ManageRow::BackupSaves => {
                self.overlay = None;
                self.run_ludusavi_backup(id, window, cx);
            }
            ManageRow::Repair => {
                self.overlay = None;
                let managed = irori_ui::backend(cx).store_manages_installs(id.runner);
                if managed {
                    self.repair_game(id, window, cx);
                } else {
                    self.run_client_action(id, ClientAction::Verify, window, cx);
                }
            }
            ManageRow::MoveInstall => {
                let initial = irori_core::paths::expand_home(
                    &irori_ui::models(cx)
                        .settings
                        .read(cx)
                        .app
                        .install_folder(id.runner),
                );
                self.open_file_picker(
                    t("bigpicture.manage.move"),
                    initial,
                    FilePickerTarget::MoveInstall(id),
                    cx,
                );
            }
            ManageRow::ImportExisting => {
                let platform = self
                    .find_game(&id)
                    .map(|g| default_platform(g))
                    .unwrap_or(irori_core::InstallPlatform::Windows);
                let initial = irori_core::paths::expand_home(
                    &irori_ui::models(cx)
                        .settings
                        .read(cx)
                        .app
                        .install_folder(id.runner),
                );
                self.open_file_picker(
                    t("bigpicture.manage.import"),
                    initial,
                    FilePickerTarget::ImportGame(id, platform),
                    cx,
                );
            }
            ManageRow::ClientUninstall => {
                self.open_uninstall_sheet(id, cx);
            }
            ManageRow::Diagnostics => {
                self.overlay = None;
                irori_ui::hooks::open_diagnostics(id, window, cx);
            }
            ManageRow::Mods => {
                self.open_mod_store(Some(id), cx);
            }
        }
    }

    pub(crate) fn render_manage_sheet(
        &self,
        id: GameId,
        ix: usize,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = self
            .find_game(&id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| id.app_name.to_string());
        let rows = self.manage_rows(&id, cx);
        let ix = ix.min(rows.len().saturating_sub(1));

        let row_els: Vec<AnyElement> = rows
            .into_iter()
            .enumerate()
            .map(|(i, row)| {
                let (row_id, icon, label, danger) = match row {
                    ManageRow::PlayStatus => {
                        let status = irori_ui::play_status::of(&id, cx);
                        let val = match status {
                            Some(s) => irori_ui::play_status::label(s),
                            None => t("bigpicture.overlay.no_status"),
                        };
                        (
                            "bp-mng-status",
                            status
                                .map(irori_ui::play_status::icon)
                                .unwrap_or(IconName::Bookmark),
                            t_args("bigpicture.manage.status", &[("value", val.as_str())]),
                            false,
                        )
                    }
                    ManageRow::BackupSaves => (
                        "bp-mng-backup-saves",
                        IconName::Save,
                        t("bigpicture.manage.backup_saves"),
                        false,
                    ),
                    ManageRow::Repair => (
                        "bp-mng-repair",
                        IconName::Wrench,
                        t("bigpicture.manage.repair"),
                        false,
                    ),
                    ManageRow::MoveInstall => (
                        "bp-mng-move",
                        IconName::HardDrive,
                        t("bigpicture.manage.move"),
                        false,
                    ),
                    ManageRow::ImportExisting => (
                        "bp-mng-import",
                        IconName::FolderOpen,
                        t("bigpicture.manage.import"),
                        false,
                    ),
                    ManageRow::ClientUninstall => (
                        "bp-mng-client-uninstall",
                        IconName::Trash,
                        t("bigpicture.action.uninstall"),
                        true,
                    ),
                    ManageRow::Diagnostics => (
                        "bp-mng-diagnostics",
                        IconName::Stethoscope,
                        t("bigpicture.manage.diagnostics"),
                        false,
                    ),
                    ManageRow::Mods => (
                        "bp-mng-mods",
                        IconName::Layers,
                        t("bigpicture.manage.mods"),
                        false,
                    ),
                };
                let click_id = id.clone();
                Self::overlay_row(
                    SharedString::from(row_id),
                    icon,
                    label,
                    i == ix,
                    danger,
                    false,
                    c,
                    move |this, window, cx| {
                        this.overlay = Some(Overlay::ManageGame {
                            id: click_id.clone(),
                            ix: i,
                        });
                        this.activate_manage_row(click_id.clone(), row, window, cx);
                    },
                    cx,
                )
            })
            .collect();

        let dialog = v_flex()
            .id("bp-manage-sheet")
            .role(Role::Dialog)
            .aria_label(title.clone())
            .w(rems(36.0))
            .max_w(rems(m.width - 2.0 * m.gutter))
            .p_6()
            .gap_4()
            .rounded(c.radius_lg)
            .bg(c.popover)
            .border_1()
            .border_color(c.border)
            .shadow_lg()
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_2xl().font_bold().truncate().child(title))
                    .child(
                        div()
                            .text_sm()
                            .text_color(c.muted_foreground)
                            .child(t("bigpicture.page.manage")),
                    ),
            )
            .child(v_flex().w_full().gap_1p5().children(row_els));

        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(fade_in("bp-manage-sheet-in", dialog))
            .into_any_element()
    }

    fn run_ludusavi_backup(&mut self, id: GameId, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_kit::component::WindowExt as _;
        use gpui_kit::component::notification::Notification;

        let title = self
            .find_game(&id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| id.app_name.to_string());
        window.push_notification(
            Notification::info(t("bigpicture.manage.backup_started")).title(title.clone()),
            cx,
        );
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            if b.ludusavi_info().await.is_none() {
                return Ok(None);
            }
            b.back_up_saves(&id).await.map(Some)
        });
        cx.spawn_in(window, async move |_this, cx| {
            let res = task.await;
            let _ = cx.update(|window, cx| match res {
                Ok(None) => window.push_notification(
                    Notification::warning(t("bigpicture.manage.backup_missing_tool"))
                        .title(title.clone()),
                    cx,
                ),
                Ok(Some(done)) if done.files == 0 => window.push_notification(
                    Notification::info(t("bigpicture.manage.backup_empty")).title(title.clone()),
                    cx,
                ),
                Ok(Some(done)) => {
                    let size = irori_core::util::format_bytes(done.bytes);
                    let msg = t_args(
                        "bigpicture.manage.backup_done",
                        &[("files", &done.files.to_string()), ("size", &size)],
                    );
                    window.push_notification(Notification::success(msg).title(title.clone()), cx);
                }
                Err(err) => window.push_notification(
                    Notification::warning(t_args(
                        "bigpicture.manage.backup_failed",
                        &[("error", &format!("{err:#}"))],
                    ))
                    .title(title.clone()),
                    cx,
                ),
            });
        })
        .detach();
    }
}
