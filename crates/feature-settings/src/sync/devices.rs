//! Card 3 of `Sync`: unified Other computers card (merging previously
//! duplicated status & cloud-copies device lists) plus optional Conflicts card.

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Anchor, Context, IntoElement, ParentElement as _, Styled as _, div};
use irori_services::SyncDevice;
use irori_services::backup_schedule::local_time;
use irori_services::sync::copies::CopyKind;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, legible};
use irori_ui::surface::hairline_color;

use crate::widgets::{CAPSULE_RADIUS, group_panel, info_tip_icon, neutral_pill_tag};

use super::{SyncPanel, kind_label, os_name};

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
        if let Some(cloud_devices) = &self.devices {
            for d in cloud_devices {
                if seen.insert(d.id.clone()) {
                    out.push(UnifiedDevice {
                        device: d.clone(),
                        has_cloud_copies: true,
                    });
                }
            }
        }
        if let Some(last) = &self.status.last {
            for d in &last.devices {
                if seen.insert(d.id.clone()) {
                    out.push(UnifiedDevice {
                        device: d.clone(),
                        has_cloud_copies: false,
                    });
                }
            }
        }
        out
    }

    pub(super) fn render_devices_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let border = hairline_color(cx);
        let muted_fg = theme.muted_foreground;
        let devices = self.merged_devices();
        let copies_loaded = self.devices.is_some();

        let header = h_flex()
            .w_full()
            .pt_4()
            .pb_1()
            .gap_2()
            .flex_wrap()
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(irori_ui::style::caption(
                        t("settings.sync.devices_title"),
                        cx,
                    ))
                    .child(info_tip_icon(
                        "sync-devices-hint",
                        t("settings.sync.copies.bring_hint"),
                        cx,
                    )),
            )
            .child(
                Button::new("copies-find")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::CloudDownload)
                    .label(t("settings.sync.copies.find"))
                    .loading(self.finding)
                    .disabled(self.finding)
                    .on_click(cx.listener(|this, _, window, cx| this.find_devices(window, cx))),
            );

        let mut card = group_panel(cx);
        if devices.is_empty() {
            let empty_key = if copies_loaded {
                "settings.sync.copies.no_devices"
            } else {
                "settings.sync.no_devices"
            };
            card = card.child(
                div()
                    .px_4()
                    .py_3()
                    .text_sm()
                    .text_color(muted_fg)
                    .child(t(empty_key)),
            );
        } else {
            let entity = cx.entity();
            for (row, entry) in devices.iter().enumerate() {
                let d = &entry.device;
                let has_copies = entry.has_cloud_copies;
                card = card.child(
                    h_flex()
                        .w_full()
                        .px_4()
                        .py_2p5()
                        .gap_3()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .when(row > 0, |r| r.border_t_1().border_color(border))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_2p5()
                                .items_center()
                                .child(Icon::new(IconName::Monitor).text_color(muted_fg))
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
                                            div().text_xs().text_color(muted_fg).truncate().child(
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
                        .child(if has_copies {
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
                                btn.dropdown_menu_with_anchor(
                                    Anchor::TopRight,
                                    move |mut menu, _, _| {
                                        for kind in CopyKind::ALL {
                                            let icon = match kind {
                                                CopyKind::Backups => IconName::ArchiveRestore,
                                                CopyKind::Saves => IconName::Save,
                                                CopyKind::Screenshots => IconName::Image,
                                            };
                                            let device = device.clone();
                                            let ent = ent.clone();
                                            menu = menu.item(
                                                PopupMenuItem::new(kind_label(kind))
                                                    .icon(icon)
                                                    .on_click(move |_, window, cx| {
                                                        ent.update(cx, |this, cx| {
                                                            this.bring_back(
                                                                device.clone(),
                                                                kind,
                                                                window,
                                                                cx,
                                                            );
                                                        });
                                                    }),
                                            );
                                        }
                                        menu
                                    },
                                )
                                .into_any_element()
                            }
                        } else {
                            neutral_pill_tag(t("settings.sync.device_synced_badge"), cx)
                                .into_any_element()
                        }),
                );
            }
            if copies_loaded && !devices.iter().any(|e| e.has_cloud_copies) {
                card = card.child(
                    div()
                        .px_4()
                        .py_2p5()
                        .border_t_1()
                        .border_color(border)
                        .text_xs()
                        .text_color(muted_fg)
                        .child(t("settings.sync.copies.no_devices")),
                );
            }
        }

        v_flex().w_full().gap_1().child(header).child(card)
    }

    pub(super) fn render_conflicts_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let border = hairline_color(cx);
        let warning = legible(theme.warning, &[theme.secondary], ICON_CONTRAST, cx);

        let header = h_flex()
            .w_full()
            .pt_4()
            .pb_1()
            .gap_2()
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(irori_ui::style::caption(
                        t("settings.sync.conflicts_title"),
                        cx,
                    ))
                    .child(info_tip_icon(
                        "sync-conflicts-desc",
                        t("settings.sync.conflicts_description"),
                        cx,
                    )),
            )
            .child(
                Button::new("sync-clear-conflicts")
                    .ghost()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .label(t("settings.sync.clear"))
                    .on_click(cx.listener(|this, _, _, cx| this.clear_conflicts(cx))),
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
                    .when(ix > 0, |r| r.border_t_1().border_color(border))
                    .child(
                        Icon::new(IconName::CircleAlert)
                            .text_color(warning)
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
    use irori_services::{Backend, SyncDevice};
    use irori_ui::save_backups::LudusaviPanel;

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
                let ludusavi = cx.new(|cx| LudusaviPanel::new(window, cx).status_only(true));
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
                    irori_services::sync::copies::CopyKind::Saves,
                ));
                p.retranslate_inputs(window, cx);
                p.set_mode(SyncMode::Rclone, window, cx);
            });
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
    }
}
