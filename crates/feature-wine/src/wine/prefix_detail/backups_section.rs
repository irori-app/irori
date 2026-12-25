//! Backups & Snapshots section of [`super::PrefixDetailView`], reusing
//! `irori_ui::prefix_backup` dialogs.

use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement as _, Styled as _, div};
use irori_services_prefixes::PrefixDetail;
use irori_ui::i18n::t;
use irori_ui::surface::surface_box;

use super::PrefixDetailView;
use crate::wine::ui::pill_btn;

impl PrefixDetailView {
    pub(super) fn render_backups_section(
        &self,
        detail: &PrefixDetail,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p_backup = detail.path.clone();
        let n_backup = detail.name.clone();
        let p_restore = detail.path.clone();
        let p_snaps = detail.path.clone();
        let n_snaps = detail.name.clone();

        surface_box(cx)
            .w_full()
            .p_4()
            .child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("manage.wine.prefixes.detail.backups_title")),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                pill_btn("pfx-detail-backup", t("manage.wine.prefixes.backup"))
                                    .outline()
                                    .icon(IconName::FileArchive)
                                    .on_click(move |_, w, cx| {
                                        irori_ui::prefix_backup::open_backup_prefix_dialog(
                                            p_backup.clone(),
                                            Some(n_backup.clone()),
                                            w,
                                            cx,
                                        );
                                    }),
                            )
                            .child(
                                pill_btn("pfx-detail-restore", t("manage.wine.prefixes.restore"))
                                    .outline()
                                    .icon(IconName::ArchiveRestore)
                                    .on_click(move |_, w, cx| {
                                        irori_ui::prefix_backup::open_restore_prefix_picker(
                                            Some(p_restore.clone()),
                                            None,
                                            w,
                                            cx,
                                        );
                                    }),
                            )
                            .child(
                                pill_btn("pfx-detail-snaps", t("manage.wine.prefixes.snapshots"))
                                    .outline()
                                    .icon(IconName::Clock)
                                    .on_click(move |_, w, cx| {
                                        irori_ui::prefix_backup::open_prefix_snapshots_dialog(
                                            p_snaps.clone(),
                                            Some(n_snaps.clone()),
                                            w,
                                            cx,
                                        );
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }
}
