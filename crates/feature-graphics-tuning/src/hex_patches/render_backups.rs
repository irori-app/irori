//! `Patched files` backup history and per-file restore / re-apply card for
//! `HexPatchesPanel`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div,
};
use irori_services_media_tuning::hex_patch::{
    HexBackupState, HexGameStatus, HexPatchMode, HexPatchRecord,
};
use irori_ui::UiColors;
use irori_ui::components::Pill;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::tooltip::plain;

use irori_ui::settings_widgets::{CAPSULE_RADIUS, group_panel};

use super::{BusyOp, HexPatchesPanel, has_restorable_backup};

impl HexPatchesPanel {
    pub(super) fn render_backups_card(
        &self,
        status: &HexGameStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.busy.is_some();
        let c = UiColors::of(cx);

        let restorable_count = status
            .entries
            .iter()
            .filter(|e| has_restorable_backup(e))
            .count();
        let ext_count = status
            .entries
            .iter()
            .filter(|e| e.state == HexBackupState::ModifiedExternally)
            .count();

        let ext_strip = (ext_count > 0).then(|| {
            let msg = if ext_count == 1 {
                t("settings.hex.updated.strip_one")
            } else {
                t_args(
                    "settings.hex.updated.strip_many",
                    &[("count", &ext_count.to_string())],
                )
            };
            h_flex()
                .w_full()
                .px_3p5()
                .py_2()
                .gap_2()
                .items_center()
                .bg(c.warning.opacity(0.12))
                .border_t_1()
                .border_color(c.warning.opacity(0.35))
                .text_xs()
                .text_color(c.warn_fg)
                .child(Icon::new(IconName::TriangleAlert).xsmall().flex_shrink_0())
                .child(div().flex_1().min_w_0().child(msg))
        });

        let rows = status
            .entries
            .iter()
            .enumerate()
            .map(|(ix, fs)| self.render_entry(ix, fs, cx))
            .collect::<Vec<_>>();

        let mut panel = group_panel(cx).overflow_hidden();
        if ext_count > 0 {
            panel = panel.border_color(c.warning.opacity(0.55));
        }

        panel
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_4()
                    .py_3p5()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::ShieldCheck)
                                    .small()
                                    .text_color(if ext_count > 0 { c.warn_fg } else { c.primary }),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(t("settings.hex.backup.title")),
                            )
                            .child(Pill::neutral(status.entries.len().to_string().into())),
                    )
                    .when(restorable_count > 1, |row| {
                        row.child(
                            Button::new("hex-backup-restore-all")
                                .outline()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::RotateCcw)
                                .label(t("settings.hex.backup.restore_all"))
                                .loading(self.busy == Some(BusyOp::Restoring))
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.request_backup_action(
                                        super::actions::BackupAction::RestoreAll,
                                        window,
                                        cx,
                                    )
                                })),
                        )
                    }),
            )
            .children(ext_strip)
            .child(
                v_flex()
                    .w_full()
                    .bg(c.bg.opacity(0.6))
                    .border_t_1()
                    .border_color(c.hairline)
                    .children(rows),
            )
            .into_any_element()
    }
}

impl HexPatchesPanel {
    fn render_entry(
        &self,
        ix: usize,
        fs: &irori_services_media_tuning::hex_patch::HexFileStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.busy.is_some();
        let c = UiColors::of(cx);
        let mono_font = cx.theme().mono_font_family.clone();
        let target = fs.entry.abs_path.clone();
        let target_pick = target.clone();
        let target_dismiss = target.clone();
        let is_selected = self.selected_target.as_ref() == Some(&fs.entry.abs_path);
        let is_ext = fs.state == HexBackupState::ModifiedExternally;
        let can_restore = has_restorable_backup(fs);
        let sha_short: String = fs.entry.original_sha256.chars().take(12).collect();
        let sha_tip = t_args("settings.hex.backup.sha", &[("sha", &sha_short)]);
        let mono = mono_font.clone();

        let action_controls: Option<AnyElement> = if is_ext {
            Some(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new(ElementId::Name(format!("hex-reapply-{ix}").into()))
                            .outline()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::RefreshCw)
                            .label(t("settings.hex.updated.reapply"))
                            .loading(self.busy == Some(BusyOp::Reapplying))
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.request_backup_action(
                                    super::actions::BackupAction::Reapply(target.clone()),
                                    window,
                                    cx,
                                )
                            })),
                    )
                    .child(
                        Button::new(ElementId::Name(format!("hex-dismiss-{ix}").into()))
                            .ghost()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("settings.hex.updated.dismiss"))
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.request_backup_action(
                                    super::actions::BackupAction::Dismiss(target_dismiss.clone()),
                                    window,
                                    cx,
                                )
                            })),
                    )
                    .into_any_element(),
            )
        } else if can_restore {
            Some(
                Button::new(ElementId::Name(format!("hex-restore-{ix}").into()))
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::RotateCcw)
                    .label(t("settings.hex.backup.restore"))
                    .loading(self.busy == Some(BusyOp::Restoring))
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.request_backup_action(
                            super::actions::BackupAction::Restore(target.clone()),
                            window,
                            cx,
                        )
                    }))
                    .into_any_element(),
            )
        } else {
            None
        };

        div()
            .w_full()
            .when(ix > 0, |row| row.border_t_1().border_color(c.hairline))
            .when(is_ext, |row| row.bg(c.warning.opacity(0.06)))
            .when(!is_ext && is_selected, |row| {
                row.bg(c.primary.opacity(0.05))
            })
            .px_3p5()
            .py_3()
            .child(
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .id(ElementId::Name(format!("hex-pick-entry-{ix}").into()))
                                    .keyboard_focusable(cx)
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_2()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.select_target_with_dropdown(
                                            target_pick.clone(),
                                            window,
                                            cx,
                                        )
                                    }))
                                    .child(
                                        div()
                                            .id(ElementId::Name(format!("hex-sha-tip-{ix}").into()))
                                            .flex_shrink_0()
                                            .tooltip(move |window, cx| {
                                                plain(sha_tip.clone(), window, cx)
                                            })
                                            .child(
                                                Icon::new(if is_ext {
                                                    IconName::TriangleAlert
                                                } else {
                                                    IconName::ShieldCheck
                                                })
                                                .xsmall()
                                                .text_color(if is_ext {
                                                    c.warn_fg
                                                } else {
                                                    c.success_fg
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(c.muted)
                                            .child(t("settings.compat.select")),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_xs()
                                            .font_semibold()
                                            .font_family(mono.clone())
                                            .truncate()
                                            .child(fs.entry.rel_path.clone()),
                                    ),
                            ),
                    )
                    .children(action_controls)
                    .child(
                        v_flex().w_full().pl_6().gap_1().children(
                            fs.entry
                                .patches
                                .iter()
                                .map(move |p| render_patch_record(p, mono.clone(), c.muted)),
                        ),
                    ),
            )
            .into_any_element()
    }
}
fn render_patch_record(
    p: &HexPatchRecord,
    mono: gpui_kit::SharedString,
    muted_fg: gpui_kit::Hsla,
) -> AnyElement {
    let (default_label, detail) = match &p.mode {
        HexPatchMode::FindReplace { find, replace } => (
            format!("{find} -> {replace}"),
            format!("{find} → {replace} ({}×)", p.offsets.len()),
        ),
        HexPatchMode::AtOffset { offset, replace } => {
            let s = format!("0x{offset:X}: {replace}");
            (s.clone(), s)
        }
    };
    let label = p.label.trim();
    if label.is_empty() || label == default_label {
        return div()
            .min_w_0()
            .truncate()
            .text_xs()
            .font_family(mono)
            .child(detail)
            .into_any_element();
    }
    h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_x_3()
        .gap_y_0p5()
        .child(div().min_w_0().truncate().text_xs().child(p.label.clone()))
        .child(
            div()
                .flex_shrink_0()
                .text_xs()
                .font_family(mono)
                .text_color(muted_fg)
                .child(detail),
        )
        .into_any_element()
}
