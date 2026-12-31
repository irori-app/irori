//! Backup history list, undo banner, and conditional Wine registry toggle
//! for [`SaveBackupsPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems, uniform_list,
};
use irori_core::util;
use irori_services_backups::{BackupItem, GameBackups, RemoteBackupItem, newer_remote_backup};
use irori_settings_schema::SyncMode;

use irori_ui::i18n::{t, t_args};
use irori_ui::state::backend;
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_color;
use irori_ui::tooltip::plain as plain_tooltip;

use super::render::{CAPSULE_RADIUS, info_tip_cluster, neutral_capsule_tag};
use super::{Load, SaveBackupsPanel, VISIBLE_ROWS, when_label};

#[derive(Clone)]
enum HistoryRow {
    Local(BackupItem),
    Remote(RemoteBackupItem),
}

impl HistoryRow {
    fn when(&self) -> &str {
        match self {
            HistoryRow::Local(b) => &b.when,
            HistoryRow::Remote(r) => &r.backup.when,
        }
    }
}

fn device_display(name: &str) -> SharedString {
    if name.trim().is_empty() {
        t("ui.backups.another_computer")
    } else {
        SharedString::from(name.to_string())
    }
}

impl SaveBackupsPanel {
    /// Render the backup history list, undo banner, conditional Wine registry
    /// restore toggle, and backup folder path.
    ///
    /// When `embedded_footer` is `true`, includes a compact header bar suitable
    /// for sitting at the bottom of the `Local backups` card (when Cloud Saves
    /// occupies the second column, or when 0 backups exist in 1-column mode).
    pub fn render_history(
        &self,
        panel: Entity<Self>,
        embedded_footer: bool,
        cx: &App,
    ) -> Option<AnyElement> {
        let Load::Ready(backups) = &self.load else {
            return None;
        };
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let hairline = hairline_color(cx);
        let mono = theme.mono_font_family.clone();
        let shelf_bg = theme.muted.opacity(0.35);
        let total_backups = backups.backups.len() + backups.remote_backups.len();
        let has_items = total_backups > 0 || backups.undo.is_some();

        if !has_items {
            backups.title.as_ref()?;
            if embedded_footer {
                return Some(
                    div()
                        .w_full()
                        .px_4()
                        .py_3()
                        .bg(shelf_bg)
                        .text_xs()
                        .text_color(muted)
                        .child(t("ui.backups.none_yet"))
                        .into_any_element(),
                );
            }
            return Some(
                div()
                    .w_full()
                    .text_sm()
                    .text_color(muted)
                    .child(t("ui.backups.none_yet"))
                    .into_any_element(),
            );
        }

        let mut col = v_flex().w_full();
        let mut needs_top_border = false;

        if embedded_footer {
            let folder_text = backups
                .folder
                .as_ref()
                .map(|f| SharedString::from(f.display().to_string()));
            col = col.child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_2p5()
                    .bg(shelf_bg)
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(muted)
                                    .child(t("ui.backups.backups_heading").to_uppercase()),
                            )
                            .when(total_backups > 0, |row| {
                                row.child(neutral_capsule_tag(total_backups.to_string().into(), cx))
                            }),
                    )
                    .when_some(folder_text, |row, path| {
                        let tip = path.clone();
                        row.child(
                            div()
                                .id("ludusavi-embedded-folder")
                                .min_w_0()
                                .max_w(rems(14.))
                                .text_xs()
                                .font_family(mono.clone())
                                .text_color(muted)
                                .truncate()
                                .tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
                                .child(path),
                        )
                    }),
            );
            needs_top_border = true;
        }

        if let Some((when, _)) = backups.undo.clone() {
            col = col.child(self.render_undo_banner(when, panel.clone(), needs_top_border, cx));
            needs_top_border = true;
        }

        if let Some(banner) =
            self.render_newer_remote_banner(backups, panel.clone(), needs_top_border, cx)
        {
            col = col.child(banner);
            needs_top_border = true;
        }

        if total_backups > 0 {
            let list = self.render_backup_rows(backups, panel.clone(), cx);
            col = col.child(
                div()
                    .w_full()
                    .when(needs_top_border && self.embedded, |d| {
                        d.border_t_1().border_color(hairline)
                    })
                    .child(list),
            );
            needs_top_border = true;
        }

        if backups.wine_prefix.is_some() && total_backups > 0 {
            let reg_panel = panel.clone();
            let pad_x = if self.embedded { rems(1.0) } else { rems(0.0) };
            col = col.child(
                h_flex()
                    .w_full()
                    .px(pad_x)
                    .py_2p5()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .when(self.embedded, |d| d.bg(shelf_bg))
                    .when(needs_top_border, |d| d.border_t_1().border_color(hairline))
                    .child(info_tip_cluster(
                        "ludusavi-restore-registry",
                        t("ui.backups.restore_registry_short"),
                        t("ui.backups.restore_registry_help"),
                        true,
                        cx,
                    ))
                    .child(
                        Switch::new("ludusavi-restore-registry")
                            .checked(self.restore_registry)
                            .accessibility_label(t("ui.backups.restore_registry"))
                            .on_change(move |on: &bool, _, cx| {
                                let on = *on;
                                reg_panel.update(cx, |this, cx| {
                                    this.restore_registry = on;
                                    cx.notify();
                                });
                            }),
                    ),
            );
            needs_top_border = true;
        }

        if !embedded_footer && let Some(folder) = backups.folder.clone() {
            let full: SharedString = folder.display().to_string().into();
            let tip = full.clone();
            let pad_x = if self.embedded { rems(1.0) } else { rems(0.0) };
            col = col.child(
                div()
                    .id("ludusavi-backup-folder")
                    .w_full()
                    .px(pad_x)
                    .py_2()
                    .when(needs_top_border && self.embedded, |d| {
                        d.border_t_1().border_color(hairline)
                    })
                    .text_xs()
                    .text_color(muted)
                    .font_family(mono)
                    .truncate()
                    .tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
                    .child(full),
            );
        }

        Some(col.into_any_element())
    }

    fn render_undo_banner(
        &self,
        when: String,
        panel: Entity<Self>,
        needs_top_border: bool,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme();
        let hairline = hairline_color(cx);
        let busy = self.is_busy();
        let px_pad = if self.embedded { rems(1.0) } else { rems(0.75) };
        h_flex()
            .w_full()
            .px(px_pad)
            .py_2p5()
            .gap_3()
            .items_center()
            .justify_between()
            .bg(theme.primary.opacity(0.10))
            .when(needs_top_border, |d| d.border_t_1().border_color(hairline))
            .when(!self.embedded, |d| d.rounded(theme.radius).mb_2())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .font_medium()
                    .truncate()
                    .child(t_args(
                        "ui.backups.undo_short",
                        &[("when", &when_label(&when))],
                    )),
            )
            .child(
                Button::new("ludusavi-undo")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Undo2)
                    .label(t("ui.backups.undo"))
                    .loading(self.undoing)
                    .disabled(busy)
                    .on_click(move |_, window, cx| {
                        let w = when.clone();
                        panel.update(cx, |this, cx| {
                            this.request_undo(w, window, cx);
                        });
                    }),
            )
            .into_any_element()
    }

    fn render_newer_remote_banner(
        &self,
        backups: &GameBackups,
        panel: Entity<Self>,
        needs_top_border: bool,
        cx: &App,
    ) -> Option<AnyElement> {
        let remote = newer_remote_backup(&backups.backups, &backups.remote_backups)?.clone();
        let theme = cx.theme();
        let hairline = hairline_color(cx);
        let b = backend(cx);
        let running = b.is_running(&self.id);
        let offline_uncached = !remote.cached_locally
            && b.working_offline()
            && b.settings.app().sync.mode != SyncMode::Folder;
        let busy = self.is_busy();
        let key = SaveBackupsPanel::remote_key(&remote);
        let downloading = self.downloading_remote.as_deref() == Some(key.as_str());
        let restoring = self.restoring.as_deref() == Some(key.as_str());
        let px_pad = if self.embedded { rems(1.0) } else { rems(0.75) };
        let device = device_display(&remote.device_name);
        let when = when_label(&remote.backup.when);
        let mut btn = Button::new("ludusavi-newer-remote-restore")
            .primary()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::CloudDownload)
            .label(if downloading {
                t("ui.backups.downloading")
            } else {
                t("ui.backups.restore")
            })
            .loading(downloading || restoring)
            .disabled(busy || running || offline_uncached)
            .on_click(move |_, window, cx| {
                let remote = remote.clone();
                panel.update(cx, |this, cx| {
                    this.request_remote_restore(remote, window, cx);
                });
            });
        if running {
            btn = btn.tooltip(t("ui.backups.restore_busy_running"));
        } else if offline_uncached {
            btn = btn.tooltip(t("ui.backups.restore_offline_uncached"));
        }
        Some(
            h_flex()
                .w_full()
                .px(px_pad)
                .py_2p5()
                .gap_3()
                .items_center()
                .justify_between()
                .bg(theme.primary.opacity(0.10))
                .when(needs_top_border, |d| d.border_t_1().border_color(hairline))
                .when(!self.embedded, |d| d.rounded(theme.radius).mb_2())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .font_medium()
                        .truncate()
                        .child(t_args(
                            "ui.backups.newer_remote",
                            &[("device", &device), ("when", &when)],
                        )),
                )
                .child(btn)
                .into_any_element(),
        )
    }

    fn render_backup_rows(
        &self,
        backups: &GameBackups,
        panel: Entity<Self>,
        cx: &App,
    ) -> AnyElement {
        let mut items: Vec<HistoryRow> = backups
            .backups
            .iter()
            .cloned()
            .map(HistoryRow::Local)
            .chain(
                backups
                    .remote_backups
                    .iter()
                    .cloned()
                    .map(HistoryRow::Remote),
            )
            .collect();
        util::sort_by(&mut items, |a, b| b.when().cmp(a.when()));
        let count = items.len();
        let row_ctx = RowRenderCtx {
            panel,
            restoring: self.restoring.clone(),
            downloading_remote: self.downloading_remote.clone(),
            editing: self.editing.clone(),
            busy: self.is_busy(),
            running: backend(cx).is_running(&self.id),
            network_offline: backend(cx).working_offline()
                && backend(cx).settings.app().sync.mode != SyncMode::Folder,
            embedded: self.embedded,
            muted: cx.theme().muted_foreground,
            hairline: hairline_color(cx),
            danger_fg: legible(
                cx.theme().danger,
                &[cx.theme().secondary, cx.theme().background],
                TEXT_CONTRAST,
                cx,
            ),
        };

        uniform_list("ludusavi-backups", count, move |range, _, cx| {
            range
                .filter_map(|i| items.get(i).map(|b| (i, b.clone())))
                .map(|(i, row)| match row {
                    HistoryRow::Local(backup) => render_local_backup_row(i, backup, &row_ctx),
                    HistoryRow::Remote(remote) => render_remote_backup_row(i, remote, &row_ctx, cx),
                })
                .collect()
        })
        .track_scroll(&self.scroll)
        .h(rems(3.75 * count.min(VISIBLE_ROWS) as f32))
        .into_any_element()
    }
}

#[derive(Clone)]
struct RowRenderCtx {
    panel: Entity<SaveBackupsPanel>,
    restoring: Option<String>,
    downloading_remote: Option<String>,
    editing: Option<String>,
    busy: bool,
    running: bool,
    network_offline: bool,
    embedded: bool,
    muted: gpui_kit::Hsla,
    hairline: gpui_kit::Hsla,
    danger_fg: gpui_kit::Hsla,
}

fn backup_detail_line(backup: &BackupItem) -> String {
    let mut detail = vec![util::format_bytes(backup.bytes)];
    detail.push(if backup.differential {
        t("ui.backups.differential").to_string()
    } else {
        t("ui.backups.full").to_string()
    });
    if let Some(comment) = &backup.comment {
        detail.push(comment.clone());
    }
    detail.join(" · ")
}

fn render_local_backup_row(i: usize, backup: BackupItem, rctx: &RowRenderCtx) -> gpui_kit::Div {
    let loading = rctx.restoring.as_deref() == Some(backup.id.as_str());
    let edited = rctx.editing.as_deref() == Some(backup.id.as_str());
    let legacy = backup.id == ".";
    let locked = backup.locked;
    let (lock_p, rename_p, delete_p, restore_p) = (
        rctx.panel.clone(),
        rctx.panel.clone(),
        rctx.panel.clone(),
        rctx.panel.clone(),
    );
    let (lock_id, rename_backup, delete_backup) =
        (backup.id.clone(), backup.clone(), backup.clone());
    let pad_x = if rctx.embedded { rems(1.0) } else { rems(0.0) };

    h_flex()
        .w_full()
        .px(pad_x)
        .py_2()
        .gap_2()
        .items_center()
        .when(i > 0, |r| r.border_t_1().border_color(rctx.hairline))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .truncate()
                                .child(when_label(&backup.when)),
                        )
                        .when(locked, |row| {
                            row.child(
                                Icon::new(IconName::Lock)
                                    .xsmall()
                                    .flex_shrink_0()
                                    .text_color(rctx.muted),
                            )
                        }),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rctx.muted)
                        .truncate()
                        .child(backup_detail_line(&backup)),
                ),
        )
        .child(
            h_flex()
                .gap_0p5()
                .items_center()
                .flex_shrink_0()
                .child(
                    Button::new(("ludusavi-lock", i))
                        .ghost()
                        .xsmall()
                        .compact()
                        .rounded(CAPSULE_RADIUS)
                        .icon(if locked {
                            IconName::LockOpen
                        } else {
                            IconName::Lock
                        })
                        .accessibility_label(if locked {
                            t("ui.backups.unlock")
                        } else {
                            t("ui.backups.lock")
                        })
                        .tooltip(if locked {
                            t("ui.backups.unlock")
                        } else {
                            t("ui.backups.lock_help")
                        })
                        .loading(edited)
                        .disabled(rctx.busy || legacy)
                        .on_click(move |_, window, cx| {
                            let id = lock_id.clone();
                            lock_p.update(cx, |p, cx| p.set_locked(id, !locked, window, cx));
                        }),
                )
                .child(
                    Button::new(("ludusavi-rename", i))
                        .ghost()
                        .xsmall()
                        .compact()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Pencil)
                        .accessibility_label(t("ui.backups.rename"))
                        .tooltip(t("ui.backups.rename"))
                        .disabled(rctx.busy || legacy)
                        .on_click(move |_, window, cx| {
                            let backup = rename_backup.clone();
                            rename_p.update(cx, |p, cx| p.request_rename(backup, window, cx));
                        }),
                )
                .child(
                    Button::new(("ludusavi-delete", i))
                        .ghost()
                        .xsmall()
                        .compact()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Trash)
                        .when(!locked && !legacy && !rctx.busy, |b| {
                            b.text_color(rctx.danger_fg)
                        })
                        .accessibility_label(t("ui.backups.delete"))
                        .tooltip(if locked {
                            t("ui.backups.delete_locked")
                        } else {
                            t("ui.backups.delete")
                        })
                        .disabled(rctx.busy || legacy || locked)
                        .on_click(move |_, window, cx| {
                            let backup = delete_backup.clone();
                            delete_p.update(cx, |p, cx| p.request_delete(backup, window, cx));
                        }),
                )
                .child(
                    div().pl_1().child(
                        Button::new(("ludusavi-restore", i))
                            .outline()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::ArchiveRestore)
                            .label(t("ui.backups.restore"))
                            .loading(loading)
                            .disabled(rctx.busy)
                            .on_click(move |_, window, cx| {
                                let backup = backup.clone();
                                restore_p.update(cx, |p, cx| p.request_restore(backup, window, cx));
                            }),
                    ),
                ),
        )
}

fn render_remote_backup_row(
    i: usize,
    remote: RemoteBackupItem,
    rctx: &RowRenderCtx,
    cx: &App,
) -> gpui_kit::Div {
    let key = SaveBackupsPanel::remote_key(&remote);
    let downloading = rctx.downloading_remote.as_deref() == Some(key.as_str());
    let loading = downloading || rctx.restoring.as_deref() == Some(key.as_str());
    let offline_uncached = !remote.cached_locally && rctx.network_offline;
    let restore_p = rctx.panel.clone();
    let pad_x = if rctx.embedded { rems(1.0) } else { rems(0.0) };
    let device = device_display(&remote.device_name);
    let when = when_label(&remote.backup.when);
    let detail = backup_detail_line(&remote.backup);
    let mut restore_btn = Button::new(("ludusavi-remote-restore", i))
        .outline()
        .xsmall()
        .rounded(CAPSULE_RADIUS)
        .icon(IconName::CloudDownload)
        .label(if downloading {
            t("ui.backups.downloading")
        } else {
            t("ui.backups.restore")
        })
        .loading(loading)
        .disabled(rctx.busy || rctx.running || offline_uncached)
        .on_click(move |_, window, cx| {
            let remote = remote.clone();
            restore_p.update(cx, |p, cx| p.request_remote_restore(remote, window, cx));
        });
    if rctx.running {
        restore_btn = restore_btn.tooltip(t("ui.backups.restore_busy_running"));
    } else if offline_uncached {
        restore_btn = restore_btn.tooltip(t("ui.backups.restore_offline_uncached"));
    }

    h_flex()
        .w_full()
        .px(pad_x)
        .py_2()
        .gap_2()
        .items_center()
        .when(i > 0, |r| r.border_t_1().border_color(rctx.hairline))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .min_w_0()
                        .child(div().text_sm().font_medium().truncate().child(when))
                        .child(neutral_capsule_tag(device, cx)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rctx.muted)
                        .truncate()
                        .child(detail),
                ),
        )
        .child(h_flex().items_center().flex_shrink_0().child(restore_btn))
}
