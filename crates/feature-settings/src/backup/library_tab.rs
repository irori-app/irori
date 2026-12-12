//! `Saves & backup -> Library backup` tab: automatic backups card (with top
//! status + primary CTA and collapsible "What goes in" checklist) and backups
//! list with `Save & export` menu and modal Restore / Save-to-file dialogs.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, ElementId, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div,
};
use irori_core::{BackupPrefs, BackupSchedule};
use irori_services::BackupParts;
use irori_services::backup_schedule::local_time;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_color;

use crate::widgets::{
    CAPSULE_RADIUS, RowState, SegmentedOption, capsule_choice, field_row, group_panel,
    info_tip_icon,
};

use super::{BackupPanel, MAX_KEEP};

const SCHEDULES: [BackupSchedule; 3] = [
    BackupSchedule::Off,
    BackupSchedule::Daily,
    BackupSchedule::Weekly,
];

/// One part's checkbox: label key, checked, enabled, and how to set it.
type PartEntry = (&'static str, bool, bool, fn(&mut BackupParts, bool));

/// The parts automatic backups hold.
fn schedule_parts(prefs: &BackupPrefs) -> BackupParts {
    BackupParts {
        settings: prefs.settings,
        game_settings: prefs.game_settings,
        library: prefs.library,
        playtime: prefs.playtime,
        installs: prefs.installs,
    }
}

/// Short comma-separated summary of what automatic backups include.
fn included_summary(prefs: &BackupPrefs) -> SharedString {
    let mut items: Vec<SharedString> = Vec::with_capacity(6);
    if prefs.settings {
        items.push(t("settings.backup.summary_settings"));
    }
    if prefs.game_settings {
        items.push(t("settings.backup.summary_game_settings"));
    }
    if prefs.library {
        items.push(t("settings.backup.summary_library"));
    }
    if prefs.playtime {
        items.push(t("settings.backup.summary_playtime"));
    }
    if prefs.installs {
        items.push(t("settings.backup.summary_installs"));
    }
    if prefs.art {
        items.push(t("settings.backup.summary_art"));
    }
    if items.is_empty() {
        t("settings.backup.summary_none")
    } else {
        items
            .iter()
            .map(SharedString::as_ref)
            .collect::<Vec<_>>()
            .join(", ")
            .into()
    }
}

/// Compact 2-column checkbox grid for backup parts. With `available`, parts
/// the backup lacks are off and disabled.
pub(super) fn part_checkboxes(
    prefix: &'static str,
    parts: BackupParts,
    available: Option<BackupParts>,
    panel: Entity<BackupPanel>,
    set: fn(&mut BackupPanel, BackupParts, &mut Context<BackupPanel>),
) -> impl IntoElement {
    let has = available.unwrap_or(BackupParts::ALL);
    let entries: [PartEntry; 5] = [
        (
            "settings.backup.part_settings",
            parts.settings,
            has.settings,
            |p, v| p.settings = v,
        ),
        (
            "settings.backup.part_game_settings",
            parts.game_settings,
            has.game_settings,
            |p, v| p.game_settings = v,
        ),
        (
            "settings.backup.part_library",
            parts.library,
            has.library,
            |p, v| p.library = v,
        ),
        (
            "settings.backup.part_playtime",
            parts.playtime,
            has.playtime,
            |p, v| p.playtime = v,
        ),
        (
            "settings.backup.part_installs",
            parts.installs,
            has.installs,
            |p, v| p.installs = v,
        ),
    ];
    div()
        .grid()
        .grid_cols(2)
        .w_full()
        .gap_x_4()
        .gap_y_2()
        .children(entries.into_iter().enumerate().map(
            move |(ix, (label, checked, enabled, apply))| {
                let panel = panel.clone();
                div().min_w_0().child(
                    Checkbox::new(SharedString::from(format!("{prefix}-part-{ix}")))
                        .label(t(label))
                        .checked(checked && enabled)
                        .disabled(!enabled)
                        .small()
                        .on_change(move |v: &bool, _, cx| {
                            let val = *v;
                            panel.update(cx, |this, cx| {
                                let mut next = match prefix {
                                    "restore" => this.restore_parts,
                                    "schedule" => {
                                        schedule_parts(&backend(cx).settings.app().backups)
                                    }
                                    _ => this.parts,
                                };
                                apply(&mut next, val);
                                set(this, next, cx);
                                cx.notify();
                            });
                        }),
                )
            },
        ))
}

impl BackupPanel {
    pub(super) fn render_library_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .w_full()
            .gap_1()
            .child(
                h_flex()
                    .w_full()
                    .pb_1()
                    .gap_1()
                    .items_center()
                    .child(irori_ui::style::caption(
                        t("settings.backup.auto_title"),
                        cx,
                    ))
                    .child(info_tip_icon(
                        "backup-auto-desc",
                        t("settings.backup.auto_description"),
                        cx,
                    )),
            )
            .child(self.render_automatic_card(cx))
            .child(self.render_backups_restore_section(cx))
    }

    fn render_automatic_card(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let border = hairline_color(cx);
        let (muted_fg, success, danger, mono) = (
            theme.muted_foreground,
            legible(theme.success, &[theme.secondary], ICON_CONTRAST, cx),
            legible(theme.danger, &[theme.secondary], TEXT_CONTRAST, cx),
            theme.mono_font_family.clone(),
        );
        let b = backend(cx);
        let prefs = b.settings.app().backups.clone();
        let status = b.backup_status();
        let busy = self.backing_up || status.running;
        let parts = schedule_parts(&prefs);
        let show_keep = prefs.schedule != BackupSchedule::Off || prefs.before_updates;

        // Row 1: Status + primary 1-click "Back up now" CTA
        let status_left = match (&status.last_error, &status.last_ok) {
            (Some(error), _) => h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .items_start()
                .child(
                    Icon::new(IconName::CircleAlert)
                        .small()
                        .text_color(danger)
                        .mt_0p5(),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(danger)
                                .child(t("settings.backup.last_failed")),
                        )
                        .child(div().text_xs().text_color(muted_fg).child(error.clone())),
                )
                .into_any_element(),
            (None, Some(ok)) => h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .items_center()
                .child(Icon::new(IconName::CircleCheck).small().text_color(success))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .font_semibold()
                        .truncate()
                        .child(t_args(
                            "settings.backup.last_ok",
                            &[("time", &local_time(ok))],
                        )),
                )
                .into_any_element(),
            (None, None) => div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .font_semibold()
                .child(t("settings.backup.never"))
                .into_any_element(),
        };

        let status_row = h_flex()
            .w_full()
            .px_4()
            .py_3()
            .gap_3()
            .flex_wrap()
            .items_center()
            .justify_between()
            .child(status_left)
            .child(
                h_flex()
                    .gap_2()
                    .flex_shrink_0()
                    .child(
                        Button::new("backup-now")
                            .primary()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Save)
                            .label(if busy {
                                t("settings.backup.running")
                            } else {
                                t("settings.backup.now")
                            })
                            .loading(busy)
                            .disabled(busy || !parts.any())
                            .on_click(
                                cx.listener(|this, _, window, cx| this.back_up_now(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("backup-open-folder")
                            .ghost()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::FolderOpen)
                            .label(t("settings.backup.open_folder"))
                            .disabled(!self.folder_exists)
                            .on_click({
                                let folder = status.folder.clone();
                                move |_, _, cx: &mut App| cx.open_with_system(&folder)
                            }),
                    ),
            );

        let highlight_on = backend(cx).settings.app().ui.highlight_changed_settings;
        let def_backup = &crate::changed_defaults::default_app().backups;
        let warning = theme.warning;
        let radius = theme.radius;

        // Row 2: Schedule
        let schedule_changed = highlight_on && prefs.schedule != def_backup.schedule;
        let schedule_reset = schedule_changed.then(|| {
            let def_sched = def_backup.schedule;
            Button::new("reset-backup-schedule")
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .accessibility_label(t("settings.field.use_default"))
                .tooltip(t("settings.field.use_default"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.update_prefs(cx, |p| p.schedule = def_sched);
                }))
                .into_any_element()
        });
        let schedule_items: Vec<SegmentedOption> = SCHEDULES
            .iter()
            .enumerate()
            .map(|(ix, s)| {
                let label = match s {
                    BackupSchedule::Off => t("settings.backup.schedule_off"),
                    BackupSchedule::Daily => t("settings.backup.schedule_daily"),
                    BackupSchedule::Weekly => t("settings.backup.schedule_weekly"),
                };
                let schedule = *s;
                SegmentedOption {
                    id: ElementId::Name(format!("backup-schedule-{ix}").into()),
                    debug_id: format!("backup-schedule-{ix}"),
                    label,
                    tooltip: None,
                    selected: prefs.schedule == schedule,
                    on_click: Box::new(cx.listener(move |this, _, _, cx| {
                        this.update_prefs(cx, |p| p.schedule = schedule);
                    })),
                }
            })
            .collect();
        let schedule_ctrl = capsule_choice(schedule_items, false, cx);
        let schedule_row = field_row(
            RowState {
                label: t("settings.backup.schedule_label"),
                tooltip: Some((
                    SharedString::new_static("backup-schedule"),
                    t("settings.backup.schedule_help"),
                )),
                reset: schedule_reset,
                changed_from_default: schedule_changed,
                ..RowState::default()
            },
            schedule_ctrl.into_any_element(),
            cx,
        );

        // Row 3: Backups to keep
        let keep = prefs.keep.clamp(1, MAX_KEEP);
        let keep_changed = highlight_on && prefs.keep != def_backup.keep;
        let keep_reset = keep_changed.then(|| {
            let def_keep = def_backup.keep;
            Button::new("reset-backup-keep")
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .accessibility_label(t("settings.field.use_default"))
                .tooltip(t("settings.field.use_default"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.update_prefs(cx, |p| p.keep = def_keep);
                }))
                .into_any_element()
        });
        let keep_ctrl = h_flex()
            .gap_1p5()
            .items_center()
            .child(
                Button::new("backup-keep-less")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Minus)
                    .accessibility_label(t("settings.backup.keep_fewer"))
                    .disabled(keep <= 1)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.update_prefs(cx, |p| p.keep = keep - 1)
                    })),
            )
            .child(
                div()
                    .min_w_8()
                    .flex()
                    .justify_center()
                    .text_sm()
                    .font_medium()
                    .child(keep.to_string()),
            )
            .child(
                Button::new("backup-keep-more")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Plus)
                    .accessibility_label(t("settings.backup.keep_more"))
                    .disabled(keep >= MAX_KEEP)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.update_prefs(cx, |p| p.keep = keep + 1)
                    })),
            );
        let keep_row = field_row(
            RowState {
                label: t("settings.backup.keep"),
                tooltip: Some((
                    SharedString::new_static("backup-keep"),
                    t("settings.backup.keep_help"),
                )),
                reset: keep_reset,
                changed_from_default: keep_changed,
                ..RowState::default()
            },
            keep_ctrl.into_any_element(),
            cx,
        );

        // Row 4: Back up before updates
        let before_updates_changed =
            highlight_on && prefs.before_updates != def_backup.before_updates;
        let before_updates_reset = before_updates_changed.then(|| {
            let def_before = def_backup.before_updates;
            Button::new("reset-backup-before-updates")
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .accessibility_label(t("settings.field.use_default"))
                .tooltip(t("settings.field.use_default"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.update_prefs(cx, |p| p.before_updates = def_before);
                }))
                .into_any_element()
        });
        let before_updates_row = field_row(
            RowState {
                label: t("settings.backup.before_updates_label"),
                tooltip: Some((
                    SharedString::new_static("backup-before-updates"),
                    t("settings.backup.before_updates"),
                )),
                reset: before_updates_reset,
                changed_from_default: before_updates_changed,
                ..RowState::default()
            },
            Switch::new("schedule-before-updates")
                .checked(prefs.before_updates)
                .accessibility_label(t("settings.backup.before_updates_label"))
                .on_change(cx.listener(|this, v: &bool, _, cx| {
                    let v = *v;
                    this.update_prefs(cx, |p| p.before_updates = v)
                }))
                .into_any_element(),
            cx,
        );

        // Row 5: Backup folder
        let custom_folder = !prefs.folder.trim().is_empty();
        let folder_row = h_flex()
            .w_full()
            .px_4()
            .py_2p5()
            .gap_3()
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
                            .child(t("settings.backup.folder")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .font_family(mono)
                            .truncate()
                            .child(status.folder.to_string_lossy().into_owned()),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_shrink_0()
                    .when(custom_folder, |row| {
                        row.child(
                            Button::new("backup-folder-default")
                                .ghost()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .label(t("settings.backup.use_default_folder"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.update_prefs(cx, |p| p.folder.clear());
                                    this.list(cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("backup-folder")
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::FolderOpen)
                            .label(t("settings.backup.choose_folder"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.pick_folder(window, cx)),
                            ),
                    ),
            );

        // Row 6: Collapsible "Included in backups" summary + checklist
        let included_open = self.included_open;
        let included_changed = highlight_on
            && (prefs.settings != def_backup.settings
                || prefs.game_settings != def_backup.game_settings
                || prefs.library != def_backup.library
                || prefs.playtime != def_backup.playtime
                || prefs.installs != def_backup.installs
                || prefs.art != def_backup.art);
        let included_reset = included_changed.then(|| {
            Button::new("reset-backup-included")
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .accessibility_label(t("settings.field.use_default"))
                .tooltip(t("settings.field.use_default"))
                .on_click(cx.listener(|this, _, _, cx| {
                    let d = &crate::changed_defaults::default_app().backups;
                    this.update_prefs(cx, |p| {
                        p.settings = d.settings;
                        p.game_settings = d.game_settings;
                        p.library = d.library;
                        p.playtime = d.playtime;
                        p.installs = d.installs;
                        p.art = d.art;
                    });
                }))
        });
        let included_row = v_flex()
            .w_full()
            .px_4()
            .py_2p5()
            .gap_3()
            .when(included_changed, |d| {
                d.rounded(radius)
                    .bg(warning.opacity(0.08))
                    .border_1()
                    .border_color(warning.opacity(0.55))
            })
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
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
                                    .child(t("settings.backup.contents")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .truncate()
                                    .child(included_summary(&prefs)),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .flex_shrink_0()
                            .children(included_reset)
                            .child(
                                Button::new("backup-customize-parts")
                                    .outline()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(if included_open {
                                        IconName::ChevronUp
                                    } else {
                                        IconName::ChevronDown
                                    })
                                    .label(if included_open {
                                        t("settings.backup.done")
                                    } else {
                                        t("settings.backup.customize")
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.included_open = !this.included_open;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .when(included_open, |col| {
                let entity = cx.entity();
                col.child(
                    v_flex()
                        .pt_2p5()
                        .gap_2()
                        .border_t_1()
                        .border_color(border)
                        .child(part_checkboxes(
                            "schedule",
                            parts,
                            None,
                            entity,
                            |this, parts, cx| {
                                this.update_prefs(cx, |p| {
                                    p.settings = parts.settings;
                                    p.game_settings = parts.game_settings;
                                    p.library = parts.library;
                                    p.playtime = parts.playtime;
                                    p.installs = parts.installs;
                                })
                            },
                        ))
                        .child(
                            Checkbox::new("schedule-art")
                                .label(t("settings.backup.part_art"))
                                .checked(prefs.art)
                                .small()
                                .on_change(cx.listener(|this, v: &bool, _, cx| {
                                    let v = *v;
                                    this.update_prefs(cx, |p| p.art = v)
                                })),
                        ),
                )
            });

        group_panel(cx)
            .child(status_row)
            .child(div().border_t_1().border_color(border).child(schedule_row))
            .child(
                div()
                    .border_t_1()
                    .border_color(border)
                    .child(before_updates_row),
            )
            .when(show_keep, |card| {
                card.child(
                    div()
                        .debug_selector(|| "backup-keep-row".to_string())
                        .border_t_1()
                        .border_color(border)
                        .child(keep_row),
                )
            })
            .child(div().border_t_1().border_color(border).child(folder_row))
            .child(div().border_t_1().border_color(border).child(included_row))
    }
}
