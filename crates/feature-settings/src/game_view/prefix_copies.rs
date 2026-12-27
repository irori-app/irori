//! Per-prefix backups. Use the existing archive dialogs for export and import.
use super::GameSettingsView;
use crate::widgets::{ConfirmDialogSpec, group_panel, muted, open_confirm_dialog};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement as _, Styled as _, Window, div};
use irori_services::games::PrefixComponents as _;
use irori_services_backups::BackupsServiceExt as _;
use irori_ui::{UiColors, backend, i18n::t, prefix_backup};

pub(super) fn date(created: &str) -> String {
    if created.ends_with('Z')
        && let Some(stamp) = created.get(..19)
    {
        return format!("{} UTC", stamp.replace('T', " "));
    }
    created.to_string()
}

fn export_copy(src: std::path::PathBuf, w: &mut Window, cx: &mut Context<GameSettingsView>) {
    let rx = cx.prompt_for_new_path(
        std::path::Path::new("."),
        src.file_name().and_then(|n| n.to_str()),
    );
    w.spawn(cx, async move |cx| {
        let Ok(Ok(Some(dest))) = rx.await else {
            return;
        };
        let Ok(task) = cx.update(|_, cx| {
            irori_ui::run(cx, async move {
                let mut from = tokio::fs::File::open(src).await?;
                let mut to = tokio::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&dest)
                    .await?;
                tokio::io::copy(&mut from, &mut to).await?;
                to.sync_all().await?;
                Ok(())
            })
        }) else {
            return;
        };
        let result = task.await;
        cx.update(|w, cx| {
            w.push_notification(
                match result {
                    Ok(()) => Notification::success(t("settings.compat.exported")),
                    Err(e) => Notification::error(format!("{e:#}")),
                },
                cx,
            )
        })
        .ok();
    })
    .detach();
}

enum Operation {
    Take,
    Restore(String),
    Delete(String),
}

impl GameSettingsView {
    fn change_copy(&mut self, op: Operation, w: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.destination.path.clone() else {
            return;
        };
        if self.destination.busy {
            return;
        }
        self.destination.busy = true;
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move {
            anyhow::ensure!(b.component_prefix(&id)? == path, "Prefix changed");
            match op {
                Operation::Take => {
                    let keep = b.settings.app().backups.prefix_snapshots_keep;
                    Ok(
                        if b.take_prefix_snapshot(&path, "manual", keep)
                            .await?
                            .is_some()
                        {
                            "ui.prefix_backup.snap_taken"
                        } else {
                            "ui.prefix_backup.snap_skipped"
                        },
                    )
                }
                Operation::Restore(key) => {
                    b.restore_prefix_snapshot(&path, &key).await?;
                    Ok("ui.prefix_backup.restore_started_title")
                }
                Operation::Delete(key) => {
                    b.delete_prefix_snapshot(&path, &key).await?;
                    Ok("settings.compat.deleted")
                }
            }
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, w, cx| {
                this.destination.busy = false;
                w.push_notification(
                    match result {
                        Ok(key) => Notification::info(t(key)),
                        Err(e) => Notification::error(format!("{e:#}")),
                    },
                    cx,
                );
                this.refresh_destination(w, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn confirm_copy(&self, key: String, delete: bool, w: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        let dest = self.destination.path.clone();
        let Some(copy) = self.destination.copies.iter().find(|s| s.id == key) else {
            return;
        };
        let label = if delete {
            "ui.prefix_backup.snap_delete"
        } else {
            "ui.prefix_backup.snap_restore"
        };
        let detail = if delete {
            "ui.prefix_backup.snap_delete_confirm_body"
        } else {
            "settings.compat.rollback"
        };
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "compat-copy",
                icon: IconName::RotateCcw,
                title: t(label),
                description: format!(
                    "{} · {}\n{}\n{}",
                    date(&copy.created),
                    self.title(cx),
                    copy.prefix_path,
                    t(detail)
                )
                .into(),
                confirm_label: t(label),
                danger: true,
            },
            move |w, cx| {
                view.update(cx, |this, cx| {
                    if this.destination.path == dest {
                        this.change_copy(
                            if delete {
                                Operation::Delete(key.clone())
                            } else {
                                Operation::Restore(key.clone())
                            },
                            w,
                            cx,
                        );
                    }
                })
                .ok();
            },
            w,
            cx,
        );
    }

    pub(super) fn prefix_copies(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let d = &self.destination;
        let Some(path) = d.path.clone() else {
            return self.destination_card(false, cx).into_any_element();
        };
        let c = UiColors::of(cx);
        let mut list = group_panel(cx);
        if d.copies.is_empty() {
            list = list.child(
                div()
                    .p_4()
                    .child(muted(t("ui.prefix_backup.snap_empty"), cx)),
            );
        }
        for (i, s) in d.copies.iter().enumerate() {
            let restore = s.id.clone();
            let delete = s.id.clone();
            let archive = s.archive_path.clone();
            let reason = t(match s.reason.as_str() {
                "winetricks" => "ui.prefix_backup.snap_reason_winetricks",
                "protontricks" => "ui.prefix_backup.snap_reason_protontricks",
                "before_restore" => "ui.prefix_backup.snap_reason_before_restore",
                "wine_change" => "ui.prefix_backup.snap_reason_wine_change",
                _ => "ui.prefix_backup.snap_reason_manual",
            });
            list = list.child(
                h_flex()
                    .p_3()
                    .gap_2()
                    .flex_wrap()
                    .border_b_1()
                    .border_color(c.hairline)
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1()
                            .child(date(&s.created))
                            .child(muted(
                                format!(
                                    "{} · {}",
                                    reason,
                                    irori_core::util::format_bytes(s.archive_bytes)
                                ),
                                cx,
                            )),
                    )
                    .child(
                        Button::new(("compat-restore", i))
                            .small()
                            .outline()
                            .icon(IconName::RotateCcw)
                            .label(t("ui.prefix_backup.snap_restore"))
                            .disabled(d.busy)
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.confirm_copy(restore.clone(), false, w, cx)
                            })),
                    )
                    .child(
                        Button::new(("compat-export", i))
                            .small()
                            .ghost()
                            .icon(IconName::Download)
                            .tooltip(t("settings.compat.export"))
                            .on_click(cx.listener(move |_, _, w, cx| {
                                export_copy(archive.clone(), w, cx);
                            })),
                    )
                    .child(
                        Button::new(("compat-delete", i))
                            .small()
                            .ghost()
                            .icon(IconName::Trash)
                            .tooltip(t("ui.prefix_backup.snap_delete"))
                            .disabled(d.busy)
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.confirm_copy(delete.clone(), true, w, cx)
                            })),
                    ),
            );
        }
        let export_path = path.clone();
        let auto = t("settings.compat.automatic");
        v_flex()
            .gap_4()
            .w_full()
            .child(
                group_panel(cx).p_3().child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .child(div().flex_1().child(t("ui.prefix_backup.snapshots_title")))
                        .child(
                            Button::new("compat-refresh")
                                .ghost()
                                .icon(IconName::RefreshCw)
                                .tooltip(t("settings.common.try_again"))
                                .disabled(d.busy)
                                .on_click(
                                    cx.listener(|this, _, w, cx| this.refresh_destination(w, cx)),
                                ),
                        )
                        .child(
                            Button::new("compat-import")
                                .outline()
                                .icon(IconName::FolderOpen)
                                .label(t("settings.compat.import"))
                                .disabled(d.busy)
                                .on_click(cx.listener(move |_, _, w, cx| {
                                    prefix_backup::open_restore_prefix_picker(
                                        Some(path.clone()),
                                        None,
                                        w,
                                        cx,
                                    )
                                })),
                        )
                        .child(
                            Button::new("compat-export-prefix")
                                .outline()
                                .icon(IconName::Download)
                                .label(t("settings.compat.export"))
                                .disabled(d.busy)
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    prefix_backup::open_backup_prefix_dialog(
                                        export_path.clone(),
                                        Some(this.title(cx).to_string()),
                                        w,
                                        cx,
                                    )
                                })),
                        )
                        .child(
                            Button::new("compat-snapshot")
                                .primary()
                                .icon(IconName::Plus)
                                .label(t("ui.prefix_backup.snap_take_now"))
                                .loading(d.busy)
                                .disabled(d.busy)
                                .on_click(cx.listener(|this, _, w, cx| {
                                    this.change_copy(Operation::Take, w, cx)
                                })),
                        ),
                ),
            )
            .child(list)
            .child(
                group_panel(cx).p_3().child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_normal()
                                .child(auto.clone()),
                        )
                        .child(
                            Switch::new("compat-auto")
                                .checked(
                                    backend(cx)
                                        .settings
                                        .app()
                                        .backups
                                        .prefix_snapshots_before_tools,
                                )
                                .accessibility_label(auto)
                                .on_change(cx.listener(|_, v: &bool, _, cx| {
                                    backend(cx).settings.update_app(|s| {
                                        s.backups.prefix_snapshots_before_tools = *v
                                    });
                                    cx.notify();
                                })),
                        ),
                ),
            )
            .children(d.path.as_ref().map(|p| muted(p.display().to_string(), cx)))
            .into_any_element()
    }
}
