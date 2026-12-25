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
use irori_services_backups::backup_schedule::local_time;
use irori_services_backups::sync::copies::CopyKind;
use irori_ui::UiColors;
use irori_ui::components::Pill;
use irori_ui::i18n::{t, t_args};

use crate::widgets::{CAPSULE_RADIUS, group_panel};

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
                .disabled(self.finding)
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
                        .disabled(self.bringing.is_some());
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
mod tests {
    use std::path::PathBuf;
    use std::sync::OnceLock;

    use gpui_kit::{
        AppContext as _, TestAppContext, VisualTestContext, WindowOptions,
        component::WindowExt as _,
    };
    use irori_core::{Paths, SyncMode};
    use irori_services::Backend;
    use irori_services_backups::SyncDevice;
    use irori_ui::save_backups::ludusavi_panel;

    use super::SyncPanel;

    fn test_backend() -> Backend {
        static ROOT: OnceLock<PathBuf> = OnceLock::new();
        ROOT.get_or_init(|| {
            let root = tempfile::tempdir().expect("temp dir").keep();
            Paths::init(Paths::under(&root));
            root
        });
        Backend::start_for_tests(|_, _| Vec::new()).expect("backend")
    }

    #[gpui_kit::test]
    fn sync_panel_confirms_webdav_forget_login_and_retranslates_placeholders(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        let backend = test_backend();
        cx.update(|cx| {
            gpui_kit::init(cx);
            irori_ui::init(backend, cx);
            crate::init(cx);
        });
        let (handle, panel) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                let ludusavi = ludusavi_panel(true, window, cx);
                cx.new(|cx| SyncPanel::new(ludusavi, window, cx))
            })
            .expect("open window")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.run_until_parked();

        // Forget login opens a confirmation dialog instead of deleting immediately.
        vcx.update_window(handle, |_, window, cx| {
            panel.update(cx, |p, cx| {
                p.saved_user = Some("alice".into());
                p.devices = Some(vec![SyncDevice {
                    id: "deck-1".into(),
                    name: "Steam Deck".into(),
                    os: "linux".into(),
                    updated: "2026-12-01T12:00:00Z".into(),
                    irori_version: "1.6.0".into(),
                }]);
                p.set_mode(SyncMode::Webdav, window, cx);
                p.confirm_forget_login(window, cx);
            });
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(vcx.debug_bounds("dialog-0").is_some());
        assert_eq!(
            vcx.read(|cx| panel.read(cx).saved_user.clone()).as_deref(),
            Some("alice"),
            "confirm dialog must not delete saved_user before confirmation"
        );
        vcx.update_window(handle, |_, window, cx| {
            window.close_dialog(cx);
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(vcx.debug_bounds("dialog-0").is_none());

        // Language retranslation refreshes all 4 localized InputState placeholders
        // and redraws cleanly across WebDAV and rclone modes, including while bringing.
        vcx.update_window(handle, |_, window, cx| {
            panel.update(cx, |p, cx| {
                p.bringing = Some((
                    "deck-1".into(),
                    irori_services_backups::sync::copies::CopyKind::Saves,
                ));
                p.retranslate_inputs(window, cx);
                p.set_mode(SyncMode::Rclone, window, cx);
            });
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();

        // Artwork mode selector hides when playtime_only is on and renders remote
        // sideloads (pending, added -> Open, and dismissed restore) cleanly.
        vcx.update_window(handle, |_, window, cx| {
            panel.update(cx, |p, cx| {
                p.set_mode(SyncMode::Folder, window, cx);
                p.status.remote_sideloads = vec![
                    irori_services_backups::RemoteSideload {
                        app_name: "sid1".into(),
                        title: "Hollow Knight".into(),
                        platform: irori_core::InstallPlatform::Windows,
                        hint: Some("~/Games/HK/hollow_knight.exe".into()),
                        device_id: "deck-1".into(),
                        device_name: "Steam Deck".into(),
                        device_os: "linux".into(),
                        updated: "2026-12-20T12:00:00Z".into(),
                        entry: Default::default(),
                    },
                    irori_services_backups::RemoteSideload {
                        app_name: "sid2".into(),
                        title: "Celeste".into(),
                        platform: irori_core::InstallPlatform::Linux,
                        hint: Some("flatpak run org.example.Celeste".into()),
                        device_id: "deck-1".into(),
                        device_name: "Steam Deck".into(),
                        device_os: "linux".into(),
                        updated: "2026-12-20T12:00:00Z".into(),
                        entry: Default::default(),
                    },
                ];
                p.status.dismissed_sideload_count = 1;
                p.added_sideloads = vec![(
                    irori_services_backups::RemoteSideload {
                        app_name: "sid3".into(),
                        title: "Balatro".into(),
                        platform: irori_core::InstallPlatform::Windows,
                        hint: Some("~/Games/Balatro/Balatro.exe".into()),
                        device_id: "deck-1".into(),
                        device_name: "Steam Deck".into(),
                        device_os: "linux".into(),
                        updated: "2026-12-20T12:00:00Z".into(),
                        entry: Default::default(),
                    },
                    irori_core::GameId::new(irori_core::Runner::Sideload, "sid3"),
                )];
                cx.notify();
            });
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(vcx.debug_bounds("sync-artwork-0").is_some());
        assert!(vcx.debug_bounds("sync-artwork-2").is_some());
        assert!(vcx.debug_bounds("sync-game-settings").is_some());

        // Enabling playtime_only hides both Artwork and Per-game settings rows.
        vcx.update_window(handle, |_, window, cx| {
            irori_ui::backend(cx)
                .settings
                .update_app(|s| s.sync.playtime_only = true);
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(vcx.debug_bounds("sync-artwork-0").is_none());
        assert!(vcx.debug_bounds("sync-game-settings").is_none());

        // GameSetting conflict formats in plain language without raw JSON keys.
        let conflict_line = vcx.read(|cx| {
            panel
                .read(cx)
                .conflict_text(&irori_services_backups::SyncConflict {
                    field: irori_services_backups::sync::ConflictField::GameSetting,
                    subject: "gog:hades".into(),
                    category: None,
                    device: "Steam Deck".into(),
                    at: "2026-12-20T12:00:00Z".into(),
                })
        });
        assert!(conflict_line.contains("Steam Deck"));
        assert!(!conflict_line.contains("enviromentOptions"));

        vcx.update_window(handle, |_, _, cx| {
            irori_ui::backend(cx).settings.update_app(|s| {
                s.sync.playtime_only = false;
                s.sync.mode = SyncMode::Off;
            });
        })
        .unwrap();
    }
}
