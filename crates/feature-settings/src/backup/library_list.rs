//! Backups list and `Save & export` / `Restore from file…` header bar for
//! `Saves & backup -> Library backup`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Sizable as _, Size, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div,
};
use irori_core::util::format_bytes;
use irori_services_backups::backup_schedule::local_time;
use irori_services_backups::{BackupKind, ExportFormat};
use irori_ui::UiColors;
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, Pill, SectionCard, inline_empty_state};
use irori_ui::i18n::{t, t_args};

use crate::widgets::CAPSULE_RADIUS;

use super::{BackupPanel, file_name};

/// Backups listed before the "Show all" toggle.
const PREVIEW_BACKUPS: usize = 5;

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
        let c = UiColors::of(cx);
        let entity = cx.entity();

        let mut choose_btn =
            CapsuleBtn::outline("backup-choose", t("settings.backup.restore_from_file"));
        choose_btn.size = Size::XSmall;
        choose_btn.icon = Some(IconName::FolderOpen);
        choose_btn.loading = self.loading_backup;
        choose_btn.disabled = self.loading_backup;
        choose_btn.on_click = Some(Box::new(cx.listener(|this, _, w, cx| this.choose(w, cx))));

        let trailing = h_flex()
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
                        let (e_save, e_csv, e_json) =
                            (entity.clone(), entity.clone(), entity.clone());
                        menu.item(
                            PopupMenuItem::new(t("settings.backup.save_to_file"))
                                .icon(IconName::Save)
                                .on_click(move |_, w, cx| {
                                    e_save.update(cx, |this, cx| this.open_save_copy_dialog(w, cx));
                                }),
                        )
                        .separator()
                        .item(
                            PopupMenuItem::new(t("settings.backup.export_csv"))
                                .icon(IconName::FileSpreadsheet)
                                .on_click(move |_, w, cx| {
                                    e_csv.update(cx, |this, cx| {
                                        this.export(ExportFormat::Csv, w, cx);
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new(t("settings.backup.export_json"))
                                .icon(IconName::FileBraces)
                                .on_click(move |_, w, cx| {
                                    e_json.update(cx, |this, cx| {
                                        this.export(ExportFormat::Json, w, cx);
                                    });
                                }),
                        )
                    }),
            )
            .child(choose_btn)
            .into_any_element();

        let total = self.listed.len();
        let shown = if self.show_all_backups {
            total
        } else {
            total.min(PREVIEW_BACKUPS)
        };

        let mut rows: Vec<AnyElement> = if self.listed.is_empty() {
            vec![
                inline_empty_state(
                    IconName::ArchiveRestore,
                    t("settings.backup.list_empty"),
                    None,
                    cx,
                )
                .into_any_element(),
            ]
        } else {
            self.listed
                .iter()
                .take(shown)
                .enumerate()
                .map(|(ix, entry)| {
                    let path = entry.path.clone();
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
                    let mut restore_btn = CapsuleBtn::new(
                        ElementId::Name(format!("backup-restore-{ix}").into()),
                        CapsuleBtnVariant::Outline,
                    );
                    restore_btn.icon = Some(IconName::ArchiveRestore);
                    restore_btn.label = Some(t("settings.backup.restore_this"));
                    restore_btn.on_click =
                        Some(Box::new(cx.listener(move |this, _, w, cx| {
                            this.choose_listed(path.clone(), w, cx)
                        })));
                    h_flex()
                        .w_full()
                        .px_4()
                        .py_2p5()
                        .gap_3()
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .id(("backup-row-meta", ix))
                                .flex_1()
                                .min_w_0()
                                .gap_2()
                                .flex_wrap()
                                .items_center()
                                .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_medium()
                                        .child(local_time(&entry.created)),
                                )
                                .child(Pill::neutral(kind_label(&entry.kind)))
                                .when(entry.art, |r| {
                                    r.child(Pill::neutral(t("settings.backup.badge_with_art")))
                                })
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(c.muted)
                                        .whitespace_nowrap()
                                        .child(size_str),
                                ),
                        )
                        .child(restore_btn)
                        .into_any_element()
                })
                .collect()
        };

        if total > PREVIEW_BACKUPS {
            let show_all = self.show_all_backups;
            let mut toggle = CapsuleBtn::ghost(
                "backup-list-toggle",
                if show_all {
                    t("settings.backup.show_fewer")
                } else {
                    t_args("settings.backup.show_all", &[("count", &total.to_string())])
                },
            );
            toggle.size = Size::XSmall;
            toggle.icon = Some(if show_all {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            });
            toggle.on_click = Some(Box::new(cx.listener(|this, _, _, cx| {
                this.show_all_backups = !this.show_all_backups;
                cx.notify();
            })));
            rows.push(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_2()
                    .child(toggle)
                    .into_any_element(),
            );
        }

        SectionCard::new()
            .title(t("settings.backup.backups_restore_title"))
            .header_trailing(trailing)
            .rows(rows)
    }
}
