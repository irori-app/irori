//! Card 3 of `Sync`: unified Other computers card (merging previously
//! duplicated status & cloud-copies device lists) plus optional Conflicts card.

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Anchor, Context, IntoElement, ParentElement as _, Styled as _, div};
use irori_services_backups::SyncDevice;
use irori_services_backups::backup_schedule::{backup_folder, local_time};
use irori_services_backups::sync::copies::CopyKind;
use irori_ui::UiColors;
use irori_ui::components::Pill;
use irori_ui::i18n::{t, t_args};

use crate::widgets::{CAPSULE_RADIUS, ConfirmDialogSpec, group_panel, open_confirm_dialog};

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
        let c = UiColors::of(cx);
        let devices = self.merged_devices();
        let copies_loaded = self.devices.is_some();

        let header = section_header(
            t("settings.sync.devices_title"),
            "sync-devices-hint",
            t("settings.sync.copies.bring_hint"),
            Button::new("copies-find")
                .outline()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::CloudDownload)
                .label(t("settings.sync.copies.find"))
                .loading(self.finding)
                .disabled(self.finding || !self.can_sync(cx))
                .on_click(cx.listener(|this, _, window, cx| this.find_devices(window, cx)))
                .into_any_element(),
            cx,
        );

        let mut card = group_panel(cx);
        if devices.is_empty() {
            let empty_msg = if copies_loaded {
                t("settings.sync.copies.no_devices")
            } else {
                t("settings.sync.no_devices")
            };
            card = card.child(
                div()
                    .px_4()
                    .py_3()
                    .text_sm()
                    .text_color(c.muted)
                    .child(empty_msg),
            );
        } else {
            let entity = cx.entity();
            for (row, entry) in devices.iter().enumerate() {
                let d = &entry.device;
                let trailing = if entry.has_cloud_copies {
                    let device = d.clone();
                    let device_bringing = self
                        .bringing
                        .as_ref()
                        .is_some_and(|(id, _)| *id == device.id);
                    let ent = entity.clone();
                    let btn = Button::new(("copies-bring-menu", row))
                        .outline()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::CloudDownload)
                        .label(if device_bringing {
                            t("settings.sync.copies.bringing")
                        } else {
                            t("settings.sync.copies.bring_back_menu")
                        })
                        .dropdown_caret(!device_bringing)
                        .loading(device_bringing)
                        .disabled(self.bringing.is_some() || !self.can_sync(cx));
                    if self.bringing.is_some() {
                        btn.into_any_element()
                    } else {
                        btn.dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                            for kind in CopyKind::ALL {
                                let icon = match kind {
                                    CopyKind::Backups => IconName::ArchiveRestore,
                                    CopyKind::Saves => IconName::Save,
                                    CopyKind::Screenshots => IconName::Image,
                                };
                                let (device, ent) = (device.clone(), ent.clone());
                                menu = menu.item(
                                    PopupMenuItem::new(kind_label(kind)).icon(icon).on_click(
                                        move |_, window, cx| {
                                            ent.update(cx, |this, cx| {
                                                this.bring_back(device.clone(), kind, window, cx);
                                            });
                                        },
                                    ),
                                );
                            }
                            menu
                        })
                        .into_any_element()
                    }
                } else {
                    Pill::neutral(t("settings.sync.device_synced_badge")).into_any_element()
                };
                card = card.child(
                    h_flex()
                        .w_full()
                        .px_4()
                        .py_2p5()
                        .gap_3()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .when(row > 0, |r| r.border_t_1().border_color(c.hairline))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_2p5()
                                .items_center()
                                .child(Icon::new(IconName::Monitor).text_color(c.muted))
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_medium()
                                                .truncate()
                                                .child(d.name.clone()),
                                        )
                                        .child(
                                            div().text_xs().text_color(c.muted).truncate().child(
                                                t_args(
                                                    "settings.sync.device_seen",
                                                    &[
                                                        ("os", os_name(&d.os)),
                                                        ("time", &local_time(&d.updated)),
                                                    ],
                                                ),
                                            ),
                                        ),
                                ),
                        )
                        .child(trailing),
                );
            }
            if copies_loaded && !devices.iter().any(|e| e.has_cloud_copies) {
                card = card.child(
                    div()
                        .px_4()
                        .py_2p5()
                        .border_t_1()
                        .border_color(c.hairline)
                        .text_xs()
                        .text_color(c.muted)
                        .child(t("settings.sync.copies.no_devices")),
                );
            }
        }

        v_flex().w_full().gap_1().child(header).child(card)
    }

    pub(super) fn render_conflicts_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let header = section_header(
            t("settings.sync.conflicts_title"),
            "sync-conflicts-desc",
            t("settings.sync.conflicts_description"),
            Button::new("sync-clear-conflicts")
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .label(t("settings.sync.clear"))
                .on_click(cx.listener(|this, _, _, cx| this.clear_conflicts(cx)))
                .into_any_element(),
            cx,
        );

        let mut card = group_panel(cx);
        for (ix, conflict) in self.status.conflicts.iter().enumerate() {
            card = card.child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_2p5()
                    .gap_2()
                    .items_start()
                    .when(ix > 0, |r| r.border_t_1().border_color(c.hairline))
                    .child(
                        Icon::new(IconName::CircleAlert)
                            .text_color(c.warn_fg)
                            .mt_0p5(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .child(self.conflict_text(conflict)),
                    ),
            );
        }

        v_flex().w_full().gap_1().child(header).child(card)
    }
}

#[cfg(test)]
mod tests;
