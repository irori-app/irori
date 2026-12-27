//! `Saves & backup -> Game saves` tab: Card 1 holds per-game defaults
//! (after-session, while-playing, auto-sync cloud saves) and Card 2 holds
//! local Ludusavi & rollback settings.

use crate::form::wave_card::card;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IndexPath, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, PathPromptOptions, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};
use irori_ui::UiColors;
use irori_ui::backend;
use irori_ui::components::{CapsuleBtn, SettingRow};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, legible};
use irori_ui::surface::icon_halo;

use crate::form::ChoiceItem;
use crate::widgets::{CAPSULE_RADIUS, capsule_input_shell, disclosure_row, group_panel};

use super::{BackupPanel, MAX_SNAPSHOTS};

const INTERVALS: [(u32, &str); 5] = [
    (0, "settings.option.ludusavi_interval.0"),
    (15, "settings.option.ludusavi_interval.15"),
    (30, "settings.option.ludusavi_interval.30"),
    (60, "settings.option.ludusavi_interval.60"),
    (120, "settings.option.ludusavi_interval.120"),
];

const FULL_LIMITS: [u32; 6] = [0, 1, 2, 3, 5, 10];
const DIFF_LIMITS: [&str; 6] = ["", "0", "1", "3", "5", "10"];

fn full_limit_items() -> Vec<ChoiceItem> {
    FULL_LIMITS
        .iter()
        .map(|&n| {
            let label = if n == 0 {
                t("settings.option.ludusavi_limit.ludusavi")
            } else {
                SharedString::from(n.to_string())
            };
            ChoiceItem::new(n.to_string(), label)
        })
        .collect()
}

fn diff_limit_items() -> Vec<ChoiceItem> {
    DIFF_LIMITS
        .iter()
        .map(|&v| {
            let label = match v {
                "" => t("settings.option.ludusavi_limit.ludusavi"),
                "0" => t("settings.option.ludusavi_limit.none"),
                other => SharedString::new_static(other),
            };
            ChoiceItem::new(if v.is_empty() { "ludusavi" } else { v }, label)
        })
        .collect()
}

pub(super) fn parse_full_limit_key(key: &str) -> Option<u32> {
    key.parse::<u32>().ok().filter(|v| FULL_LIMITS.contains(v))
}

pub(super) fn parse_diff_limit_key(key: &str) -> String {
    if key == "ludusavi" {
        String::new()
    } else {
        key.to_string()
    }
}

pub(super) fn build_full_limit_select(
    current: u32,
    window: &mut Window,
    cx: &mut Context<BackupPanel>,
) -> Entity<SelectState<Vec<ChoiceItem>>> {
    let idx = FULL_LIMITS.iter().position(|&n| n == current).unwrap_or(0);
    let items = full_limit_items();
    cx.new(|cx| SelectState::new(items, Some(IndexPath::default().row(idx)), window, cx))
}

pub(super) fn build_diff_limit_select(
    current: &str,
    window: &mut Window,
    cx: &mut Context<BackupPanel>,
) -> Entity<SelectState<Vec<ChoiceItem>>> {
    let idx = DIFF_LIMITS.iter().position(|&v| v == current).unwrap_or(0);
    let items = diff_limit_items();
    cx.new(|cx| SelectState::new(items, Some(IndexPath::default().row(idx)), window, cx))
}

/// Shared compact reset icon button with optional `debug_selector`.
pub(super) fn reset_default_btn(
    id: &'static str,
    with_debug: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let mut btn = CapsuleBtn::icon_only(id, IconName::RotateCcw, t("settings.field.use_default"));
    btn.size = Size::XSmall;
    btn.compact = false;
    if with_debug {
        btn.debug_id = Some(SharedString::new_static(id));
    }
    btn.on_click = Some(Box::new(move |_, w, cx| on_click(w, cx)));
    btn.into_any_element()
}

/// Shared `- / value / +` numeric stepper control.
pub(super) fn stepper_ctrl(
    less_id: &'static str,
    more_id: &'static str,
    value: u32,
    min: u32,
    max: u32,
    on_set: impl Fn(u32, &mut Window, &mut App) + Clone + 'static,
) -> AnyElement {
    let mk = |id: &'static str, icon: IconName, a11y: SharedString, disabled: bool, next: u32| {
        let mut btn = CapsuleBtn::new(id.into(), irori_ui::components::CapsuleBtnVariant::Outline);
        btn.size = Size::XSmall;
        btn.icon = Some(icon);
        btn.a11y_label = Some(a11y);
        btn.disabled = disabled;
        let on_set = on_set.clone();
        btn.on_click = Some(Box::new(move |_, w, cx| on_set(next, w, cx)));
        btn
    };
    h_flex()
        .gap_1p5()
        .items_center()
        .child(mk(
            less_id,
            IconName::Minus,
            t("settings.backup.keep_fewer"),
            value <= min,
            value.saturating_sub(1).max(min),
        ))
        .child(
            div()
                .min_w_8()
                .flex()
                .justify_center()
                .text_sm()
                .font_medium()
                .child(value.to_string()),
        )
        .child(mk(
            more_id,
            IconName::Plus,
            t("settings.backup.keep_more"),
            value >= max,
            (value + 1).min(max),
        ))
        .into_any_element()
}

impl BackupPanel {
    /// Keep Game saves controls in sync when settings change elsewhere (e.g.
    /// Game defaults or Ludusavi's Choose program button).
    pub(super) fn sync_saves_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = backend(cx).settings.app();
        if self.ludusavi_path.read(cx).value().as_ref() != app.ludusavi_path {
            let v = app.ludusavi_path.clone();
            self.ludusavi_path
                .update(cx, |s, cx| s.set_value(v, window, cx));
        }
        if self.ludusavi_backup_path.read(cx).value().as_ref() != app.ludusavi_backup_path {
            let v = app.ludusavi_backup_path.clone();
            self.ludusavi_backup_path
                .update(cx, |s, cx| s.set_value(v, window, cx));
        }
        let full_idx = FULL_LIMITS
            .iter()
            .position(|&n| n == app.ludusavi_full_limit)
            .unwrap_or(0);
        self.ludusavi_full_limit.update(cx, |s, cx| {
            s.set_selected_index(Some(IndexPath::default().row(full_idx)), window, cx)
        });
        let diff_idx = DIFF_LIMITS
            .iter()
            .position(|&v| v == app.ludusavi_differential_limit)
            .unwrap_or(0);
        self.ludusavi_diff_limit.update(cx, |s, cx| {
            s.set_selected_index(Some(IndexPath::default().row(diff_idx)), window, cx)
        });
    }

    pub(super) fn retranslate_saves_controls(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app = backend(cx).settings.app();
        let full_items = full_limit_items();
        let full_idx = FULL_LIMITS
            .iter()
            .position(|&n| n == app.ludusavi_full_limit)
            .unwrap_or(0);
        self.ludusavi_full_limit.update(cx, |s, cx| {
            s.set_items(full_items, window, cx);
            s.set_selected_index(Some(IndexPath::default().row(full_idx)), window, cx);
        });
        let diff_items = diff_limit_items();
        let diff_idx = DIFF_LIMITS
            .iter()
            .position(|&v| v == app.ludusavi_differential_limit)
            .unwrap_or(0);
        self.ludusavi_diff_limit.update(cx, |s, cx| {
            s.set_items(diff_items, window, cx);
            s.set_selected_index(Some(IndexPath::default().row(diff_idx)), window, cx);
        });
        let p1 = t("settings.field.ludusavi_path.placeholder");
        self.ludusavi_path
            .update(cx, |s, cx| s.set_placeholder(p1, window, cx));
        let p2 = t("settings.field.ludusavi_backup_path.placeholder");
        self.ludusavi_backup_path
            .update(cx, |s, cx| s.set_placeholder(p2, window, cx));
    }

    pub(super) fn commit_ludusavi_paths(&mut self, cx: &mut Context<Self>) {
        let prog = self.ludusavi_path.read(cx).value().trim().to_string();
        let folder = self
            .ludusavi_backup_path
            .read(cx)
            .value()
            .trim()
            .to_string();
        let b = backend(cx);
        let app = b.settings.app();
        if app.ludusavi_path != prog || app.ludusavi_backup_path != folder {
            b.settings.update_app(|s| {
                s.ludusavi_path = prog;
                s.ludusavi_backup_path = folder;
            });
        }
    }

    fn pick_ludusavi_path(&mut self, is_dir: bool, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = if is_dir {
            t("settings.picker.choose_folder")
        } else {
            t("settings.picker.choose_file")
        };
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: !is_dir,
            directories: is_dir,
            multiple: false,
            prompt: Some(prompt),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(p) = paths.into_iter().next()
            {
                let _ = this.update_in(cx, |this, window, cx| {
                    let text = p.to_string_lossy().into_owned();
                    let (input, apply): (
                        &Entity<InputState>,
                        fn(&mut irori_core::AppSettings, String),
                    ) = if is_dir {
                        (&this.ludusavi_backup_path, |s, v| {
                            s.ludusavi_backup_path = v
                        })
                    } else {
                        (&this.ludusavi_path, |s, v| s.ludusavi_path = v)
                    };
                    input.update(cx, |s, cx| s.set_value(text.clone(), window, cx));
                    backend(cx).settings.update_app(|s| apply(s, text));
                });
            }
        })
        .detach();
    }

    fn saves_row(
        &self,
        path: &'static str,
        label: SharedString,
        tip: SharedString,
        changed: bool,
        reset: Option<AnyElement>,
        control: AnyElement,
    ) -> AnyElement {
        let mut row = SettingRow::new(label, control)
            .id(ElementId::Name(format!("row-{path}").into()))
            .debug_selector(format!("row-{path}").into())
            .tooltip(SharedString::new_static(path), tip);
        row.reset = reset;
        row.changed_from_default = changed;
        row.highlighted = self.highlighted_field == Some(path);
        row.into_any_element()
    }

    fn path_input_row(
        &self,
        path: &'static str,
        label: SharedString,
        tip: SharedString,
        input: &Entity<InputState>,
        is_dir: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pick_tip = if is_dir {
            t("settings.picker.choose_folder")
        } else {
            t("settings.picker.choose_file")
        };
        let picker = Button::new(ElementId::Name(format!("pick-{path}").into()))
            .ghost()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::FolderOpen)
            .accessibility_label(pick_tip.clone())
            .tooltip(pick_tip)
            .on_click(cx.listener(move |this, _, w, cx| this.pick_ludusavi_path(is_dir, w, cx)));
        let ctrl = capsule_input_shell(cx)
            .w_full()
            .child(
                Input::new(input)
                    .id(ElementId::Name(format!("field-{path}").into()))
                    .appearance(false)
                    .aria_label(label.clone())
                    .w_full()
                    .suffix(picker),
            )
            .into_any_element();
        let mut row = SettingRow::new(label, ctrl)
            .id(ElementId::Name(format!("row-{path}").into()))
            .debug_selector(format!("row-{path}").into())
            .stacked(true)
            .tooltip(path.into(), tip);
        row.highlighted = self.highlighted_field == Some(path);
        if !input.read(cx).value().is_empty() {
            let id = if is_dir {
                "reset-iroriLudusaviBackupPath"
            } else {
                "reset-iroriLudusaviPath"
            };
            let panel = cx.weak_entity();
            row.reset = Some(reset_default_btn(id, true, move |w, cx| {
                if let Some(panel) = panel.upgrade() {
                    panel.update(cx, |this, cx| {
                        let field = if is_dir {
                            &this.ludusavi_backup_path
                        } else {
                            &this.ludusavi_path
                        };
                        field.update(cx, |s, cx| s.set_value(String::new(), w, cx));
                        this.commit_ludusavi_paths(cx);
                        if !is_dir {
                            this.refresh_ludusavi(w, cx);
                        }
                        cx.notify();
                    });
                }
            }));
        }
        row.into_any_element()
    }

    fn render_ludusavi_status_row(&self, cx: &mut Context<Self>) -> Stateful<gpui_kit::Div> {
        let content = match self.ludusavi.info(cx) {
            Some(Some(info)) => {
                let found = match (&info.version, info.is_flatpak) {
                    (Some(v), true) => {
                        t_args("settings.saves.ludusavi_found_flatpak", &[("version", v)])
                    }
                    (Some(v), false) => t_args("settings.saves.ludusavi_found", &[("version", v)]),
                    (None, _) => t("settings.saves.ludusavi_found_no_version"),
                };
                let cmd: SharedString = info.command.clone().into();
                let c = UiColors::of(cx);
                let success = legible(c.success, &[c.secondary], ICON_CONTRAST, cx);
                let mut refresh = CapsuleBtn::outline(
                    "ludusavi-refresh",
                    t("settings.saves.ludusavi_check_again"),
                );
                refresh.icon = Some(IconName::RefreshCw);
                refresh.on_click = Some(Box::new(cx.listener(|this, _, w, cx| {
                    this.refresh_ludusavi(w, cx);
                })));
                h_flex()
                    .w_full()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .id("ludusavi-status-pill")
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .items_center()
                            .tooltip(move |w, cx| irori_ui::tooltip::plain(cmd.clone(), w, cx))
                            .child(Icon::new(IconName::CircleCheck).small().text_color(success))
                            .child(div().text_sm().font_semibold().truncate().child(found)),
                    )
                    .child(refresh)
                    .into_any_element()
            }
            _ => self.ludusavi.view.clone().into_any_element(),
        };
        let highlighted = self.highlighted_field == Some("panel.ludusavi");
        let theme = cx.theme();
        div()
            .id("row-panel.ludusavi")
            .debug_selector(|| "row-panel.ludusavi".to_string())
            .w_full()
            .px_4()
            .py_3()
            .when(highlighted, |d| {
                d.rounded(theme.radius)
                    .bg(theme.primary.opacity(0.14))
                    .border_1()
                    .border_color(theme.primary.opacity(0.45))
            })
            .rounded_xl()
            .bg(theme.blue.opacity(0.08))
            .child(
                h_flex()
                    .gap_3()
                    .child(icon_halo(
                        IconName::ShieldCheck,
                        theme.blue,
                        gpui_kit::rems(2.6),
                        cx,
                    ))
                    .child(div().flex_1().min_w_0().child(content)),
            )
    }

    pub(super) fn render_saves_tab(
        &mut self,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let app = backend(cx).settings.app();
        let def = crate::changed_defaults::default_app();
        let highlight_on = app.ui.highlight_changed_settings;

        // ---- Card 1: Per-game defaults ----
        let after_changed =
            highlight_on && app.game.ludusavi_auto_backup != def.game.ludusavi_auto_backup;
        let def_after = def.game.ludusavi_auto_backup;
        let after_label = t("settings.saves.default_after_session");
        let after_row = self.saves_row(
            "iroriLudusaviAutoBackup",
            after_label.clone(),
            t("settings.field.ludusavi_auto_backup.tip"),
            after_changed,
            after_changed.then(|| {
                reset_default_btn("reset-iroriLudusaviAutoBackup", true, move |_, cx| {
                    backend(cx)
                        .settings
                        .update_app(|s| s.game.ludusavi_auto_backup = def_after);
                })
            }),
            Switch::new("saves-ludusavi-after-session")
                .checked(app.game.ludusavi_auto_backup)
                .accessibility_label(after_label)
                .on_change(|on: &bool, _, cx| {
                    let on = *on;
                    backend(cx)
                        .settings
                        .update_app(|s| s.game.ludusavi_auto_backup = on);
                })
                .into_any_element(),
        );

        let interval_changed =
            highlight_on && app.game.ludusavi_interval != def.game.ludusavi_interval;
        let def_interval = def.game.ludusavi_interval;
        let current_interval = app.game.ludusavi_interval;
        let interval_row = self.saves_row(
            "iroriLudusaviInterval",
            t("settings.field.ludusavi_interval.label"),
            t("settings.field.ludusavi_interval.tip"),
            interval_changed,
            interval_changed.then(|| {
                reset_default_btn("reset-iroriLudusaviInterval", true, move |_, cx| {
                    backend(cx)
                        .settings
                        .update_app(|s| s.game.ludusavi_interval = def_interval);
                })
            }),
            Button::new("saves-interval")
                .outline()
                .small()
                .dropdown_caret(true)
                .label(
                    INTERVALS
                        .iter()
                        .find(|(m, _)| *m == current_interval)
                        .map(|(_, label)| t(label))
                        .unwrap_or_else(|| format!("{current_interval} min").into()),
                )
                .dropdown_menu(move |mut menu, _, _| {
                    for (minutes, label) in INTERVALS {
                        menu = menu.item(
                            PopupMenuItem::new(t(label))
                                .checked(minutes == current_interval)
                                .on_click(move |_, _, cx| {
                                    backend(cx)
                                        .settings
                                        .update_app(|s| s.game.ludusavi_interval = minutes);
                                }),
                        );
                    }
                    menu
                })
                .into_any_element(),
        );

        let auto_cloud_changed =
            highlight_on && app.game.auto_sync_saves != def.game.auto_sync_saves;
        let def_cloud = def.game.auto_sync_saves;
        let cloud_label = t("settings.field.auto_sync_saves.label");
        let auto_cloud_row = self.saves_row(
            "autoSyncSaves",
            cloud_label.clone(),
            t("settings.field.auto_sync_saves.tip"),
            auto_cloud_changed,
            auto_cloud_changed.then(|| {
                reset_default_btn("reset-autoSyncSaves", true, move |_, cx| {
                    backend(cx)
                        .settings
                        .update_app(|s| s.game.auto_sync_saves = def_cloud);
                })
            }),
            Switch::new("saves-auto-cloud-sync")
                .checked(app.game.auto_sync_saves)
                .accessibility_label(cloud_label)
                .on_change(|on: &bool, _, cx| {
                    let on = *on;
                    backend(cx)
                        .settings
                        .update_app(|s| s.game.auto_sync_saves = on);
                })
                .into_any_element(),
        );

        let defaults_card = card(
            t("settings.saves.defaults_heading"),
            IconName::Gamepad2,
            true,
            vec![after_row, interval_row, auto_cloud_row],
            cx,
        );
        let local_card = self.render_local_and_rollback_card(&app, def, highlight_on, cx);
        let expanded = self.ludusavi_path_expanded;
        let executable = group_panel(cx)
            .debug_selector(|| "backup-ludusavi-path-disclosure".into())
            .child(disclosure_row(
                "backup-ludusavi-path-disclosure",
                Some(IconName::Terminal),
                t("settings.field.ludusavi_path.label"),
                None,
                expanded,
                cx,
                cx.listener(|this, _, _, cx| {
                    this.ludusavi_path_expanded = !this.ludusavi_path_expanded;
                    cx.notify();
                }),
            ))
            .when(expanded, |group| {
                group.child(self.path_input_row(
                    "iroriLudusaviPath",
                    t("settings.field.ludusavi_path.label"),
                    t("settings.field.ludusavi_path.tip"),
                    &self.ludusavi_path.clone(),
                    false,
                    cx,
                ))
            });
        let left = v_flex()
            .min_w_0()
            .gap_3()
            .child(defaults_card)
            .child(executable);
        v_flex()
            .w_full()
            .gap_4()
            .child(self.render_ludusavi_status_row(cx))
            .child(super::columns(wide, left, local_card))
    }

    fn render_local_and_rollback_card(
        &mut self,
        app: &irori_core::AppSettings,
        def: &irori_core::AppSettings,
        highlight_on: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let folder_row = self.path_input_row(
            "iroriLudusaviBackupPath",
            t("settings.field.ludusavi_backup_path.label"),
            t("settings.field.ludusavi_backup_path.tip"),
            &self.ludusavi_backup_path.clone(),
            true,
            cx,
        );

        let retention = [
            (
                "iroriLudusaviFullLimit",
                t("settings.pair.full_backups"),
                t("settings.field.ludusavi_full_limit.tip"),
                &self.ludusavi_full_limit,
                app.ludusavi_full_limit != def.ludusavi_full_limit,
            ),
            (
                "iroriLudusaviDifferentialLimit",
                t("settings.pair.incremental_per_full"),
                t("settings.field.ludusavi_differential_limit.tip"),
                &self.ludusavi_diff_limit,
                app.ludusavi_differential_limit != def.ludusavi_differential_limit,
            ),
        ];
        let mut rows = vec![folder_row];
        for (path, label, tip, select, changed) in retention {
            let full = path == "iroriLudusaviFullLimit";
            let reset = changed.then(|| {
                let id = if full {
                    "reset-iroriLudusaviFullLimit"
                } else {
                    "reset-iroriLudusaviDifferentialLimit"
                };
                reset_default_btn(id, true, move |_, cx| {
                    backend(cx).settings.update_app(|s| {
                        if full {
                            s.ludusavi_full_limit =
                                crate::changed_defaults::default_app().ludusavi_full_limit;
                        } else {
                            s.ludusavi_differential_limit.clear();
                        }
                    })
                })
            });
            let picker = capsule_input_shell(cx).w_48().max_w_full().child(
                Select::new(select)
                    .id(ElementId::Name(format!("field-{path}").into()))
                    .appearance(false)
                    .accessibility_label(label.clone())
                    .w_full(),
            );
            let row = self.saves_row(
                path,
                label,
                tip,
                changed && highlight_on,
                reset,
                picker.into_any_element(),
            );
            rows.push(if full {
                div()
                    .debug_selector(|| "pair-iroriLudusaviFullLimit".into())
                    .child(row)
                    .into_any_element()
            } else {
                row
            });
        }

        let snapshots = app.save_snapshots.min(MAX_SNAPSHOTS);
        let snapshots_changed = highlight_on && app.save_snapshots != def.save_snapshots;
        let def_snaps = def.save_snapshots;
        let snapshots_row = self.saves_row(
            "iroriSaveSnapshots",
            t("settings.field.save_snapshots.label"),
            t("settings.field.save_snapshots.help"),
            snapshots_changed,
            snapshots_changed.then(|| {
                reset_default_btn("reset-iroriSaveSnapshots", true, move |_, cx| {
                    backend(cx)
                        .settings
                        .update_app(|s| s.save_snapshots = def_snaps);
                })
            }),
            stepper_ctrl(
                "saves-snapshots-less",
                "saves-snapshots-more",
                snapshots,
                0,
                MAX_SNAPSHOTS,
                |next, _, cx| backend(cx).settings.update_app(|s| s.save_snapshots = next),
            ),
        );

        rows.push(snapshots_row);
        card(
            t("settings.saves.local_rollback_heading"),
            IconName::HardDrive,
            true,
            rows,
            cx,
        )
    }
}
