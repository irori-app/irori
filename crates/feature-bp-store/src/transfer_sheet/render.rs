//! Renderers for [`super::TransferSheetState`].

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::util::format_bytes;
use irori_services::CopySourceGame;
use irori_services_backups::PrefixBackupOptions;
use irori_ui::i18n::{t, t_args};
use irori_ui_dialogs::settings_transfer::{format_setting_value, setting_key_label};

use super::TransferSheetState;
use crate::BpStoreView;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::row_helpers::{
    bp_centered_overlay, bp_muted, bp_muted_xs, bp_toggle_pill,
};
use irori_ui_bigpicture::tab_rail::{bp_sheet_box, bp_status_banner};

struct SheetContent {
    title: SharedString,
    subtitle: SharedString,
    header_extras: Vec<AnyElement>,
    rows: Vec<AnyElement>,
}

struct ToggleRowCfg {
    id: SharedString,
    icon: IconName,
    label: SharedString,
    on: bool,
    focused: bool,
}

impl BpStoreView {
    fn transfer_toggle_row(
        cfg: ToggleRowCfg,
        c: Colors,
        on_click: impl Fn(&mut Self, &mut gpui_kit::Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ToggleRowCfg {
            id,
            icon,
            label,
            on,
            focused,
        } = cfg;
        let fg = if focused {
            c.primary_foreground
        } else {
            c.foreground
        };
        h_flex()
            .id(id)
            .w_full()
            .min_w_0()
            .h(rems(3.1))
            .px_4()
            .gap_3()
            .items_center()
            .justify_between()
            .rounded(c.radius)
            .cursor_pointer()
            .when(focused, |d| d.bg(c.primary).shadow_sm())
            .when(!focused, |d| {
                d.bg(c.foreground.opacity(0.05))
                    .hover(|h| h.bg(c.foreground.opacity(0.10)))
            })
            .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .items_center()
                    .child(Icon::new(icon).small().flex_shrink_0().text_color(fg))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_base()
                            .font_medium()
                            .text_color(fg)
                            .child(label),
                    ),
            )
            .child(div().flex_shrink_0().child(bp_toggle_pill(on, c)))
            .into_any_element()
    }

    pub(crate) fn render_transfer_sheet(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(state) = &self.transfer_sheet else {
            return div().into_any_element();
        };
        let content = match state {
            TransferSheetState::CopyPickSource { sources, ix, .. } => {
                self.render_copy_pick_rows(sources.as_deref(), *ix, c, cx)
            }
            TransferSheetState::SettingsPreview { .. } => {
                self.render_settings_preview_rows(state, c, cx)
            }
            TransferSheetState::PrefixBackup { .. } => self.render_prefix_backup_rows(state, c, cx),
            TransferSheetState::PrefixRestore { .. } => {
                self.render_prefix_restore_rows(state, c, cx)
            }
        };

        let dialog = bp_sheet_box(
            "bp-transfer-sheet",
            Role::Dialog,
            content.title.clone(),
            40.0,
            m.width - 2.0 * m.gutter,
            c,
        )
        .max_h(rems((m.height - 6.0).max(20.0)))
        .p_6()
        .gap_4()
        .child(
            v_flex()
                .w_full()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_2xl()
                        .font_bold()
                        .truncate()
                        .child(content.title),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .child(bp_muted(content.subtitle, c)),
                ),
        )
        .children((!content.header_extras.is_empty()).then(|| {
            v_flex()
                .w_full()
                .min_w_0()
                .gap_1p5()
                .children(content.header_extras)
        }))
        .child(
            v_flex()
                .id("bp-transfer-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.transfer_scroll)
                .gap_1p5()
                .children(content.rows),
        );

        bp_centered_overlay("bp-transfer-sheet-in", dialog.into_any_element())
    }

    fn render_copy_pick_rows(
        &self,
        sources: Option<&[CopySourceGame]>,
        ix: usize,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> SheetContent {
        let mut extras = Vec::new();
        let rows = match sources {
            None => {
                extras.push(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(Spinner::new())
                        .child(bp_muted(t("bigpicture.transfer.loading_sources"), c))
                        .into_any_element(),
                );
                Vec::new()
            }
            Some([]) => {
                extras.push(bp_muted(t("bigpicture.transfer.no_sources"), c).into_any_element());
                vec![Self::simple_row(
                    "bp-tr-close".into(),
                    IconName::X,
                    t("bigpicture.transfer.close"),
                    true,
                    c,
                    |this, _, cx| {
                        this.transfer_sheet = None;
                        this.transfer_task = None;
                        this.set_overlay(None, cx);
                        cx.notify();
                    },
                    cx,
                )]
            }
            Some(list) => {
                let ix = ix.min(list.len().saturating_sub(1));
                list.iter()
                    .enumerate()
                    .map(|(i, s)| {
                        let label: SharedString =
                            format!("{} ({})", s.title, s.override_count).into();
                        Self::simple_row(
                            format!("bp-copy-src-{i}").into(),
                            IconName::Gamepad2,
                            label,
                            i == ix,
                            c,
                            move |this, window, cx| {
                                if let Some(TransferSheetState::CopyPickSource {
                                    ix: cur, ..
                                }) = &mut this.transfer_sheet
                                {
                                    *cur = i;
                                }
                                this.activate_transfer_sheet_row(window, cx);
                            },
                            cx,
                        )
                    })
                    .collect()
            }
        };
        SheetContent {
            title: t("bigpicture.transfer.copy_title"),
            subtitle: t("bigpicture.transfer.pick_source_hint"),
            header_extras: extras,
            rows,
        }
    }

    fn render_settings_preview_rows(
        &self,
        state: &TransferSheetState,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> SheetContent {
        let TransferSheetState::SettingsPreview {
            source_label,
            is_copy,
            plans,
            applying,
            ix,
            ..
        } = state
        else {
            return SheetContent {
                title: SharedString::default(),
                subtitle: SharedString::default(),
                header_extras: Vec::new(),
                rows: Vec::new(),
            };
        };
        let (is_copy, applying, ix) = (*is_copy, *applying, *ix);
        let change_count: usize = plans.iter().map(|p| p.changes.len()).sum();
        let skipped_count: usize = plans.iter().map(|p| p.skipped.len()).sum();
        let on_label = t("bigpicture.toggle.on");
        let off_label = t("bigpicture.toggle.off");
        let empty_label = t("bigpicture.transfer.value_empty");
        let mut extras: Vec<AnyElement> = Vec::new();
        if let Some(plan) = plans.first() {
            for ch in plan.changes.iter().take(6) {
                let label = setting_key_label(&ch.key);
                let val = format_setting_value(
                    &ch.after,
                    on_label.as_ref(),
                    off_label.as_ref(),
                    empty_label.as_ref(),
                );
                extras.push(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(c.muted_foreground)
                                .child(label),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .font_medium()
                                .text_color(c.foreground)
                                .child(val),
                        )
                        .into_any_element(),
                );
            }
            if plan.changes.len() > 6 {
                let extra_count = (plan.changes.len() - 6).to_string();
                extras.push(
                    bp_muted_xs(
                        t_args(
                            "bigpicture.transfer.more_changes",
                            &[("count", &extra_count)],
                        ),
                        c,
                    )
                    .into_any_element(),
                );
            }
        }
        if skipped_count > 0 {
            let skipped_text = if skipped_count == 1 {
                t("bigpicture.transfer.skipped_toggle_one")
            } else {
                t_args(
                    "bigpicture.transfer.skipped_toggle_other",
                    &[("count", &skipped_count.to_string())],
                )
            };
            extras.push(bp_muted_xs(skipped_text, c).into_any_element());
        }
        let mut rows: Vec<AnyElement> = Vec::new();
        let clamped_ix = ix.min(if change_count > 0 { 1 } else { 0 });
        if change_count > 0 {
            rows.push(Self::overlay_row(
                "bp-tr-apply".into(),
                IconName::Check,
                t("bigpicture.transfer.apply"),
                (clamped_ix == 0, false, applying),
                c,
                |this, window, cx| {
                    if let Some(TransferSheetState::SettingsPreview { ix: cur, .. }) =
                        &mut this.transfer_sheet
                    {
                        *cur = 0;
                    }
                    this.activate_transfer_sheet_row(window, cx);
                },
                cx,
            ));
        }
        rows.push(Self::simple_row(
            "bp-tr-cancel".into(),
            IconName::X,
            t("bigpicture.transfer.cancel"),
            change_count == 0 || clamped_ix == 1,
            c,
            |this, _, cx| {
                this.transfer_sheet = None;
                this.transfer_task = None;
                this.set_overlay(None, cx);
                cx.notify();
            },
            cx,
        ));
        let target_name = plans.first().map(|p| p.title.as_str()).unwrap_or_default();
        let sub = if change_count == 0 {
            t("bigpicture.transfer.no_changes")
        } else if change_count == 1 {
            t_args(
                "bigpicture.transfer.summary_single_one",
                &[("source", source_label), ("target", target_name)],
            )
        } else {
            t_args(
                "bigpicture.transfer.summary_single_other",
                &[
                    ("count", &change_count.to_string()),
                    ("source", source_label),
                    ("target", target_name),
                ],
            )
        };
        let title = if is_copy {
            t("bigpicture.transfer.copy_title")
        } else {
            t("bigpicture.transfer.import_title")
        };
        SheetContent {
            title,
            subtitle: sub,
            header_extras: extras,
            rows,
        }
    }

    fn render_prefix_backup_rows(
        &self,
        state: &TransferSheetState,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> SheetContent {
        let TransferSheetState::PrefixBackup {
            display_name,
            inspection,
            error,
            skip_install_dirs,
            skip_caches,
            stopping,
            ix,
            ..
        } = state
        else {
            return SheetContent {
                title: SharedString::default(),
                subtitle: SharedString::default(),
                header_extras: Vec::new(),
                rows: Vec::new(),
            };
        };
        let (skip_install_dirs, skip_caches, stopping) =
            (*skip_install_dirs, *skip_caches, *stopping);
        let inspection = inspection.as_deref();
        let error = error.as_deref();
        let mut extras: Vec<AnyElement> = Vec::new();
        let mut rows: Vec<AnyElement> = Vec::new();
        let sub = if let Some(err) = error {
            extras.push(
                bp_status_banner(
                    IconName::TriangleAlert,
                    c.danger,
                    t("bigpicture.transfer.start_failed"),
                    Some(err.to_string().into()),
                    c,
                )
                .into_any_element(),
            );
            rows.push(Self::simple_row(
                "bp-pb-close".into(),
                IconName::X,
                t("bigpicture.transfer.close"),
                true,
                c,
                |this, _, cx| {
                    this.transfer_sheet = None;
                    this.transfer_task = None;
                    this.set_overlay(None, cx);
                    cx.notify();
                },
                cx,
            ));
            SharedString::from(display_name.to_string())
        } else if let Some(info) = inspection {
            let busy = info.is_busy();
            let confirm_ix = if busy { 3 } else { 2 };
            let ix = (*ix).min(confirm_ix);
            let est = info.estimate.estimated_bytes(&PrefixBackupOptions {
                skip_install_dirs,
                skip_caches,
                ..Default::default()
            });
            rows.push(Self::transfer_toggle_row(
                ToggleRowCfg {
                    id: "bp-pb-installs".into(),
                    icon: IconName::Folder,
                    label: t("bigpicture.transfer.skip_install_dirs"),
                    on: skip_install_dirs,
                    focused: ix == 0,
                },
                c,
                |this, window, cx| {
                    if let Some(TransferSheetState::PrefixBackup { ix: cur, .. }) =
                        &mut this.transfer_sheet
                    {
                        *cur = 0;
                    }
                    this.activate_transfer_sheet_row(window, cx);
                },
                cx,
            ));
            rows.push(Self::transfer_toggle_row(
                ToggleRowCfg {
                    id: "bp-pb-caches".into(),
                    icon: IconName::Trash,
                    label: t("bigpicture.transfer.skip_caches"),
                    on: skip_caches,
                    focused: ix == 1,
                },
                c,
                |this, window, cx| {
                    if let Some(TransferSheetState::PrefixBackup { ix: cur, .. }) =
                        &mut this.transfer_sheet
                    {
                        *cur = 1;
                    }
                    this.activate_transfer_sheet_row(window, cx);
                },
                cx,
            ));
            if busy {
                rows.push(Self::overlay_row(
                    "bp-pb-stop".into(),
                    IconName::TriangleAlert,
                    t("bigpicture.transfer.stop_wine"),
                    (ix == 2, true, stopping),
                    c,
                    |this, window, cx| {
                        if let Some(TransferSheetState::PrefixBackup { ix: cur, .. }) =
                            &mut this.transfer_sheet
                        {
                            *cur = 2;
                        }
                        this.activate_transfer_sheet_row(window, cx);
                    },
                    cx,
                ));
            }
            rows.push(Self::simple_row(
                "bp-pb-confirm".into(),
                IconName::FileArchive,
                if busy {
                    t("bigpicture.transfer.stop_and_backup")
                } else {
                    t("bigpicture.transfer.backup_cta")
                },
                ix == confirm_ix,
                c,
                move |this, window, cx| {
                    if let Some(TransferSheetState::PrefixBackup { ix: cur, .. }) =
                        &mut this.transfer_sheet
                    {
                        *cur = confirm_ix;
                    }
                    this.activate_transfer_sheet_row(window, cx);
                },
                cx,
            ));
            SharedString::from(format!("{display_name} · {}", format_bytes(est)))
        } else {
            extras.push(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(Spinner::new())
                    .child(bp_muted(t("bigpicture.transfer.inspecting"), c))
                    .into_any_element(),
            );
            SharedString::from(display_name.to_string())
        };
        SheetContent {
            title: t("bigpicture.transfer.backup_title"),
            subtitle: sub,
            header_extras: extras,
            rows,
        }
    }

    fn render_prefix_restore_rows(
        &self,
        state: &TransferSheetState,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> SheetContent {
        let TransferSheetState::PrefixRestore {
            plan,
            error,
            dest_dir,
            dest_exists,
            overwrite,
            apply_settings,
            ix,
            ..
        } = state
        else {
            return SheetContent {
                title: SharedString::default(),
                subtitle: SharedString::default(),
                header_extras: Vec::new(),
                rows: Vec::new(),
            };
        };
        let (dest_exists, overwrite, apply_settings) = (*dest_exists, *overwrite, *apply_settings);
        let plan = plan.as_deref();
        let error = error.as_deref();
        let mut extras: Vec<AnyElement> = Vec::new();
        let mut rows: Vec<AnyElement> = Vec::new();
        let sub = if let Some(err) = error {
            extras.push(
                bp_status_banner(
                    IconName::TriangleAlert,
                    c.danger,
                    t("bigpicture.transfer.restore_start_failed"),
                    Some(err.to_string().into()),
                    c,
                )
                .into_any_element(),
            );
            rows.push(Self::simple_row(
                "bp-pr-close".into(),
                IconName::X,
                t("bigpicture.transfer.close"),
                true,
                c,
                |this, _, cx| {
                    this.transfer_sheet = None;
                    this.transfer_task = None;
                    this.set_overlay(None, cx);
                    cx.notify();
                },
                cx,
            ));
            SharedString::default()
        } else if let Some(p) = plan {
            if let Some(wine) = &p.manifest.wine_version
                && !p.wine_build_installed
            {
                extras.push(
                    bp_status_banner(
                        IconName::Wine,
                        c.yellow,
                        t("bigpicture.transfer.wine_missing"),
                        Some(wine.name.clone().into()),
                        c,
                    )
                    .into_any_element(),
                );
            }
            let has_settings = p
                .matched_games
                .iter()
                .any(|g| g.in_library && g.has_settings)
                || (p.manifest.games.len() == 1
                    && p.manifest
                        .games
                        .first()
                        .is_some_and(|g| !g.settings.is_empty()));
            let total_rows = 2 + usize::from(dest_exists) + usize::from(has_settings);
            let ix = (*ix).min(total_rows.saturating_sub(1));
            let mut cursor = 0usize;
            let dest_ix = cursor;
            let dest_text = dest_dir.display().to_string();
            rows.push(Self::simple_row(
                "bp-pr-dest".into(),
                IconName::FolderOpen,
                t_args("bigpicture.transfer.dest_row", &[("path", &dest_text)]),
                ix == dest_ix,
                c,
                move |this, window, cx| {
                    if let Some(TransferSheetState::PrefixRestore { ix: cur, .. }) =
                        &mut this.transfer_sheet
                    {
                        *cur = dest_ix;
                    }
                    this.activate_transfer_sheet_row(window, cx);
                },
                cx,
            ));
            cursor += 1;
            if dest_exists {
                let ow_ix = cursor;
                rows.push(Self::transfer_toggle_row(
                    ToggleRowCfg {
                        id: "bp-pr-overwrite".into(),
                        icon: IconName::TriangleAlert,
                        label: t("bigpicture.transfer.overwrite_label"),
                        on: overwrite,
                        focused: ix == ow_ix,
                    },
                    c,
                    move |this, window, cx| {
                        if let Some(TransferSheetState::PrefixRestore { ix: cur, .. }) =
                            &mut this.transfer_sheet
                        {
                            *cur = ow_ix;
                        }
                        this.activate_transfer_sheet_row(window, cx);
                    },
                    cx,
                ));
                cursor += 1;
            }
            if has_settings {
                let set_ix = cursor;
                rows.push(Self::transfer_toggle_row(
                    ToggleRowCfg {
                        id: "bp-pr-settings".into(),
                        icon: IconName::SlidersHorizontal,
                        label: t("bigpicture.transfer.apply_settings_label"),
                        on: apply_settings,
                        focused: ix == set_ix,
                    },
                    c,
                    move |this, window, cx| {
                        if let Some(TransferSheetState::PrefixRestore { ix: cur, .. }) =
                            &mut this.transfer_sheet
                        {
                            *cur = set_ix;
                        }
                        this.activate_transfer_sheet_row(window, cx);
                    },
                    cx,
                ));
                cursor += 1;
            }
            let confirm_ix = cursor;
            rows.push(Self::simple_row(
                "bp-pr-confirm".into(),
                IconName::ArchiveRestore,
                t("bigpicture.transfer.restore_cta"),
                ix == confirm_ix,
                c,
                move |this, window, cx| {
                    if let Some(TransferSheetState::PrefixRestore { ix: cur, .. }) =
                        &mut this.transfer_sheet
                    {
                        *cur = confirm_ix;
                    }
                    this.activate_transfer_sheet_row(window, cx);
                },
                cx,
            ));
            SharedString::from(format_bytes(p.manifest.payload_bytes))
        } else {
            extras.push(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(Spinner::new())
                    .child(bp_muted(t("bigpicture.transfer.reading_archive"), c))
                    .into_any_element(),
            );
            SharedString::default()
        };
        SheetContent {
            title: t("bigpicture.transfer.restore_title"),
            subtitle: sub,
            header_extras: extras,
            rows,
        }
    }
}
