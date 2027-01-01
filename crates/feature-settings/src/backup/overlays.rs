//! Modal dialogs for `Saves & backup -> Library backup`:
//! "Save copy to file" and "Restore backup", sized for Steam Deck (1280x800)
//! with 2-column checkbox grids and `Dialog::on_close` state cleanup.

use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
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
    pub(crate) fn open_save_copy_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.manual_save_dialog_open {
            return;
        }
        self.manual_save_dialog_open = true;
        self.include_wine_prefixes = false;
        self.include_art = false;
        self.load_prefixes_estimate(window, cx);
        cx.notify();
        let panel = cx.entity();
        let weak = panel.downgrade();
        let view = cx.new(|cx| SaveCopyDialog::new(panel, cx));
        irori_ui::components::open_dialog(window, cx, move |dialog, window, cx| {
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
        irori_ui::components::open_dialog(window, cx, move |dialog, window, cx| {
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

fn selection_buttons(panel: &Entity<BackupPanel>, restore: bool, busy: bool) -> impl IntoElement {
    let action = |id: &'static str, label: SharedString, all: bool| {
        let panel = panel.clone();
        let mut btn = CapsuleBtn::ghost(id, label);
        btn.debug_id = Some(SharedString::new_static(id));
        btn.size = Size::XSmall;
        btn.disabled = busy;
        btn.on_click = Some(Box::new(move |_, _, cx| {
            panel.update(cx, |this, cx| {
                if restore {
                    let Some((_, backup)) = &this.chosen else {
                        return;
                    };
                    this.restore_parts = if all { backup.parts() } else { super::NO_PARTS };
                    this.restore_art = all && this.has_art;
                    this.restore_wine_prefixes =
                        all && !cfg!(windows) && backup.has_wine_prefixes();
                    this.plan_paths(cx);
                } else {
                    this.parts = if all {
                        super::BackupParts::ALL
                    } else {
                        super::NO_PARTS
                    };
                    this.include_art = all;
                    this.include_wine_prefixes = all
                        && !cfg!(windows)
                        && this.prefixes_estimate.is_some_and(|e| e.count > 0);
                    cx.notify();
                }
            });
        }));
        btn
    };
    h_flex()
        .gap_2()
        .flex_wrap()
        .child(action(
            if restore {
                "restore-select-all"
            } else {
                "backup-parts-all"
            },
            t("settings.backup.select_all"),
            true,
        ))
        .child(action(
            if restore {
                "restore-parts-clear"
            } else {
                "backup-parts-clear"
            },
            t("settings.sync.clear"),
            false,
        ))
}

fn art_checkbox(
    panel: &Entity<BackupPanel>,
    restore: bool,
    checked: bool,
    busy: bool,
) -> impl IntoElement {
    let panel = panel.clone();
    Checkbox::new("backup-copy-art")
        .label(t("settings.backup.part_art"))
        .small()
        .checked(checked)
        .disabled(busy)
        .on_change(move |value, _, cx| {
            panel.update(cx, |this, cx| {
                if restore {
                    this.restore_art = *value;
                } else {
                    this.include_art = *value;
                }
                cx.notify();
            })
        })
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        save_btn.disabled =
            saving || (!parts.any() && !prefixes_ready_and_on && !state.include_art);
        save_btn.debug_id = Some("backup-save".into());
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

        let body = v_flex()
            .w_full()
            .gap_3()
            .child(muted(t("settings.backup.backup_description"), cx))
            .child(selection_buttons(&self.panel, false, saving))
            .child(part_checkboxes(
                "backup",
                parts,
                None,
                saving,
                self.panel.clone(),
                |this, parts, _| this.parts = parts,
            ))
            .child(art_checkbox(&self.panel, false, state.include_art, saving))
            .child(muted(t("settings.backup.save_file_art_note"), cx).text_xs())
            .children(prefix_row);
        v_flex()
            .id("backup-manual-save-panel")
            .debug_selector(|| "backup-manual-save-panel".to_string())
            .w_full()
            .gap_3()
            .child(max_h_scroll(
                "backup-save-body",
                clamped_modal_height(26., window),
                body,
            ))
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

        let offer_prefixes = has_prefixes && !cfg!(windows);
        let selected_art = state.has_art && state.restore_art;
        let count = [
            restore_parts.settings,
            restore_parts.game_settings,
            restore_parts.library,
            restore_parts.playtime,
            restore_parts.installs,
            offer_prefixes && restore_prefixes,
            selected_art,
        ]
        .into_iter()
        .filter(|v| *v)
        .count();
        let mut restore_btn = CapsuleBtn::primary(
            "backup-restore",
            format!("{} ({count})", t("settings.storage.review")).into(),
        );
        restore_btn.size = Size::Medium;
        restore_btn.debug_id = Some(SharedString::new_static("backup-restore"));
        restore_btn.icon = Some(IconName::ArchiveRestore);
        restore_btn.loading = restoring;
        let will_restore_prefixes = has_prefixes && restore_prefixes && !cfg!(windows);
        restore_btn.disabled = restoring
            || state.paths.checks.is_none()
            || !(restore_parts.any() || will_restore_prefixes || selected_art);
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
            .child(selection_buttons(&self.panel, true, restoring))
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
            .when(state.has_art, |body| {
                body.child(art_checkbox(&self.panel, true, selected_art, restoring))
            })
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
mod tests;
