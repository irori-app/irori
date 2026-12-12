//! Backups list, inline restore/manual-save overlays trigger bar, and catalog
//! export card for `Saves & backup -> Library backup`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, IntoElement, ParentElement as _, SharedString, Styled as _, div};
use irori_services::backup_schedule::local_time;
use irori_services::{BackupKind, ExportFormat};
use irori_ui::i18n::{t, t_args};

use crate::widgets::group_panel;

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
        let (border, muted_fg, mono) = (
            theme.border,
            theme.muted_foreground,
            theme.mono_font_family.clone(),
        );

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
                        Button::new("backup-save-file-toggle")
                            .outline()
                            .xsmall()
                            .icon(IconName::Download)
                            .label(t("settings.backup.save_to_file"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.manual_save_open = !this.manual_save_open;
                                if this.manual_save_open {
                                    this.chosen = None;
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("backup-choose")
                            .outline()
                            .xsmall()
                            .icon(IconName::FolderOpen)
                            .label(t("settings.backup.restore_from_file"))
                            .on_click(cx.listener(|this, _, window, cx| this.choose(window, cx))),
                    ),
            );

        let manual_save = self.render_manual_save_overlay(cx);
        let restore_preview = self.render_restore_overlay(cx);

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
                let row = h_flex()
                    .w_full()
                    .px_4()
                    .py_2p5()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .when(ix > 0, |r| r.border_t_1().border_color(border))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .flex_wrap()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .child(local_time(&entry.created)),
                                    )
                                    .child(Tag::secondary().xsmall().outline().child(kind))
                                    .when(entry.art, |r| {
                                        r.child(
                                            Tag::secondary()
                                                .xsmall()
                                                .outline()
                                                .child(t("settings.backup.badge_with_art")),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .font_family(mono.clone())
                                    .truncate()
                                    .child(fname),
                            ),
                    )
                    .child(
                        Button::new(SharedString::from(format!("backup-restore-{ix}")))
                            .outline()
                            .small()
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
            .children(manual_save)
            .children(restore_preview)
            .child(list_card)
    }

    pub(super) fn render_export_card(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted_fg = cx.theme().muted_foreground;
        group_panel(cx).child(
            h_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_3()
                .flex_wrap()
                .items_center()
                .justify_between()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .child(t("settings.backup.export_catalog_label")),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted_fg)
                                .child(t("settings.backup.export_description")),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .flex_shrink_0()
                        .child(
                            Button::new("export-csv")
                                .outline()
                                .small()
                                .icon(IconName::FileSpreadsheet)
                                .label(t("settings.backup.export_csv"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.export(ExportFormat::Csv, window, cx)
                                })),
                        )
                        .child(
                            Button::new("export-json")
                                .outline()
                                .small()
                                .icon(IconName::FileBraces)
                                .label(t("settings.backup.export_json"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.export(ExportFormat::Json, window, cx)
                                })),
                        ),
                ),
        )
    }
}
