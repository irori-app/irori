//! Backups list and `Save & export` / `Restore from file…` header bar for
//! `Saves & backup -> Library backup`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div,
};
use irori_core::util::format_bytes;
use irori_services::backup_schedule::local_time;
use irori_services::{BackupKind, ExportFormat};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use crate::widgets::{CAPSULE_RADIUS, group_panel, neutral_pill_tag, plain_tooltip};

use super::{BackupPanel, file_name};

/// Backups listed before the "Show all" toggle.
const PREVIEW_BACKUPS: usize = 5;

/// What kind of backup a listed one is.
fn kind_label(kind: &BackupKind) -> SharedString {
    match kind {
        BackupKind::Scheduled => t("settings.backup.kind_scheduled"),
        BackupKind::BeforeUpdate(version) => t_args(
            "settings.backup.kind_before_update",
            &[("version", version)],
        ),
        BackupKind::Other => t("settings.backup.kind_other"),
    }
}

impl BackupPanel {
    pub(super) fn render_backups_restore_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let border = hairline_color(cx);
        let muted_fg = theme.muted_foreground;
        let entity = cx.entity();

        let section_bar = h_flex()
            .w_full()
            .pt_4()
            .pb_1()
            .gap_2()
            .flex_wrap()
            .items_center()
            .justify_between()
            .child(irori_ui::style::caption(
                t("settings.backup.backups_restore_title"),
                cx,
            ))
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("backup-save-export-menu")
                            .outline()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Download)
                            .label(t("settings.backup.save_export_menu"))
                            .dropdown_caret(true)
                            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                                let ent_save = entity.clone();
                                let ent_csv = entity.clone();
                                let ent_json = entity.clone();
                                menu.item(
                                    PopupMenuItem::new(t("settings.backup.save_to_file"))
                                        .icon(IconName::Save)
                                        .on_click(move |_, window, cx| {
                                            ent_save.update(cx, |this, cx| {
                                                this.open_save_copy_dialog(window, cx);
                                            });
                                        }),
                                )
                                .separator()
                                .item(
                                    PopupMenuItem::new(t("settings.backup.export_csv"))
                                        .icon(IconName::FileSpreadsheet)
                                        .on_click(move |_, window, cx| {
                                            ent_csv.update(cx, |this, cx| {
                                                this.export(ExportFormat::Csv, window, cx);
                                            });
                                        }),
                                )
                                .item(
                                    PopupMenuItem::new(t("settings.backup.export_json"))
                                        .icon(IconName::FileBraces)
                                        .on_click(move |_, window, cx| {
                                            ent_json.update(cx, |this, cx| {
                                                this.export(ExportFormat::Json, window, cx);
                                            });
                                        }),
                                )
                            }),
                    )
                    .child(
                        Button::new("backup-choose")
                            .outline()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::FolderOpen)
                            .label(t("settings.backup.restore_from_file"))
                            .on_click(cx.listener(|this, _, window, cx| this.choose(window, cx))),
                    ),
            );

        // Backup list card
        let total = self.listed.len();
        let shown = if self.show_all_backups {
            total
        } else {
            total.min(PREVIEW_BACKUPS)
        };
        let mut list_card = group_panel(cx);
        if self.listed.is_empty() {
            list_card = list_card.child(
                div()
                    .px_4()
                    .py_3()
                    .text_sm()
                    .text_color(muted_fg)
                    .child(t("settings.backup.list_empty")),
            );
        } else {
            for (ix, entry) in self.listed.iter().take(shown).enumerate() {
                let path = entry.path.clone();
                let kind = kind_label(&entry.kind);
                let fname = file_name(&entry.path);
                let size_str = format_bytes(entry.size);
                let tip = t_args(
                    if entry.art {
                        "settings.backup.row_tooltip_with_art"
                    } else {
                        "settings.backup.row_tooltip"
                    },
                    &[("file", &fname), ("size", &size_str)],
                );
                let row = h_flex()
                    .w_full()
                    .px_4()
                    .py_2p5()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .when(ix > 0, |r| r.border_t_1().border_color(border))
                    .child(
                        h_flex()
                            .id(("backup-row-meta", ix))
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .flex_wrap()
                            .items_center()
                            .tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .child(local_time(&entry.created)),
                            )
                            .child(neutral_pill_tag(kind, cx))
                            .when(entry.art, |r| {
                                r.child(neutral_pill_tag(t("settings.backup.badge_with_art"), cx))
                            })
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .whitespace_nowrap()
                                    .child(size_str),
                            ),
                    )
                    .child(
                        Button::new(SharedString::from(format!("backup-restore-{ix}")))
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::ArchiveRestore)
                            .label(t("settings.backup.restore_this"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.choose_listed(path.clone(), window, cx)
                            })),
                    );
                list_card = list_card.child(row);
            }
            if total > PREVIEW_BACKUPS {
                let show_all = self.show_all_backups;
                let label = if show_all {
                    t("settings.backup.show_fewer")
                } else {
                    t_args("settings.backup.show_all", &[("count", &total.to_string())])
                };
                list_card = list_card.child(
                    h_flex()
                        .w_full()
                        .px_4()
                        .py_2()
                        .border_t_1()
                        .border_color(border)
                        .child(
                            Button::new("backup-list-toggle")
                                .ghost()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .icon(if show_all {
                                    IconName::ChevronUp
                                } else {
                                    IconName::ChevronDown
                                })
                                .label(label)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.show_all_backups = !this.show_all_backups;
                                    cx.notify();
                                })),
                        ),
                );
            }
        }

        v_flex()
            .w_full()
            .gap_2()
            .child(section_bar)
            .child(list_card)
    }
}
