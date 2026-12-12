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
use irori_services::GameBackups;

use crate::i18n::{t, t_args};
use crate::style::{TEXT_CONTRAST, legible};
use crate::surface::hairline_color;
use crate::tooltip::plain as plain_tooltip;

use super::render::{CAPSULE_RADIUS, info_tip_cluster, neutral_capsule_tag};
use super::{Load, SaveBackupsPanel, VISIBLE_ROWS, when_label};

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
        let has_items = !backups.backups.is_empty() || backups.undo.is_some();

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
                            .when(!backups.backups.is_empty(), |row| {
                                row.child(neutral_capsule_tag(
                                    backups.backups.len().to_string().into(),
                                    cx,
                                ))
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
            let undo_panel = panel.clone();
            let accent_bg = theme.primary.opacity(0.10);
            let busy = self.is_busy();
            let px_pad = if self.embedded { rems(1.0) } else { rems(0.75) };
            col = col.child(
                h_flex()
                    .w_full()
                    .px(px_pad)
                    .py_2p5()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .bg(accent_bg)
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
                                undo_panel.update(cx, |this, cx| {
                                    this.request_undo(w, window, cx);
                                });
                            }),
                    ),
            );
            needs_top_border = true;
        }

        if !backups.backups.is_empty() {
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

        if backups.wine_prefix.is_some() && !backups.backups.is_empty() {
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

    fn render_backup_rows(
        &self,
        backups: &GameBackups,
        panel: Entity<Self>,
        cx: &App,
    ) -> AnyElement {
        let items = backups.backups.clone();
        let count = items.len();
        let restoring = self.restoring.clone();
        let editing = self.editing.clone();
        let busy = self.is_busy();
        let embedded = self.embedded;
        let muted = cx.theme().muted_foreground;
        let hairline = hairline_color(cx);
        let danger_fg = legible(
            cx.theme().danger,
            &[cx.theme().secondary, cx.theme().background],
            TEXT_CONTRAST,
            cx,
        );

        uniform_list("ludusavi-backups", count, move |range, _, _| {
            range
                .filter_map(|i| items.get(i).map(|b| (i, b.clone())))
                .map(|(i, backup)| {
                    let mut detail = vec![util::format_bytes(backup.bytes)];
                    detail.push(if backup.differential {
                        t("ui.backups.differential").to_string()
                    } else {
                        t("ui.backups.full").to_string()
                    });
                    if let Some(comment) = &backup.comment {
                        detail.push(comment.clone());
                    }
                    let loading = restoring.as_deref() == Some(backup.id.as_str());
                    let edited = editing.as_deref() == Some(backup.id.as_str());
                    let legacy = backup.id == ".";
                    let locked = backup.locked;
                    let (lock_p, rename_p, delete_p, restore_p) =
                        (panel.clone(), panel.clone(), panel.clone(), panel.clone());
                    let (lock_id, rename_backup, delete_backup) =
                        (backup.id.clone(), backup.clone(), backup.clone());
                    let pad_x = if embedded { rems(1.0) } else { rems(0.0) };

                    h_flex()
                        .w_full()
                        .px(pad_x)
                        .py_2()
                        .gap_2()
                        .items_center()
                        .when(i > 0, |r| r.border_t_1().border_color(hairline))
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
                                                    .text_color(muted),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .truncate()
                                        .child(detail.join(" · ")),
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
                                        .disabled(busy || legacy)
                                        .on_click(move |_, window, cx| {
                                            let id = lock_id.clone();
                                            lock_p.update(cx, |p, cx| {
                                                p.set_locked(id, !locked, window, cx)
                                            });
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
                                        .disabled(busy || legacy)
                                        .on_click(move |_, window, cx| {
                                            let backup = rename_backup.clone();
                                            rename_p.update(cx, |p, cx| {
                                                p.request_rename(backup, window, cx)
                                            });
                                        }),
                                )
                                .child(
                                    Button::new(("ludusavi-delete", i))
                                        .ghost()
                                        .xsmall()
                                        .compact()
                                        .rounded(CAPSULE_RADIUS)
                                        .icon(IconName::Trash)
                                        .when(!locked && !legacy && !busy, |b| {
                                            b.text_color(danger_fg)
                                        })
                                        .accessibility_label(t("ui.backups.delete"))
                                        .tooltip(if locked {
                                            t("ui.backups.delete_locked")
                                        } else {
                                            t("ui.backups.delete")
                                        })
                                        .disabled(busy || legacy || locked)
                                        .on_click(move |_, window, cx| {
                                            let backup = delete_backup.clone();
                                            delete_p.update(cx, |p, cx| {
                                                p.request_delete(backup, window, cx)
                                            });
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
                                            .disabled(busy)
                                            .on_click(move |_, window, cx| {
                                                let backup = backup.clone();
                                                restore_p.update(cx, |p, cx| {
                                                    p.request_restore(backup, window, cx)
                                                });
                                            }),
                                    ),
                                ),
                        )
                })
                .collect()
        })
        .track_scroll(&self.scroll)
        .h(rems(3.75 * count.min(VISIBLE_ROWS) as f32))
        .into_any_element()
    }
}
