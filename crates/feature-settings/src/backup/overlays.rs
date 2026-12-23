//! Modal dialogs for `Saves & backup -> Library backup`:
//! "Save copy to file" and "Restore backup", sized for Steam Deck (1280x800)
//! with 2-column checkbox grids and `Dialog::on_close` state cleanup.

use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, Size, StyledExt as _, WindowExt as _,
    h_flex, v_flex,
};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
};
use irori_ui::components::{
    CapsuleBtn, Pill, PillTone, clamped_modal_height, clamped_modal_width, modal_title_with_icon,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::max_h_scroll;

use crate::restore_paths::RestorePaths;
use crate::widgets::muted;

use super::library_tab::part_checkboxes;
use super::{BackupPanel, file_name};

impl BackupPanel {
    /// Open the "Save copy to file" modal dialog.
    pub(super) fn open_save_copy_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.manual_save_dialog_open {
            return;
        }
        self.manual_save_dialog_open = true;
        self.include_wine_prefixes = false;
        self.load_prefixes_estimate(window, cx);
        cx.notify();
        let panel = cx.entity();
        let weak = panel.downgrade();
        let view = cx.new(|cx| SaveCopyDialog::new(panel, cx));
        window.open_dialog(cx, move |dialog, window, cx| {
            let weak = weak.clone();
            dialog
                .title(modal_title_with_icon(
                    IconName::Save,
                    PillTone::Primary,
                    t("settings.backup.backup_title"),
                    cx,
                ))
                .w(clamped_modal_width(36.0, window))
                .overlay(true)
                .on_ok(|_, _, _| false)
                .on_close(move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.manual_save_dialog_open = false;
                        cx.notify();
                    });
                })
                .child(view.clone())
        });
    }

    /// Open the "Restore backup" modal dialog for `self.chosen`.
    pub(super) fn open_restore_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.restore_dialog_open || self.chosen.is_none() {
            return;
        }
        self.restore_dialog_open = true;
        cx.notify();
        let panel = cx.entity();
        let weak = panel.downgrade();
        let state_panel = panel.clone();
        let view = cx.new(|cx| RestoreDialog::new(panel, cx));
        window.open_dialog(cx, move |dialog, window, cx| {
            let weak = weak.clone();
            let cancel_panel = state_panel.clone();
            let restoring = state_panel.read(cx).restoring;
            dialog
                .title(modal_title_with_icon(
                    IconName::ArchiveRestore,
                    PillTone::Primary,
                    t("settings.backup.restore_title"),
                    cx,
                ))
                .w(clamped_modal_width(38.0, window))
                .overlay(true)
                .overlay_closable(!restoring)
                .keyboard(!restoring)
                .close_button(!restoring)
                .on_ok(|_, _, _| false)
                .on_cancel(move |_, _, cx| !cancel_panel.read(cx).restoring)
                .on_close(move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.restore_dialog_open = false;
                        this.chosen = None;
                        this.paths = RestorePaths::default();
                        cx.notify();
                    });
                })
                .child(view.clone())
        });
    }
}

struct SaveCopyDialog {
    panel: Entity<BackupPanel>,
    _sub: Subscription,
}

impl SaveCopyDialog {
    fn new(panel: Entity<BackupPanel>, cx: &mut Context<Self>) -> Self {
        let _sub = cx.observe(&panel, |_, _, cx| cx.notify());
        Self { panel, _sub }
    }
}

impl Render for SaveCopyDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.panel.read(cx);
        let parts = state.parts;
        let include_prefixes = state.include_wine_prefixes;
        let estimate = state.prefixes_estimate;
        let saving = state.saving;
        let muted_fg = cx.theme().muted_foreground;
        let hairline = cx.theme().border.opacity(0.45);
        let (cancel_panel, save_panel, pfx_panel) =
            (self.panel.clone(), self.panel.clone(), self.panel.clone());

        let mut cancel_btn = CapsuleBtn::ghost("backup-save-cancel", t("settings.backup.cancel"));
        cancel_btn.size = Size::Medium;
        cancel_btn.debug_id = Some(SharedString::new_static("backup-save-cancel"));
        cancel_btn.disabled = saving;
        cancel_btn.on_click = Some(Box::new(move |_, w, cx| {
            cancel_panel.update(cx, |this, cx| this.close_save_copy_dialog(w, cx));
        }));

        let prefixes_ready_and_on =
            include_prefixes && estimate.is_some_and(|e| e.count > 0) && !cfg!(windows);
        let mut save_btn = CapsuleBtn::primary("backup-save", t("settings.backup.save"));
        save_btn.size = Size::Medium;
        save_btn.icon = Some(IconName::Save);
        save_btn.loading = saving;
        save_btn.disabled = saving || (!parts.any() && !prefixes_ready_and_on);
        save_btn.on_click = Some(Box::new(move |_, w, cx| {
            save_panel.update(cx, |this, cx| this.save(w, cx));
        }));

        let prefix_row = (!cfg!(windows)).then(|| {
            let (detail, estimating, disabled) = match estimate {
                None => (t("settings.backup.prefixes_estimating"), true, true),
                Some(est) if est.count == 0 => (t("settings.backup.prefixes_none"), false, true),
                Some(est) if est.count == 1 => (
                    t_args(
                        "settings.backup.prefixes_estimate_one",
                        &[("size", &irori_core::util::format_bytes(est.total_bytes))],
                    ),
                    false,
                    saving,
                ),
                Some(est) => (
                    t_args(
                        "settings.backup.prefixes_estimate_other",
                        &[
                            ("count", &est.count.to_string()),
                            ("size", &irori_core::util::format_bytes(est.total_bytes)),
                        ],
                    ),
                    false,
                    saving,
                ),
            };
            v_flex()
                .w_full()
                .pt_2p5()
                .gap_1()
                .border_t_1()
                .border_color(hairline)
                .child(
                    Checkbox::new("backup-include-prefixes")
                        .label(t("settings.backup.include_prefixes"))
                        .checked(include_prefixes && !disabled)
                        .disabled(disabled)
                        .small()
                        .on_change(move |v: &bool, _, cx| {
                            let val = *v;
                            pfx_panel.update(cx, |this, cx| {
                                this.include_wine_prefixes = val;
                                cx.notify();
                            });
                        }),
                )
                .child(
                    h_flex()
                        .pl_5()
                        .gap_1p5()
                        .items_center()
                        .children(estimating.then(|| Spinner::new().xsmall()))
                        .child(div().text_xs().text_color(muted_fg).child(detail)),
                )
        });

        v_flex()
            .id("backup-manual-save-panel")
            .debug_selector(|| "backup-manual-save-panel".to_string())
            .w_full()
            .gap_3()
            .child(muted(t("settings.backup.backup_description"), cx))
            .child(part_checkboxes(
                "backup",
                parts,
                None,
                saving,
                self.panel.clone(),
                |this, parts, _| this.parts = parts,
            ))
            .children(prefix_row)
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_start()
                    .child(
                        Icon::new(IconName::Info)
                            .xsmall()
                            .text_color(muted_fg)
                            .mt_0p5()
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(t("settings.backup.save_file_art_note")),
                    ),
            )
            .child(DialogFooter::new().child(cancel_btn).child(save_btn))
    }
}

struct RestoreDialog {
    panel: Entity<BackupPanel>,
    _sub: Subscription,
}

impl RestoreDialog {
    fn new(panel: Entity<BackupPanel>, cx: &mut Context<Self>) -> Self {
        let _sub = cx.observe(&panel, |_, _, cx| cx.notify());
        Self { panel, _sub }
    }
}

impl Render for RestoreDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.panel.read(cx);
        let Some((path, backup)) = state.chosen.clone() else {
            return v_flex().id("backup-restore-preview").into_any_element();
        };
        let restore_parts = state.restore_parts;
        let restore_prefixes = state.restore_wine_prefixes;
        let has_prefixes = backup.has_wine_prefixes();
        let restoring = state.restoring;
        let available = backup.parts();
        let created = irori_ui::dates::localized_day(&backup.created);
        let fname: SharedString = file_name(&path).into();
        let paths_el = state.paths.render(self.panel.clone(), restoring, cx);
        let (cancel_panel, restore_panel, pfx_panel) =
            (self.panel.clone(), self.panel.clone(), self.panel.clone());

        let mut cancel_btn = CapsuleBtn::ghost("backup-cancel", t("settings.backup.cancel"));
        cancel_btn.size = Size::Medium;
        cancel_btn.debug_id = Some(SharedString::new_static("backup-cancel"));
        cancel_btn.disabled = restoring;
        cancel_btn.on_click = Some(Box::new(move |_, w, cx| {
            cancel_panel.update(cx, |this, cx| this.close_restore_dialog(w, cx));
        }));

        let mut restore_btn = CapsuleBtn::primary("backup-restore", t("settings.backup.restore"));
        restore_btn.size = Size::Medium;
        restore_btn.debug_id = Some(SharedString::new_static("backup-restore"));
        restore_btn.icon = Some(IconName::ArchiveRestore);
        restore_btn.loading = restoring;
        let will_restore_prefixes = has_prefixes && restore_prefixes && !cfg!(windows);
        restore_btn.disabled = restoring || !(restore_parts.any() || will_restore_prefixes);
        restore_btn.on_click = Some(Box::new(move |_, w, cx| {
            restore_panel.update(cx, |this, cx| this.request_restore(w, cx));
        }));

        let restore_prefixes_row = (has_prefixes && !cfg!(windows)).then(|| {
            let count = backup.wine_prefixes.len();
            let size = irori_core::util::format_bytes(backup.wine_prefixes_bytes());
            let label = if count == 1 {
                t_args("settings.backup.restore_prefixes_one", &[("size", &size)])
            } else {
                t_args(
                    "settings.backup.restore_prefixes_other",
                    &[("count", &count.to_string()), ("size", &size)],
                )
            };
            Checkbox::new("restore-wine-prefixes")
                .label(label)
                .checked(restore_prefixes)
                .disabled(restoring)
                .small()
                .on_change(move |v: &bool, _, cx| {
                    let val = *v;
                    pfx_panel.update(cx, |this, cx| {
                        if !this.restoring {
                            this.restore_wine_prefixes = val;
                            cx.notify();
                        }
                    });
                })
        });

        let body = v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .child(
                h_flex()
                    .id("backup-restore-meta")
                    .w_full()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .tooltip(move |w, cx| irori_ui::tooltip::plain(fname.clone(), w, cx))
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .child(t_args("settings.backup.made_on", &[("date", &created)])),
                    )
                    .child(Pill::tonal(
                        t("settings.backup.ready_to_restore"),
                        PillTone::Info,
                    )),
            )
            .child(part_checkboxes(
                "restore",
                restore_parts,
                Some(available),
                restoring,
                self.panel.clone(),
                |this, parts, cx| {
                    if this.restoring {
                        return;
                    }
                    this.restore_parts = parts;
                    this.plan_paths(cx);
                },
            ))
            .children(restore_prefixes_row)
            .children(paths_el)
            .child(muted(t("settings.backup.restore_note"), cx));

        v_flex()
            .id("backup-restore-preview")
            .debug_selector(|| "backup-restore-preview".to_string())
            .w_full()
            .min_w_0()
            .gap_3()
            .child(max_h_scroll(
                "backup-restore-body-scroll",
                clamped_modal_height(26.0, window),
                body,
            ))
            .child(DialogFooter::new().child(cancel_btn).child(restore_btn))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::sync::OnceLock;

    use gpui_kit::{
        AnyWindowHandle, AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext,
        WindowBounds, WindowOptions, px, size,
    };
    use irori_core::{BackupSchedule, Paths};
    use irori_services::Backend;
    use irori_services_backups::{Backup, BackupParts, PathCheck, PathKind};
    use serde_json::json;

    use crate::backup::{BackupPanel, BackupTab};

    fn test_backend() -> Backend {
        static ROOT: OnceLock<PathBuf> = OnceLock::new();
        ROOT.get_or_init(|| {
            let root = tempfile::tempdir().expect("temp dir").keep();
            Paths::init(Paths::under(&root));
            root
        });
        Backend::start_for_tests(|_, _| Vec::new()).expect("backend")
    }

    fn open_panel(
        cx: &mut TestAppContext,
        width: f32,
        height: f32,
    ) -> (AnyWindowHandle, Entity<BackupPanel>) {
        cx.executor().allow_parking();
        let backend = test_backend();
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
            irori_ui::init(backend, cx);
            crate::init(cx);
        });
        let opened = cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds::centered(
                    None,
                    size(px(width), px(height)),
                    cx,
                ))),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| BackupPanel::new(window, cx))
            })
            .expect("open window")
        });
        cx.run_until_parked();
        opened
    }

    #[gpui_kit::test]
    fn save_copy_dialog_cancel_allows_reopen_and_ignores_enter(cx: &mut TestAppContext) {
        let (handle, panel) = open_panel(cx, 1280., 800.);
        let mut vcx = VisualTestContext::from_window(handle, cx);

        vcx.update_window(handle, |_, window, cx| {
            panel.update(cx, |p, cx| {
                p.set_tab(BackupTab::Library, cx);
                p.open_save_copy_dialog(window, cx);
            });
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(vcx.debug_bounds("backup-manual-save-panel").is_some());

        // Pressing Enter must not silently dismiss the modal.
        vcx.simulate_keystrokes("enter");
        vcx.run_until_parked();
        vcx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(vcx.debug_bounds("backup-manual-save-panel").is_some());
        assert!(vcx.read(|cx| panel.read(cx).manual_save_dialog_open));

        // Clicking Cancel closes the modal AND clears `manual_save_dialog_open`
        // so it can be opened again.
        let cancel = vcx
            .debug_bounds("backup-save-cancel")
            .expect("save cancel button");
        vcx.simulate_click(cancel.center(), Modifiers::default());
        vcx.run_until_parked();
        vcx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(vcx.debug_bounds("backup-manual-save-panel").is_none());
        assert!(!vcx.read(|cx| panel.read(cx).manual_save_dialog_open));

        vcx.update_window(handle, |_, window, cx| {
            panel.update(cx, |p, cx| p.open_save_copy_dialog(window, cx));
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(vcx.debug_bounds("backup-manual-save-panel").is_some());
    }

    #[gpui_kit::test]
    fn restore_dialog_handles_stacked_confirm_restoring_lock_cancel_reopen_and_wine_link(
        cx: &mut TestAppContext,
    ) {
        let (handle, panel) = open_panel(cx, 1280., 800.);
        let mut vcx = VisualTestContext::from_window(handle, cx);

        let sample_backup = || Backup {
            format: "irori-backup".into(),
            version: 1,
            created: "2026-12-01T12:00:00Z".into(),
            irori_version: "1.6.0".into(),
            settings: Some(json!({})),
            game_settings: BTreeMap::from([("sideload:hades".into(), json!({}))]),
            merged_lists: true,
            library: None,
            playtime: None,
            origin: None,
            installs: Vec::new(),
            wine_prefixes: Vec::new(),
        };
        let make_checks = || {
            let mut checks: Vec<PathCheck> = (0..10)
                .map(|i| PathCheck {
                    kind: PathKind::Install,
                    game: None,
                    title: format!("Game {i}"),
                    original: format!("/old/games/Game{i}"),
                    path: format!("/old/games/Game{i}"),
                    found: false,
                })
                .collect();
            checks.push(PathCheck {
                kind: PathKind::WineBuild,
                game: None,
                title: "GE-Proton9-20".into(),
                original: "GE-Proton9-20".into(),
                path: "GE-Proton9-20".into(),
                found: false,
            });
            checks
        };

        let open_restore = |vcx: &mut VisualTestContext,
                            panel: &Entity<BackupPanel>,
                            backup: Backup,
                            checks: Vec<PathCheck>| {
            vcx.update_window(handle, |_, window, cx| {
                panel.update(cx, |p, cx| {
                    p.restore_parts = BackupParts {
                        settings: true,
                        game_settings: true,
                        library: false,
                        playtime: false,
                        installs: false,
                    };
                    p.chosen = Some((PathBuf::from("/tmp/irori-backup-2026-12-01.json"), backup));
                    p.paths.checks = Some(checks);
                    p.open_restore_dialog(window, cx);
                });
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
        };

        open_restore(&mut vcx, &panel, sample_backup(), make_checks());
        assert!(vcx.debug_bounds("backup-restore-preview").is_some());
        assert!(vcx.debug_bounds("dialog-0").is_some());
        assert!(vcx.debug_bounds("dialog-1").is_none());
        // All 11 missing paths (no blind 6-item cap) are mounted in the scroll list.
        assert!(vcx.debug_bounds("restore-locate-9").is_some());
        assert!(vcx.debug_bounds("restore-wine-10").is_some());

        // Clicking Restore with Settings checked opens the stacked overwrite confirmation dialog.
        let restore_btn = vcx.debug_bounds("backup-restore").expect("restore button");
        let dialog_bounds = vcx.debug_bounds("dialog-0").expect("dialog-0");
        assert!(
            dialog_bounds.bottom() <= px(800.),
            "Restore dialog must fit within 1280x800 Steam Deck viewport: {dialog_bounds:?}"
        );
        assert!(
            restore_btn.bottom() <= dialog_bounds.bottom(),
            "Restore button must stay visible inside dialog bounds: btn={restore_btn:?}, dialog={dialog_bounds:?}"
        );
        vcx.simulate_click(restore_btn.center(), Modifiers::default());
        vcx.run_until_parked();
        vcx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(vcx.debug_bounds("dialog-0").is_some());
        assert!(vcx.debug_bounds("dialog-1").is_some());

        // Dismissing the stacked confirm dialog pops only layer 1, leaving RestoreDialog open.
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        vcx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(vcx.debug_bounds("dialog-1").is_none());
        assert!(vcx.debug_bounds("backup-restore-preview").is_some());

        // While restoring, Escape and Enter must not close RestoreDialog or clear state.
        vcx.update_window(handle, |_, window, cx| {
            panel.update(cx, |p, cx| {
                p.restoring = true;
                cx.notify();
            });
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        vcx.simulate_keystrokes("escape");
        vcx.simulate_keystrokes("enter");
        vcx.run_until_parked();
        vcx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(vcx.debug_bounds("backup-restore-preview").is_some());
        assert!(vcx.read(|cx| panel.read(cx).chosen.is_some()));

        // Clear restoring, click Cancel -> closes modal and clears state so reopen works.
        vcx.update_window(handle, |_, window, cx| {
            panel.update(cx, |p, cx| {
                p.restoring = false;
                cx.notify();
            });
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        let cancel_btn = vcx.debug_bounds("backup-cancel").expect("cancel button");
        vcx.simulate_click(cancel_btn.center(), Modifiers::default());
        vcx.run_until_parked();
        vcx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(vcx.debug_bounds("backup-restore-preview").is_none());
        assert!(!vcx.read(|cx| panel.read(cx).restore_dialog_open));
        assert!(vcx.read(|cx| panel.read(cx).chosen.is_none()));

        // Re-open with a single WineBuild missing row and click "Open Wine manager":
        // the modal must close cleanly so it does not stay stuck over Wine Manager.
        open_restore(
            &mut vcx,
            &panel,
            sample_backup(),
            vec![PathCheck {
                kind: PathKind::WineBuild,
                game: None,
                title: "GE-Proton9-20".into(),
                original: "GE-Proton9-20".into(),
                path: "GE-Proton9-20".into(),
                found: false,
            }],
        );
        let wine_btn = vcx
            .debug_bounds("restore-wine-0")
            .expect("open wine manager button");
        vcx.simulate_click(wine_btn.center(), Modifiers::default());
        vcx.run_until_parked();
        vcx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(vcx.debug_bounds("backup-restore-preview").is_none());
        assert!(!vcx.read(|cx| panel.read(cx).restore_dialog_open));
    }

    #[gpui_kit::test]
    fn library_keep_row_hides_when_automatic_and_before_updates_are_off(cx: &mut TestAppContext) {
        let (handle, panel) = open_panel(cx, 1280., 800.);
        let mut vcx = VisualTestContext::from_window(handle, cx);

        vcx.update_window(handle, |_, window, cx| {
            panel.update(cx, |p, cx| {
                p.set_tab(BackupTab::Library, cx);
                p.update_prefs(cx, |b| {
                    b.schedule = BackupSchedule::Off;
                    b.before_updates = false;
                });
            });
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(vcx.debug_bounds("backup-keep-row").is_none());

        vcx.update_window(handle, |_, window, cx| {
            panel.update(cx, |p, cx| p.update_prefs(cx, |b| b.before_updates = true));
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(vcx.debug_bounds("backup-keep-row").is_some());

        vcx.update_window(handle, |_, window, cx| {
            panel.update(cx, |p, cx| {
                p.update_prefs(cx, |b| {
                    b.schedule = BackupSchedule::Daily;
                    b.before_updates = false;
                });
            });
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(vcx.debug_bounds("backup-keep-row").is_some());

        // Refreshing Ludusavi synchronizes the fresh detector handle into SyncPanel.
        let before = vcx.read(|cx| panel.read(cx).sync.read(cx).ludusavi_for_test());
        vcx.update_window(handle, |_, window, cx| {
            panel.update(cx, |p, cx| p.refresh_ludusavi(window, cx));
        })
        .unwrap();
        let (after_backup, after_sync) = vcx.read(|cx| {
            let p = panel.read(cx);
            (p.ludusavi.clone(), p.sync.read(cx).ludusavi_for_test())
        });
        assert_ne!(before, after_backup);
        assert_eq!(after_backup, after_sync);
    }
}
