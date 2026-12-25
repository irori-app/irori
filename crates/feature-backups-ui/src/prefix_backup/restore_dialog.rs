//! Modal view for inspecting and restoring/importing a `.tar.zst` prefix backup.

use irori_services_backups::BackupsServiceExt as _;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _, Window, div,
};
use irori_core::GameId;
use irori_core::util::format_bytes;
use irori_services_backups::{PrefixRestorePlan, PrefixRestoreRequest};

use super::backup_dialog::{ToggleRowSpec, toggle_row};
use irori_ui::components::{Pill, PillTone, clamped_modal_height};
use irori_ui::i18n::{t, t_args};
use irori_ui::state::{backend, run};
use irori_ui::style::max_h_scroll;
use irori_ui::theme::UiColors;

enum RestoreStage {
    Loading,
    Ready(Box<PrefixRestorePlan>),
    Error(String),
}

pub(super) struct PrefixRestoreDialog {
    focus: FocusHandle,
    archive: PathBuf,
    target_override: Option<PathBuf>,
    attach_game: Option<GameId>,
    stage: RestoreStage,
    dest_dir: PathBuf,
    dest_exists: bool,
    overwrite: bool,
    attach_matched: bool,
    apply_settings: bool,
    recreate_links: std::collections::BTreeSet<String>,
    starting: bool,
}

impl Focusable for PrefixRestoreDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PrefixRestoreDialog {
    pub(super) fn new(
        archive: PathBuf,
        target_override: Option<PathBuf>,
        attach_game: Option<GameId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_dest = target_override.clone().unwrap_or_default();
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut this = Self {
            focus,
            archive,
            target_override,
            attach_game,
            stage: RestoreStage::Loading,
            dest_dir: initial_dest,
            dest_exists: false,
            overwrite: false,
            attach_matched: true,
            apply_settings: true,
            recreate_links: std::collections::BTreeSet::new(),
            starting: false,
        };
        this.load_plan(window, cx);
        this
    }

    fn load_plan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let archive = self.archive.clone();
        let override_dest = self.target_override.clone();
        let task = run(cx, async move {
            let plan = b.inspect_prefix_archive(&archive).await?;
            let effective_dest = override_dest.unwrap_or_else(|| plan.suggested_dest.clone());
            let check = effective_dest.clone();
            let exists = b
                .spawn_blocking(move || check.exists())
                .await
                .unwrap_or(plan.suggested_dest_exists);
            Ok((plan, effective_dest, exists))
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update(cx, |this, cx| {
                match res {
                    Ok((plan, effective_dest, exists)) => {
                        this.dest_dir = effective_dest;
                        this.dest_exists = exists;
                        this.overwrite = false;
                        this.apply_settings = this.plan_has_applicable_settings(&plan);
                        this.stage = RestoreStage::Ready(Box::new(plan));
                    }
                    Err(err) => {
                        this.stage = RestoreStage::Error(format!("{err:#}"));
                    }
                }
                cx.notify();
            }) {
                tracing::debug!("prefix restore dialog closed before inspect finished: {e:#}");
            }
        })
        .detach();
    }

    fn choose_destination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("ui.prefix_backup.choose_dest_prompt")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = rx.await else {
                return;
            };
            let Some(chosen) = paths.pop() else {
                return;
            };
            let check_task = cx.update(|_, cx| {
                let b = backend(cx);
                let p = chosen.clone();
                run(cx, async move {
                    Ok(b.spawn_blocking(move || p.exists()).await.unwrap_or(false))
                })
            });
            let Ok(check_task) = check_task else {
                return;
            };
            let exists = check_task.await.unwrap_or(false);
            if let Err(e) = this.update(cx, |this, cx| {
                this.dest_dir = chosen;
                this.dest_exists = exists;
                this.overwrite = false;
                cx.notify();
            }) {
                tracing::debug!("prefix restore dialog closed after folder pick: {e:#}");
            }
        })
        .detach();
    }

    fn confirm_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.starting {
            return;
        }
        let BackupPlanIds {
            attach_games,
            apply_settings_games,
        } = match &self.stage {
            RestoreStage::Ready(plan) => self.collect_target_games(plan),
            _ => return,
        };
        let req = PrefixRestoreRequest {
            archive: self.archive.clone(),
            dest_dir: self.dest_dir.clone(),
            overwrite: self.overwrite,
            attach_games,
            apply_settings_games,
            recreate_external_symlinks: self.recreate_links.iter().cloned().collect(),
        };
        self.starting = true;
        cx.notify();

        let b = backend(cx);
        let task = run(cx, async move { b.start_prefix_restore(req).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.starting = false;
                match res {
                    Ok(_) => {
                        window.close_dialog(cx);
                        window.push_notification(
                            Notification::info(t("ui.prefix_backup.restore_started_body"))
                                .title(t("ui.prefix_backup.restore_started_title")),
                            cx,
                        );
                    }
                    Err(err) => {
                        window.push_notification(
                            Notification::error(format!("{err:#}"))
                                .title(t("ui.prefix_backup.restore_start_failed")),
                            cx,
                        );
                        cx.notify();
                    }
                }
            }) {
                tracing::debug!("prefix restore dialog closed after start: {e:#}");
            }
        })
        .detach();
    }

    fn plan_has_applicable_settings(&self, plan: &PrefixRestorePlan) -> bool {
        plan.matched_games
            .iter()
            .any(|m| m.in_library && m.game_id.is_some() && m.has_settings)
            || (self.attach_game.is_some()
                && plan.manifest.games.len() == 1
                && plan
                    .manifest
                    .games
                    .first()
                    .is_some_and(|g| !g.settings.is_empty()))
    }

    fn collect_target_games(&self, plan: &PrefixRestorePlan) -> BackupPlanIds {
        let mut attach_games: Vec<GameId> = Vec::new();
        let mut apply_settings_games: Vec<GameId> = Vec::new();

        if self.attach_matched {
            for m in &plan.matched_games {
                if m.in_library
                    && let Some(id) = &m.game_id
                {
                    attach_games.push(id.clone());
                    if self.apply_settings && m.has_settings {
                        apply_settings_games.push(id.clone());
                    }
                }
            }
            if let Some(explicit) = &self.attach_game
                && !attach_games.contains(explicit)
            {
                attach_games.push(explicit.clone());
                if self.apply_settings
                    && plan.manifest.games.len() == 1
                    && plan
                        .manifest
                        .games
                        .first()
                        .is_some_and(|g| !g.settings.is_empty())
                {
                    apply_settings_games.push(explicit.clone());
                }
            }
        }
        BackupPlanIds {
            attach_games,
            apply_settings_games,
        }
    }

    fn render_summary_card(&self, plan: &PrefixRestorePlan, cx: &App) -> AnyElement {
        let c = UiColors::of(cx);
        let archive_name: SharedString = self
            .archive
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.archive.display().to_string())
            .into();

        let wine_row = plan.manifest.wine_version.as_ref().map(|w| {
            let status_pill = if plan.wine_build_installed {
                Pill::tonal(t("ui.prefix_backup.wine_installed"), PillTone::Success)
            } else {
                Pill::tonal(t("ui.prefix_backup.wine_missing"), PillTone::Warning)
            };
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1p5()
                        .items_center()
                        .child(
                            Icon::new(IconName::Wine)
                                .xsmall()
                                .text_color(c.muted)
                                .flex_shrink_0(),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(c.muted)
                                .child(w.name.clone()),
                        ),
                )
                .child(div().flex_shrink_0().child(status_pill))
        });

        v_flex()
            .w_full()
            .gap_1p5()
            .p_3()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(c.hairline)
            .bg(c.secondary.opacity(0.35))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_semibold()
                            .child(archive_name),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .flex_shrink_0()
                            .when_some(plan.manifest.arch.clone(), |row, arch| {
                                row.child(Pill::tonal(arch.into(), PillTone::Neutral))
                            })
                            .child(Pill::tonal(
                                format_bytes(plan.manifest.payload_bytes).into(),
                                PillTone::Primary,
                            )),
                    ),
            )
            .children(wine_row)
            .into_any_element()
    }

    fn render_ready(
        &self,
        plan: &PrefixRestorePlan,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let dest_text: SharedString = self.dest_dir.display().to_string().into();
        let summary_card = self.render_summary_card(plan, cx);

        let dest_card = v_flex()
            .w_full()
            .gap_2()
            .p_3()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(c.hairline)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(c.muted)
                            .child(t("ui.prefix_backup.dest_label")),
                    )
                    .child(
                        Button::new("prefix-restore-browse")
                            .xsmall()
                            .outline()
                            .rounded_full()
                            .disabled(self.starting)
                            .icon(IconName::FolderOpen)
                            .label(t("ui.prefix_backup.browse"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.choose_destination(window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_xs()
                    .font_family(mono)
                    .text_color(c.fg)
                    .truncate()
                    .child(dest_text),
            );

        let overwrite_card = self.dest_exists.then(|| {
            v_flex()
                .w_full()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(c.warning.opacity(0.5))
                .bg(c.warning.opacity(0.08))
                .overflow_hidden()
                .child(toggle_row(
                    ToggleRowSpec {
                        id: "prefix-restore-overwrite".into(),
                        label: t("ui.prefix_backup.overwrite_label"),
                        detail: t("ui.prefix_backup.overwrite_help"),
                        checked: self.overwrite,
                        disabled: self.starting,
                        top_border: false,
                    },
                    cx.listener(|this, checked: &bool, _, cx| {
                        this.overwrite = *checked;
                        cx.notify();
                    }),
                    cx,
                ))
        });

        let matched_in_lib: Vec<&str> = plan
            .matched_games
            .iter()
            .filter(|g| g.in_library)
            .map(|g| g.title.as_str())
            .collect();
        let has_attachable = !matched_in_lib.is_empty() || self.attach_game.is_some();
        let has_settings = self.plan_has_applicable_settings(plan);

        let games_card = has_attachable.then(|| {
            let attach_detail = if !matched_in_lib.is_empty() {
                t_args(
                    "ui.prefix_backup.attach_games_list",
                    &[("games", &matched_in_lib.join(", "))],
                )
            } else {
                t("ui.prefix_backup.attach_selected_game")
            };
            v_flex()
                .w_full()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(c.hairline)
                .overflow_hidden()
                .child(toggle_row(
                    ToggleRowSpec {
                        id: "prefix-restore-attach".into(),
                        label: t("ui.prefix_backup.attach_label"),
                        detail: attach_detail,
                        checked: self.attach_matched,
                        disabled: self.starting,
                        top_border: false,
                    },
                    cx.listener(|this, checked: &bool, _, cx| {
                        this.attach_matched = *checked;
                        cx.notify();
                    }),
                    cx,
                ))
                .when(self.attach_matched && has_settings, |card| {
                    card.child(toggle_row(
                        ToggleRowSpec {
                            id: "prefix-restore-settings".into(),
                            label: t("ui.prefix_backup.apply_settings_label"),
                            detail: t("ui.prefix_backup.apply_settings_help"),
                            checked: self.apply_settings,
                            disabled: self.starting,
                            top_border: true,
                        },
                        cx.listener(|this, checked: &bool, _, cx| {
                            this.apply_settings = *checked;
                            cx.notify();
                        }),
                        cx,
                    ))
                })
        });

        let links_card = self.render_external_symlinks_card(plan, cx);

        let can_confirm = !self.starting
            && !self.dest_dir.as_os_str().is_empty()
            && (!self.dest_exists || self.overwrite);

        let content = v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .child(summary_card)
            .child(dest_card)
            .children(overwrite_card)
            .children(games_card)
            .children(links_card);

        v_flex()
            .w_full()
            .min_w_0()
            .gap_4()
            .child(max_h_scroll(
                "prefix-restore-scroll",
                clamped_modal_height(24.0, window),
                content,
            ))
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("prefix-restore-cancel")
                            .ghost()
                            .rounded_full()
                            .disabled(self.starting)
                            .label(t("ui.prefix_backup.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("prefix-restore-confirm")
                            .primary()
                            .rounded_full()
                            .icon(IconName::ArchiveRestore)
                            .loading(self.starting)
                            .disabled(!can_confirm)
                            .label(t("ui.prefix_backup.restore_cta"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.confirm_restore(window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_external_symlinks_card(
        &self,
        plan: &PrefixRestorePlan,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if plan.external_symlinks.is_empty() {
            return None;
        }
        let c = UiColors::of(cx);
        let mut card = v_flex()
            .w_full()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(c.hairline)
            .overflow_hidden()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .text_xs()
                    .font_medium()
                    .text_color(c.muted)
                    .child(t("ui.prefix_backup.restore_links_header")),
            );
        for (ix, link) in plan.external_symlinks.iter().enumerate() {
            let rel = link.rel_path.clone();
            let checked = self.recreate_links.contains(&rel);
            let target_str = link.effective_target.display().to_string();
            let detail = if link.target_exists {
                t_args(
                    "ui.prefix_backup.restore_link_target",
                    &[("target", &target_str)],
                )
            } else {
                t_args(
                    "ui.prefix_backup.restore_link_missing",
                    &[("target", &target_str)],
                )
            };
            let rel_toggle = rel.clone();
            card = card.child(toggle_row(
                ToggleRowSpec {
                    id: format!("prefix-restore-link-{ix}").into(),
                    label: rel.into(),
                    detail,
                    checked,
                    disabled: self.starting,
                    top_border: true,
                },
                cx.listener(move |this, on: &bool, _, cx| {
                    if *on {
                        this.recreate_links.insert(rel_toggle.clone());
                    } else {
                        this.recreate_links.remove(&rel_toggle);
                    }
                    cx.notify();
                }),
                cx,
            ));
        }
        Some(card.into_any_element())
    }
}

struct BackupPlanIds {
    attach_games: Vec<GameId>,
    apply_settings_games: Vec<GameId>,
}

impl Render for PrefixRestoreDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let body = match &self.stage {
            RestoreStage::Loading => h_flex()
                .items_center()
                .justify_center()
                .gap_2()
                .py_6()
                .child(Spinner::new().small())
                .child(
                    div()
                        .text_sm()
                        .text_color(c.muted)
                        .child(t("ui.prefix_backup.reading_archive")),
                )
                .into_any_element(),
            RestoreStage::Ready(plan) => self.render_ready(plan, window, cx),
            RestoreStage::Error(msg) => v_flex()
                .w_full()
                .gap_4()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .p_3()
                        .rounded(cx.theme().radius)
                        .bg(c.danger.opacity(0.10))
                        .border_1()
                        .border_color(c.danger.opacity(0.4))
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .small()
                                .text_color(c.danger)
                                .flex_shrink_0(),
                        )
                        .child(div().flex_1().min_w_0().text_sm().child(msg.clone())),
                )
                .child(
                    DialogFooter::new().child(
                        Button::new("prefix-restore-error-close")
                            .ghost()
                            .rounded_full()
                            .label(t("ui.prefix_backup.close"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
                )
                .into_any_element(),
        };
        div()
            .track_focus(&self.focus)
            .w_full()
            .min_w_0()
            .child(body)
    }
}
