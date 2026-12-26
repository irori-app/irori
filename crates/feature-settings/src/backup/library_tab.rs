//! `Saves & backup -> Library backup` tab: automatic backups card (with top
//! status + primary CTA and collapsible "What goes in" checklist) and backups
//! list with `Save & export` menu and modal Restore / Save-to-file dialogs.

use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, Entity, IntoElement, ParentElement as _, SharedString,
    Styled as _, div,
};
use irori_core::{BackupPrefs, BackupSchedule, MAX_PREFIX_SNAPSHOTS};
use irori_services_backups::backup_schedule::local_time;
use irori_services_backups::{BackupParts, BackupsServiceExt as _};
use irori_ui::UiColors;
use irori_ui::backend;
use irori_ui::components::{CapsuleBtn, SectionCard, SettingRow};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, legible};

use crate::widgets::{SegmentedOption, capsule_choice};

use super::saves_tab::{reset_default_btn, stepper_ctrl};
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

/// Shared by the schedule and the final restore review.
pub(super) fn included_summary(prefs: BackupParts, art: bool, prefixes: bool) -> SharedString {
    let items: Vec<SharedString> = [
        (prefs.settings, t("settings.backup.summary_settings")),
        (
            prefs.game_settings,
            t("settings.backup.summary_game_settings"),
        ),
        (prefs.library, t("settings.backup.summary_library")),
        (prefs.playtime, t("settings.backup.summary_playtime")),
        (prefs.installs, t("settings.backup.summary_installs")),
        (art, t("settings.backup.summary_art")),
        (prefixes, t("settings.backup.include_prefixes")),
    ]
    .into_iter()
    .filter_map(|(on, s)| on.then_some(s))
    .collect();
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
    locked: bool,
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
                        .disabled(!enabled || locked)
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
    pub(super) fn render_library_tab(
        &mut self,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut create = CapsuleBtn::primary("backup-create", t("settings.backup.save_to_file"));
        create.debug_id = Some("backup-create".into());
        create.icon = Some(IconName::Save);
        create.disabled = self.saving || self.loading_backup || self.restoring;
        create.on_click =
            Some(Box::new(cx.listener(|this, _, w, cx| {
                this.open_save_copy_dialog(w, cx)
            })));
        let bar = h_flex()
            .px_4()
            .py_3()
            .gap_3()
            .w_full()
            .items_center()
            .flex_wrap()
            .rounded_xl()
            .bg(cx.theme().blue.opacity(0.08))
            .child(irori_ui::surface::icon_halo(
                IconName::ArchiveRestore,
                cx.theme().blue,
                gpui_kit::rems(2.6),
                cx,
            ))
            .child(
                v_flex()
                    .flex_1()
                    .min_w(gpui_kit::rems(10.))
                    .gap_1()
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .child(t("settings.subtab.backup.library")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(UiColors::of(cx).muted)
                            .child(t("settings.backup.auto_description")),
                    ),
            )
            .child(create);
        let left = v_flex()
            .w_full()
            .min_w_0()
            .child(self.render_automatic_card(cx))
            .when(!cfg!(windows), |col| {
                col.child(self.render_prefix_snapshots_section(cx))
            });
        let right = self.render_backups_restore_section(cx);
        v_flex()
            .w_full()
            .gap_3()
            .child(bar)
            .child(super::columns(wide, left, right))
    }

    fn render_prefix_snapshots_section(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let app = backend(cx).settings.app();
        let prefs = app.backups.clone();
        let highlight_on = app.ui.highlight_changed_settings;
        let def_backup = &crate::changed_defaults::default_app().backups;

        let tools_label = t("settings.backup.prefix_snap_tools_label");
        let tools_changed = highlight_on
            && prefs.prefix_snapshots_before_tools != def_backup.prefix_snapshots_before_tools;
        let def_tools = def_backup.prefix_snapshots_before_tools;
        let mut tools_row = SettingRow::new(
            tools_label.clone(),
            Switch::new("prefix-snap-before-tools")
                .checked(prefs.prefix_snapshots_before_tools)
                .accessibility_label(tools_label)
                .on_change(cx.listener(|this, v: &bool, _, cx| {
                    let v = *v;
                    this.update_prefs(cx, |p| p.prefix_snapshots_before_tools = v)
                }))
                .into_any_element(),
        )
        .tooltip(
            SharedString::new_static("prefix-snap-tools"),
            t("settings.backup.prefix_snap_tools_help"),
        );
        tools_row.changed_from_default = tools_changed;
        tools_row.reset = tools_changed.then(|| {
            let ent = cx.entity();
            reset_default_btn("reset-prefix-snap-tools", false, move |_, cx| {
                ent.update(cx, |this, cx| {
                    this.update_prefs(cx, |p| p.prefix_snapshots_before_tools = def_tools)
                });
            })
        });

        let wine_label = t("settings.backup.prefix_snap_wine_label");
        let wine_changed = highlight_on
            && prefs.prefix_snapshots_before_wine_change
                != def_backup.prefix_snapshots_before_wine_change;
        let def_wine = def_backup.prefix_snapshots_before_wine_change;
        let mut wine_row = SettingRow::new(
            wine_label.clone(),
            Switch::new("prefix-snap-before-wine")
                .checked(prefs.prefix_snapshots_before_wine_change)
                .accessibility_label(wine_label)
                .on_change(cx.listener(|this, v: &bool, _, cx| {
                    let v = *v;
                    this.update_prefs(cx, |p| p.prefix_snapshots_before_wine_change = v)
                }))
                .into_any_element(),
        )
        .tooltip(
            SharedString::new_static("prefix-snap-wine"),
            t("settings.backup.prefix_snap_wine_help"),
        );
        wine_row.changed_from_default = wine_changed;
        wine_row.reset = wine_changed.then(|| {
            let ent = cx.entity();
            reset_default_btn("reset-prefix-snap-wine", false, move |_, cx| {
                ent.update(cx, |this, cx| {
                    this.update_prefs(cx, |p| p.prefix_snapshots_before_wine_change = def_wine)
                });
            })
        });

        let show_keep =
            prefs.prefix_snapshots_before_tools || prefs.prefix_snapshots_before_wine_change;
        let keep_row = show_keep.then(|| {
            let keep = prefs.prefix_snapshots_keep.clamp(1, MAX_PREFIX_SNAPSHOTS);
            let keep_changed =
                highlight_on && prefs.prefix_snapshots_keep != def_backup.prefix_snapshots_keep;
            let def_keep = def_backup.prefix_snapshots_keep;
            let ent_step = cx.entity();
            let mut row = SettingRow::new(
                t("settings.backup.prefix_snap_keep"),
                stepper_ctrl(
                    "prefix-snap-keep-less",
                    "prefix-snap-keep-more",
                    keep,
                    1,
                    MAX_PREFIX_SNAPSHOTS,
                    move |next, _, cx| {
                        ent_step.update(cx, |this, cx| {
                            this.update_prefs(cx, |p| p.prefix_snapshots_keep = next)
                        });
                    },
                ),
            )
            .tooltip(
                SharedString::new_static("prefix-snap-keep"),
                t("settings.backup.prefix_snap_keep_help"),
            );
            row.changed_from_default = keep_changed;
            row.reset = keep_changed.then(|| {
                let ent = cx.entity();
                reset_default_btn("reset-prefix-snap-keep", false, move |_, cx| {
                    ent.update(cx, |this, cx| {
                        this.update_prefs(cx, |p| p.prefix_snapshots_keep = def_keep)
                    });
                })
            });
            row.into_any_element()
        });

        v_flex()
            .w_full()
            .pt_2()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .pb_1()
                    .gap_1()
                    .items_center()
                    .child(irori_ui::style::caption(
                        t("settings.backup.prefix_snap_title"),
                        cx,
                    ))
                    .child(irori_ui::tooltip::info_tip(
                        "prefix-snap-desc",
                        t("settings.backup.prefix_snap_description"),
                        cx,
                    )),
            )
            .child(
                SectionCard::new()
                    .row(tools_row.into_any_element())
                    .row(wine_row.into_any_element())
                    .opt_row(keep_row),
            )
    }

    fn render_automatic_card(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let theme = cx.theme();
        let success = legible(c.success, &[c.secondary], ICON_CONTRAST, cx);
        let mono = theme.mono_font_family.clone();
        let radius = theme.radius;
        let b = backend(cx);
        let app = b.settings.app();
        let prefs = app.backups.clone();
        let highlight_on = app.ui.highlight_changed_settings;
        let status = b.backup_status();
        let busy = self.backing_up || status.running;
        let parts = schedule_parts(&prefs);
        let show_keep = prefs.schedule != BackupSchedule::Off || prefs.before_updates;
        let def_backup = &crate::changed_defaults::default_app().backups;

        // Row 1: Status + primary 1-click "Back up now" CTA
        let status_left: AnyElement = match (&status.last_error, &status.last_ok) {
            (Some(error), _) => h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .items_start()
                .child(
                    Icon::new(IconName::CircleAlert)
                        .small()
                        .text_color(c.danger_fg)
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
                                .text_color(c.danger_fg)
                                .child(t("settings.backup.last_failed")),
                        )
                        .child(div().text_xs().text_color(c.muted).child(error.clone())),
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

        let now_label = if busy {
            t("settings.backup.running")
        } else {
            t("settings.backup.now")
        };
        let mut now_btn = CapsuleBtn::primary("backup-now", now_label);
        now_btn.icon = Some(IconName::Save);
        now_btn.loading = busy;
        now_btn.disabled = busy || (!parts.any() && !prefs.art);
        now_btn.on_click = Some(Box::new(
            cx.listener(|this, _, w, cx| this.back_up_now(w, cx)),
        ));

        let folder_for_open = status.folder.clone();
        let mut open_btn =
            CapsuleBtn::ghost("backup-open-folder", t("settings.backup.open_folder"));
        open_btn.icon = Some(IconName::FolderOpen);
        open_btn.disabled = !self.folder_exists;
        open_btn.on_click = Some(Box::new(move |_, _, cx| {
            cx.open_with_system(&folder_for_open)
        }));

        let status_row = h_flex()
            .w_full()
            .px_4()
            .py_3()
            .gap_3()
            .flex_wrap()
            .items_center()
            .justify_between()
            .child(status_left)
            .child(h_flex().gap_2().flex_wrap().child(now_btn).child(open_btn))
            .into_any_element();

        // Row 2: Schedule
        let schedule_changed = highlight_on && prefs.schedule != def_backup.schedule;
        let def_sched = def_backup.schedule;
        let mut schedule_row = SettingRow::new(
            t("settings.backup.schedule_label"),
            capsule_choice(
                SCHEDULES.iter().enumerate().map(|(ix, &schedule)| {
                    let label = match schedule {
                        BackupSchedule::Off => t("settings.backup.schedule_off"),
                        BackupSchedule::Daily => t("settings.backup.schedule_daily"),
                        BackupSchedule::Weekly => t("settings.backup.schedule_weekly"),
                    };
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
                }),
                false,
                cx,
            ),
        )
        .tooltip(
            SharedString::new_static("backup-schedule"),
            t("settings.backup.schedule_help"),
        );
        schedule_row.changed_from_default = schedule_changed;
        schedule_row.reset = schedule_changed.then(|| {
            let ent = cx.entity();
            reset_default_btn("reset-backup-schedule", false, move |_, cx| {
                ent.update(cx, |this, cx| {
                    this.update_prefs(cx, |p| p.schedule = def_sched)
                });
            })
        });

        // Row 3: Back up before updates
        let before_changed = highlight_on && prefs.before_updates != def_backup.before_updates;
        let def_before = def_backup.before_updates;
        let before_label = t("settings.backup.before_updates_label");
        let mut before_row = SettingRow::new(
            before_label.clone(),
            Switch::new("schedule-before-updates")
                .checked(prefs.before_updates)
                .accessibility_label(before_label)
                .on_change(cx.listener(|this, v: &bool, _, cx| {
                    let v = *v;
                    this.update_prefs(cx, |p| p.before_updates = v)
                }))
                .into_any_element(),
        )
        .tooltip(
            SharedString::new_static("backup-before-updates"),
            t("settings.backup.before_updates"),
        );
        before_row.changed_from_default = before_changed;
        before_row.reset = before_changed.then(|| {
            let ent = cx.entity();
            reset_default_btn("reset-backup-before-updates", false, move |_, cx| {
                ent.update(cx, |this, cx| {
                    this.update_prefs(cx, |p| p.before_updates = def_before)
                });
            })
        });

        // Row 4 (optional): Backups to keep
        let keep_row = show_keep.then(|| {
            let keep = prefs.keep.clamp(1, MAX_KEEP);
            let keep_changed = highlight_on && prefs.keep != def_backup.keep;
            let def_keep = def_backup.keep;
            let ent_step = cx.entity();
            let mut row = SettingRow::new(
                t("settings.backup.keep"),
                stepper_ctrl(
                    "backup-keep-less",
                    "backup-keep-more",
                    keep,
                    1,
                    MAX_KEEP,
                    move |next, _, cx| {
                        ent_step.update(cx, |this, cx| this.update_prefs(cx, |p| p.keep = next));
                    },
                ),
            )
            .debug_selector(SharedString::new_static("backup-keep-row"))
            .tooltip(
                SharedString::new_static("backup-keep"),
                t("settings.backup.keep_help"),
            );
            row.changed_from_default = keep_changed;
            row.reset = keep_changed.then(|| {
                let ent = cx.entity();
                reset_default_btn("reset-backup-keep", false, move |_, cx| {
                    ent.update(cx, |this, cx| this.update_prefs(cx, |p| p.keep = def_keep));
                })
            });
            row.into_any_element()
        });

        // Row 5: Backup folder
        let custom_folder = !prefs.folder.trim().is_empty();
        let mut choose_btn =
            CapsuleBtn::outline("backup-folder", t("settings.backup.choose_folder"));
        choose_btn.icon = Some(IconName::FolderOpen);
        choose_btn.on_click = Some(Box::new(
            cx.listener(|this, _, w, cx| this.pick_folder(w, cx)),
        ));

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
                            .text_color(c.muted)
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
                        let mut def_btn = CapsuleBtn::ghost(
                            "backup-folder-default",
                            t("settings.backup.use_default_folder"),
                        );
                        def_btn.on_click = Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.update_prefs(cx, |p| p.folder.clear());
                            this.list(cx);
                        })));
                        row.child(def_btn)
                    })
                    .child(choose_btn),
            )
            .into_any_element();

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
            let ent = cx.entity();
            reset_default_btn("reset-backup-included", false, move |_, cx| {
                let d = &crate::changed_defaults::default_app().backups;
                ent.update(cx, |this, cx| {
                    this.update_prefs(cx, |p| {
                        p.settings = d.settings;
                        p.game_settings = d.game_settings;
                        p.library = d.library;
                        p.playtime = d.playtime;
                        p.installs = d.installs;
                        p.art = d.art;
                    });
                });
            })
        });
        let mut customize_btn = CapsuleBtn::outline(
            "backup-customize-parts",
            if included_open {
                t("settings.backup.done")
            } else {
                t("settings.backup.customize")
            },
        );
        customize_btn.icon = Some(if included_open {
            IconName::ChevronUp
        } else {
            IconName::ChevronDown
        });
        customize_btn.on_click = Some(Box::new(cx.listener(|this, _, _, cx| {
            this.included_open = !this.included_open;
            cx.notify();
        })));

        let included_row = v_flex()
            .w_full()
            .px_4()
            .py_2p5()
            .gap_3()
            .when(included_changed, |d| {
                d.rounded(radius)
                    .bg(c.warning.opacity(0.08))
                    .border_1()
                    .border_color(c.warning.opacity(0.55))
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
                                    .text_color(c.muted)
                                    .child(included_summary(parts, prefs.art, false)),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .flex_shrink_0()
                            .children(included_reset)
                            .child(customize_btn),
                    ),
            )
            .when(included_open, |col| {
                col.child(
                    v_flex()
                        .pt_2p5()
                        .gap_2()
                        .border_t_1()
                        .border_color(c.hairline)
                        .child(part_checkboxes(
                            "schedule",
                            parts,
                            None,
                            false,
                            cx.entity(),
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
            })
            .into_any_element();

        SectionCard::new()
            .first(true)
            .title(t("settings.backup.auto_title"))
            .row(status_row)
            .row(schedule_row.into_any_element())
            .row(before_row.into_any_element())
            .opt_row(keep_row)
            .row(folder_row)
            .row(included_row)
    }
}
