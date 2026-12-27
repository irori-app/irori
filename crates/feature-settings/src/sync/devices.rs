//! Card 3 of `Sync`: unified Other computers card (merging previously
//! duplicated status & cloud-copies device lists) plus optional Conflicts card.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::v_flex;
use gpui_kit::{Context, IntoElement, ParentElement as _, Styled as _};
use irori_services_backups::SyncDevice;
use irori_services_backups::backup_schedule::{backup_folder, local_time};
use irori_services_backups::sync::copies::CopyKind;
use irori_ui::UiColors;
use irori_ui::components::gdrive_sync::{
    sync_bring_back_menu, sync_devices_card, sync_outline_xs_btn,
};
use irori_ui::components::sync_widgets::{sync_conflicts_card, sync_device_row};
use irori_ui::components::{CapsuleBtn, CapsuleBtnExt as _, Pill};
use irori_ui::i18n::{t, t_args};

use crate::widgets::{ConfirmDialogSpec, open_confirm_dialog};

use super::{SyncPanel, kind_label, os_name, section_header};

/// One entry in the unified devices list, tracking whether cloud copies have
/// been discovered for bring-back actions.
struct UnifiedDevice {
    device: SyncDevice,
    has_cloud_copies: bool,
}

impl SyncPanel {
    fn merged_devices(&self) -> Vec<UnifiedDevice> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let sources = [
            (self.devices.as_deref().unwrap_or(&[]), true),
            (self.status.cloud_save_devices.as_slice(), true),
            (
                self.status
                    .last
                    .as_ref()
                    .map_or(&[][..], |l| l.devices.as_slice()),
                false,
            ),
        ];
        for (list, has_cloud_copies) in sources {
            for d in list {
                if seen.insert(d.id.clone()) {
                    out.push(UnifiedDevice {
                        device: d.clone(),
                        has_cloud_copies,
                    });
                }
            }
        }
        out
    }

    pub(super) fn bring_back(
        &mut self,
        device: SyncDevice,
        kind: CopyKind,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        if self.bringing.is_some() || !self.can_sync(cx) {
            return;
        }
        let prefs = irori_ui::backend(cx).settings.app();
        let folder = match kind {
            CopyKind::Backups => backup_folder(&prefs.backups).display().to_string(),
            CopyKind::Saves if prefs.ludusavi_backup_path.trim().is_empty() => {
                t("settings.field.ludusavi_backup_path.placeholder").to_string()
            }
            CopyKind::Saves => prefs.ludusavi_backup_path.clone(),
            CopyKind::Screenshots => format!("Irori/{}", irori_core::paths::sanitize(&device.name)),
        };
        let args: &[(&str, &str)] = &[("device", &device.name), ("folder", &folder)];
        let description = match kind {
            CopyKind::Backups => t_args("settings.sync.copies.review_backups", args),
            CopyKind::Saves => t_args("settings.sync.copies.review_saves", args),
            CopyKind::Screenshots => t_args("settings.sync.copies.review_images", args),
        };
        let weak = cx.weak_entity();
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "sync-recover",
                icon: IconName::CloudDownload,
                title: kind_label(kind),
                description,
                confirm_label: t("settings.sync.copies.recover"),
                danger: false,
            },
            move |window, cx| {
                let current = irori_ui::backend(cx).settings.app();
                if let Some(panel) = weak.upgrade()
                    && current.sync == prefs.sync
                    && current.backups.folder == prefs.backups.folder
                    && current.ludusavi_backup_path == prefs.ludusavi_backup_path
                {
                    let from = device.clone();
                    panel.update(cx, |p, cx| p.receive_copies(from, kind, window, cx));
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn render_devices_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let devices = self.merged_devices();
        let copies_loaded = self.devices.is_some();

        let header = section_header(
            t("settings.sync.devices_title"),
            "sync-devices-hint",
            t("settings.sync.copies.bring_hint"),
            sync_outline_xs_btn(
                "copies-find",
                IconName::CloudDownload,
                t("settings.sync.copies.find"),
                self.finding,
                self.finding || !self.can_sync(cx),
                Box::new(cx.listener(|this, _, window, cx| this.find_devices(window, cx))),
            ),
            cx,
        );

        let empty_msg = if copies_loaded {
            t("settings.sync.copies.no_devices")
        } else {
            t("settings.sync.no_devices")
        };
        let entity = cx.entity();
        let rows = devices
            .iter()
            .enumerate()
            .map(|(row, entry)| {
                let d = &entry.device;
                let trailing = if entry.has_cloud_copies {
                    let device = d.clone();
                    let device_bringing = self
                        .bringing
                        .as_ref()
                        .is_some_and(|(id, _)| *id == device.id);
                    let ent = entity.clone();
                    let label = if device_bringing {
                        t("settings.sync.copies.bringing")
                    } else {
                        t("settings.sync.copies.bring_back_menu")
                    };
                    let items = vec![
                        (kind_label(CopyKind::Backups), IconName::ArchiveRestore),
                        (kind_label(CopyKind::Saves), IconName::Save),
                        (kind_label(CopyKind::Screenshots), IconName::Image),
                    ];
                    sync_bring_back_menu(
                        row,
                        label,
                        device_bringing,
                        self.bringing.is_some() || !self.can_sync(cx),
                        items,
                        Rc::new(move |ix, window, cx| {
                            if let Some(&kind) = CopyKind::ALL.get(ix) {
                                ent.update(cx, |this, cx| {
                                    this.bring_back(device.clone(), kind, window, cx);
                                });
                            }
                        }),
                    )
                } else {
                    Pill::neutral(t("settings.sync.device_synced_badge")).into_any_element()
                };
                sync_device_row(
                    row == 0,
                    d.name.clone().into(),
                    t_args(
                        "settings.sync.device_seen",
                        &[("os", os_name(&d.os)), ("time", &local_time(&d.updated))],
                    ),
                    trailing,
                    cx,
                )
            })
            .collect();
        let footer = (copies_loaded && !devices.iter().any(|e| e.has_cloud_copies))
            .then(|| t("settings.sync.copies.no_devices"));
        let card = sync_devices_card(rows, empty_msg, footer, cx);
        v_flex().w_full().gap_1().child(header).child(card)
    }

    pub(super) fn render_conflicts_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let header = section_header(
            t("settings.sync.conflicts_title"),
            "sync-conflicts-desc",
            t("settings.sync.conflicts_description"),
            CapsuleBtn::ghost("sync-clear-conflicts", t("settings.sync.clear"))
                .xs()
                .on_press(cx.listener(|this, _, _, cx| this.clear_conflicts(cx)))
                .into_any_element(),
            cx,
        );
        let lines = self
            .status
            .conflicts
            .iter()
            .map(|conflict| self.conflict_text(conflict))
            .collect();
        v_flex()
            .w_full()
            .gap_1()
            .child(header)
            .child(sync_conflicts_card(lines, c.warn_fg, cx))
    }
}

#[cfg(test)]
#[path = "devices_tests.rs"]
mod tests;
