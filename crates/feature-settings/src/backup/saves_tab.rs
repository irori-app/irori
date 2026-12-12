//! `Saves & backup -> Game saves` tab: Card 1 holds per-game defaults
//! (after-session, while-playing, auto-sync cloud saves) and Card 2 holds
//! local Ludusavi & rollback settings.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IndexPath, Sizable as _, StyledExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Window, div,
};
use irori_services::ludusavi::Source as LudusaviSource;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, legible};
use irori_ui::surface::hairline_color;

use crate::form::ChoiceItem;
use crate::widgets::{
    CAPSULE_RADIUS, PairedRow, RowState, SegmentedOption, capsule_choice, capsule_input_shell,
    disclosure_row, field_row, group_header, group_panel, paired_field_row, plain_tooltip,
};

use super::{BackupPanel, MAX_SNAPSHOTS};

const INTERVALS: [(u32, &str, &str); 5] = [
    (
        0,
        "settings.option.ludusavi_interval_short.0",
        "settings.option.ludusavi_interval.0",
    ),
    (
        15,
        "settings.option.ludusavi_interval_short.15",
        "settings.option.ludusavi_interval.15",
    ),
    (
        30,
        "settings.option.ludusavi_interval_short.30",
        "settings.option.ludusavi_interval.30",
    ),
    (
        60,
        "settings.option.ludusavi_interval_short.60",
        "settings.option.ludusavi_interval.60",
    ),
    (
        120,
        "settings.option.ludusavi_interval_short.120",
        "settings.option.ludusavi_interval.120",
    ),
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
            let key = if v.is_empty() { "ludusavi" } else { v };
            ChoiceItem::new(key, label)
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
                    if is_dir {
                        this.ludusavi_backup_path
                            .update(cx, |s, cx| s.set_value(text.clone(), window, cx));
                        backend(cx)
                            .settings
                            .update_app(|s| s.ludusavi_backup_path = text);
                    } else {
                        this.ludusavi_path
                            .update(cx, |s, cx| s.set_value(text.clone(), window, cx));
                        backend(cx).settings.update_app(|s| s.ludusavi_path = text);
                    }
                });
            }
        })
        .detach();
    }

    fn highlight_row(
        &self,
        path: &'static str,
        row: gpui_kit::Div,
        cx: &App,
    ) -> Stateful<gpui_kit::Div> {
        let highlighted = self.highlighted_field == Some(path);
        let theme = cx.theme();
        row.id(ElementId::Name(format!("row-{path}").into()))
            .debug_selector(move || format!("row-{path}"))
            .when(highlighted, |d| {
                d.rounded(theme.radius)
                    .bg(theme.primary.opacity(0.14))
                    .border_1()
                    .border_color(theme.primary.opacity(0.45))
            })
    }

    fn render_ludusavi_status_row(&self, cx: &mut Context<Self>) -> Stateful<gpui_kit::Div> {
        let content = match self.ludusavi.read(cx).info() {
            Some(Some(info)) => {
                let found = match (&info.version, info.source) {
                    (Some(v), LudusaviSource::Flatpak) => {
                        t_args("settings.saves.ludusavi_found_flatpak", &[("version", v)])
                    }
                    (Some(v), _) => t_args("settings.saves.ludusavi_found", &[("version", v)]),
                    (None, _) => t("settings.saves.ludusavi_found_no_version"),
                };
                let cmd: SharedString = info.command.clone().into();
                let success = legible(
                    cx.theme().success,
                    &[cx.theme().secondary],
                    ICON_CONTRAST,
                    cx,
                );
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
                            .tooltip(move |window, cx| plain_tooltip(cmd.clone(), window, cx))
                            .child(Icon::new(IconName::CircleCheck).small().text_color(success))
                            .child(div().text_sm().font_semibold().truncate().child(found)),
                    )
                    .child(
                        Button::new("ludusavi-refresh")
                            .ghost()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::RefreshCw)
                            .accessibility_label(t("settings.saves.ludusavi_check_again"))
                            .tooltip(t("settings.saves.ludusavi_check_again"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.refresh_ludusavi(window, cx);
                            })),
                    )
                    .into_any_element()
            }
            _ => self.ludusavi.clone().into_any_element(),
        };
        self.highlight_row(
            "panel.ludusavi",
            div().w_full().px_4().py_3().child(content),
            cx,
        )
    }

    pub(super) fn render_saves_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let border = hairline_color(cx);
        let app = backend(cx).settings.app();
        let def = crate::changed_defaults::default_app();
        let highlight_on = app.ui.highlight_changed_settings;

        // ---- Card 1: Per-game defaults ----
        let after_changed =
            highlight_on && app.game.ludusavi_auto_backup != def.game.ludusavi_auto_backup;
        let after_reset = after_changed.then(|| {
            let default_val = def.game.ludusavi_auto_backup;
            Button::new("reset-iroriLudusaviAutoBackup")
                .debug_selector(|| "reset-iroriLudusaviAutoBackup".into())
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .accessibility_label(t("settings.field.use_default"))
                .tooltip(t("settings.field.use_default"))
                .on_click(move |_, _, cx| {
                    backend(cx)
                        .settings
                        .update_app(|s| s.game.ludusavi_auto_backup = default_val);
                })
                .into_any_element()
        });
        let after_row = self.highlight_row(
            "iroriLudusaviAutoBackup",
            field_row(
                RowState {
                    label: t("settings.saves.default_after_session"),
                    tooltip: Some((
                        SharedString::new_static("iroriLudusaviAutoBackup"),
                        t("settings.field.ludusavi_auto_backup.tip"),
                    )),
                    reset: after_reset,
                    changed_from_default: after_changed,
                    ..RowState::default()
                },
                Switch::new("saves-ludusavi-after-session")
                    .checked(app.game.ludusavi_auto_backup)
                    .accessibility_label(t("settings.saves.default_after_session"))
                    .on_change(|on: &bool, _, cx| {
                        let on = *on;
                        backend(cx)
                            .settings
                            .update_app(|s| s.game.ludusavi_auto_backup = on);
                    })
                    .into_any_element(),
                cx,
            ),
            cx,
        );

        let interval_changed =
            highlight_on && app.game.ludusavi_interval != def.game.ludusavi_interval;
        let interval_reset = interval_changed.then(|| {
            let default_val = def.game.ludusavi_interval;
            Button::new("reset-iroriLudusaviInterval")
                .debug_selector(|| "reset-iroriLudusaviInterval".into())
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .accessibility_label(t("settings.field.use_default"))
                .tooltip(t("settings.field.use_default"))
                .on_click(move |_, _, cx| {
                    backend(cx)
                        .settings
                        .update_app(|s| s.game.ludusavi_interval = default_val);
                })
                .into_any_element()
        });
        let current_interval = app.game.ludusavi_interval;
        let interval_options = INTERVALS.into_iter().map(|(mins, short_key, full_key)| {
            let id_str = format!("saves-ludusavi-interval-{mins}");
            SegmentedOption {
                id: ElementId::Name(id_str.clone().into()),
                debug_id: id_str,
                label: t(short_key),
                tooltip: Some(t(full_key)),
                selected: current_interval == mins,
                on_click: Box::new(move |_, _, cx| {
                    backend(cx)
                        .settings
                        .update_app(|s| s.game.ludusavi_interval = mins);
                }),
            }
        });
        let interval_row = self.highlight_row(
            "iroriLudusaviInterval",
            field_row(
                RowState {
                    label: t("settings.field.ludusavi_interval.label"),
                    tooltip: Some((
                        SharedString::new_static("iroriLudusaviInterval"),
                        t("settings.field.ludusavi_interval.tip"),
                    )),
                    reset: interval_reset,
                    changed_from_default: interval_changed,
                    ..RowState::default()
                },
                capsule_choice(interval_options, false, cx),
                cx,
            ),
            cx,
        );

        let auto_cloud_changed =
            highlight_on && app.game.auto_sync_saves != def.game.auto_sync_saves;
        let auto_cloud_reset = auto_cloud_changed.then(|| {
            let default_val = def.game.auto_sync_saves;
            Button::new("reset-autoSyncSaves")
                .debug_selector(|| "reset-autoSyncSaves".into())
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .accessibility_label(t("settings.field.use_default"))
                .tooltip(t("settings.field.use_default"))
                .on_click(move |_, _, cx| {
                    backend(cx)
                        .settings
                        .update_app(|s| s.game.auto_sync_saves = default_val);
                })
                .into_any_element()
        });
        let auto_cloud_row = self.highlight_row(
            "autoSyncSaves",
            field_row(
                RowState {
                    label: t("settings.field.auto_sync_saves.label"),
                    tooltip: Some((
                        SharedString::new_static("autoSyncSaves"),
                        t("settings.field.auto_sync_saves.tip"),
                    )),
                    reset: auto_cloud_reset,
                    changed_from_default: auto_cloud_changed,
                    ..RowState::default()
                },
                Switch::new("saves-auto-cloud-sync")
                    .checked(app.game.auto_sync_saves)
                    .accessibility_label(t("settings.field.auto_sync_saves.label"))
                    .on_change(|on: &bool, _, cx| {
                        let on = *on;
                        backend(cx)
                            .settings
                            .update_app(|s| s.game.auto_sync_saves = on);
                    })
                    .into_any_element(),
                cx,
            ),
            cx,
        );

        let defaults_card = group_panel(cx)
            .child(after_row)
            .child(div().border_t_1().border_color(border).child(interval_row))
            .child(
                div()
                    .border_t_1()
                    .border_color(border)
                    .child(auto_cloud_row),
            );

        // ---- Card 2: Local saves & rollback ----
        let status_row = self.render_ludusavi_status_row(cx);
        let local_card = self.append_local_and_rollback(group_panel(cx).child(status_row), cx);

        v_flex()
            .w_full()
            .gap_1()
            .child(group_header(
                t("settings.saves.defaults_heading"),
                None,
                true,
                cx,
            ))
            .child(defaults_card)
            .child(group_header(
                t("settings.saves.local_rollback_heading"),
                None,
                false,
                cx,
            ))
            .child(local_card)
    }

    fn append_local_and_rollback(
        &mut self,
        card: gpui_kit::Div,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let theme = cx.theme();
        let border = hairline_color(cx);
        let app = backend(cx).settings.app();
        let def = crate::changed_defaults::default_app();
        let highlight_on = app.ui.highlight_changed_settings;

        let folder_picker = Button::new("pick-iroriLudusaviBackupPath")
            .ghost()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::FolderOpen)
            .accessibility_label(t("settings.picker.choose_folder"))
            .tooltip(t("settings.picker.choose_folder"))
            .on_click(cx.listener(|this, _, window, cx| this.pick_ludusavi_path(true, window, cx)));
        let folder_row = self.highlight_row(
            "iroriLudusaviBackupPath",
            field_row(
                RowState {
                    label: t("settings.field.ludusavi_backup_path.label"),
                    tooltip: Some((
                        SharedString::new_static("iroriLudusaviBackupPath"),
                        t("settings.field.ludusavi_backup_path.tip"),
                    )),
                    ..RowState::default()
                },
                capsule_input_shell(cx)
                    .w_72()
                    .max_w_full()
                    .child(
                        Input::new(&self.ludusavi_backup_path)
                            .id("field-iroriLudusaviBackupPath")
                            .appearance(false)
                            .aria_label(t("settings.field.ludusavi_backup_path.label"))
                            .w_full()
                            .suffix(folder_picker),
                    )
                    .into_any_element(),
                cx,
            ),
            cx,
        );

        let pair_highlighted = matches!(
            self.highlighted_field,
            Some("iroriLudusaviFullLimit" | "iroriLudusaviDifferentialLimit")
        );
        let retention_changed = highlight_on
            && (app.ludusavi_full_limit != def.ludusavi_full_limit
                || app.ludusavi_differential_limit.trim()
                    != def.ludusavi_differential_limit.trim());
        let retention_reset = retention_changed.then(|| {
            let def_full = def.ludusavi_full_limit;
            Button::new("reset-iroriLudusaviFullLimit")
                .debug_selector(|| "reset-iroriLudusaviFullLimit".into())
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .accessibility_label(t("settings.field.use_default"))
                .tooltip(t("settings.field.use_default"))
                .on_click(move |_, _, cx| {
                    backend(cx).settings.update_app(|s| {
                        s.ludusavi_full_limit = def_full;
                        s.ludusavi_differential_limit.clear();
                    });
                })
                .into_any_element()
        });
        let retention_row = paired_field_row(
            PairedRow {
                label: t("settings.pair.ludusavi_retention"),
                help: SharedString::default(),
                tooltip: Some((
                    SharedString::new_static("iroriLudusaviFullLimit"),
                    t("settings.pair.ludusavi_retention.tip"),
                )),
                first_sublabel: t("settings.pair.full_backups"),
                first_ctrl: capsule_input_shell(cx)
                    .w_48()
                    .max_w_full()
                    .child(
                        Select::new(&self.ludusavi_full_limit)
                            .id("field-iroriLudusaviFullLimit")
                            .appearance(false)
                            .accessibility_label(t("settings.field.ludusavi_full_limit.label"))
                            .w_full(),
                    )
                    .into_any_element(),
                separator: None,
                second_sublabel: t("settings.pair.incremental_per_full"),
                second_ctrl: capsule_input_shell(cx)
                    .w_48()
                    .max_w_full()
                    .child(
                        Select::new(&self.ludusavi_diff_limit)
                            .id("field-iroriLudusaviDifferentialLimit")
                            .appearance(false)
                            .accessibility_label(t(
                                "settings.field.ludusavi_differential_limit.label",
                            ))
                            .w_full(),
                    )
                    .into_any_element(),
                reset: retention_reset,
                changed_from_default: retention_changed && !pair_highlighted,
                error: None,
            },
            cx,
        )
        .id("pair-iroriLudusaviFullLimit")
        .debug_selector(|| "pair-iroriLudusaviFullLimit".to_string())
        .when(pair_highlighted, |d| {
            d.rounded(theme.radius)
                .bg(theme.primary.opacity(0.14))
                .border_1()
                .border_color(theme.primary.opacity(0.45))
        });

        let snapshots = app.save_snapshots.min(MAX_SNAPSHOTS);
        let snapshots_changed = highlight_on && app.save_snapshots != def.save_snapshots;
        let snapshots_reset = snapshots_changed.then(|| {
            let default_val = def.save_snapshots;
            Button::new("reset-iroriSaveSnapshots")
                .debug_selector(|| "reset-iroriSaveSnapshots".into())
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .accessibility_label(t("settings.field.use_default"))
                .tooltip(t("settings.field.use_default"))
                .on_click(move |_, _, cx| {
                    backend(cx)
                        .settings
                        .update_app(|s| s.save_snapshots = default_val);
                })
                .into_any_element()
        });
        let snapshots_ctrl = h_flex()
            .gap_1p5()
            .items_center()
            .child(
                Button::new("saves-snapshots-less")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Minus)
                    .accessibility_label(t("settings.backup.keep_fewer"))
                    .disabled(snapshots == 0)
                    .on_click(move |_, _, cx| {
                        let next = snapshots.saturating_sub(1);
                        backend(cx).settings.update_app(|s| s.save_snapshots = next);
                    }),
            )
            .child(
                div()
                    .min_w_8()
                    .flex()
                    .justify_center()
                    .text_sm()
                    .font_medium()
                    .child(snapshots.to_string()),
            )
            .child(
                Button::new("saves-snapshots-more")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Plus)
                    .accessibility_label(t("settings.backup.keep_more"))
                    .disabled(snapshots >= MAX_SNAPSHOTS)
                    .on_click(move |_, _, cx| {
                        let next = (snapshots + 1).min(MAX_SNAPSHOTS);
                        backend(cx).settings.update_app(|s| s.save_snapshots = next);
                    }),
            )
            .into_any_element();
        let snapshots_row = self.highlight_row(
            "iroriSaveSnapshots",
            field_row(
                RowState {
                    label: t("settings.field.save_snapshots.label"),
                    tooltip: Some((
                        SharedString::new_static("iroriSaveSnapshots"),
                        t("settings.field.save_snapshots.help"),
                    )),
                    reset: snapshots_reset,
                    changed_from_default: snapshots_changed,
                    ..RowState::default()
                },
                snapshots_ctrl,
                cx,
            ),
            cx,
        );

        let path_picker = Button::new("pick-iroriLudusaviPath")
            .ghost()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::FolderOpen)
            .accessibility_label(t("settings.picker.choose_file"))
            .tooltip(t("settings.picker.choose_file"))
            .on_click(
                cx.listener(|this, _, window, cx| this.pick_ludusavi_path(false, window, cx)),
            );
        let path_row = self.highlight_row(
            "iroriLudusaviPath",
            field_row(
                RowState {
                    label: t("settings.field.ludusavi_path.label"),
                    tooltip: Some((
                        SharedString::new_static("iroriLudusaviPath"),
                        t("settings.field.ludusavi_path.tip"),
                    )),
                    ..RowState::default()
                },
                capsule_input_shell(cx)
                    .w_72()
                    .max_w_full()
                    .child(
                        Input::new(&self.ludusavi_path)
                            .id("field-iroriLudusaviPath")
                            .appearance(false)
                            .aria_label(t("settings.field.ludusavi_path.label"))
                            .w_full()
                            .suffix(path_picker),
                    )
                    .into_any_element(),
                cx,
            ),
            cx,
        );

        let custom_path_set = !app.ludusavi_path.trim().is_empty();
        let ludusavi_missing = matches!(self.ludusavi.read(cx).info(), Some(None));
        let force_show_path = custom_path_set || ludusavi_missing;
        let path_expanded = self.ludusavi_path_expanded;

        let card = card
            .child(div().border_t_1().border_color(border).child(folder_row))
            .child(div().border_t_1().border_color(border).child(retention_row))
            .child(div().border_t_1().border_color(border).child(snapshots_row));

        if force_show_path {
            card.child(div().border_t_1().border_color(border).child(path_row))
        } else {
            let toggle = div()
                .debug_selector(|| "backup-ludusavi-path-disclosure".to_string())
                .border_t_1()
                .border_color(border)
                .child(disclosure_row(
                    "backup-ludusavi-path-disclosure",
                    Some(IconName::Terminal),
                    t("settings.field.ludusavi_path.label"),
                    Some(t("settings.field.ludusavi_path.placeholder")),
                    path_expanded,
                    cx,
                    cx.listener(|this, _, _, cx| {
                        this.ludusavi_path_expanded = !this.ludusavi_path_expanded;
                        cx.notify();
                    }),
                ));
            card.child(toggle).when(path_expanded, |c| {
                c.child(div().border_t_1().border_color(border).child(path_row))
            })
        }
    }
}
