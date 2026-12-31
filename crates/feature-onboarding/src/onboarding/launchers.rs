//! The other launchers Irori imports from (Heroic, Lutris, Bottles, Faugus
//! Launcher, Playnite): which have data on this computer, and one import
//! of each with its state, drawn the same way in onboarding, the empty
//! library and Getting started. The imports themselves live in the shell
//! (`irori_ui::hooks`); they only read the other launcher.

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Icon, Sizable as _, v_flex};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions,
    SharedString, Styled as _, Task, div,
};
use irori_extras::launchers_detect::{self, ExternalLauncherKind};
use irori_settings_schema::LauncherPaths;
use irori_ui::components::StoreLogo;
use irori_ui::hooks::{self, ImportSummary, LutrisSummary};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use super::{outline_pill, success_dot_pill, tonal_accent};
use crate::common::{PILL, backend_op, notify_error, notify_success};

/// One line per kind of data the import brought over; empty when nothing
/// needed importing.
pub(super) fn import_summary_lines(s: &ImportSummary) -> Vec<SharedString> {
    let mut lines = Vec::new();
    if !s.stores.is_empty() {
        lines.push(t_args(
            "manage.onboarding.import.summary.stores",
            &[("stores", &s.stores.join(", "))],
        ));
    }
    let count = |n: usize| n.to_string();
    match s.games_with_settings {
        0 => {}
        1 => lines.push(t("manage.onboarding.import.summary.settings_one")),
        n => lines.push(t_args(
            "manage.onboarding.import.summary.settings_other",
            &[("count", &count(n))],
        )),
    }
    match s.favourites {
        0 => {}
        1 => lines.push(t("manage.onboarding.import.summary.favourites_one")),
        n => lines.push(t_args(
            "manage.onboarding.import.summary.favourites_other",
            &[("count", &count(n))],
        )),
    }
    match s.categories {
        0 => {}
        1 => lines.push(t("manage.onboarding.import.summary.categories_one")),
        n => lines.push(t_args(
            "manage.onboarding.import.summary.categories_other",
            &[("count", &count(n))],
        )),
    }
    lines
}

/// A launcher Irori imports games from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Launcher {
    Heroic,
    Lutris,
    Bottles,
    Faugus,
    Playnite,
    Itch,
    Scummvm,
}

impl Launcher {
    pub fn from_kind(kind: ExternalLauncherKind) -> Self {
        match kind {
            ExternalLauncherKind::Heroic => Launcher::Heroic,
            ExternalLauncherKind::Lutris => Launcher::Lutris,
            ExternalLauncherKind::Bottles => Launcher::Bottles,
            ExternalLauncherKind::Faugus => Launcher::Faugus,
            ExternalLauncherKind::Playnite => Launcher::Playnite,
            ExternalLauncherKind::Itch => Launcher::Itch,
            ExternalLauncherKind::Scummvm => Launcher::Scummvm,
        }
    }

    pub fn to_kind(self) -> ExternalLauncherKind {
        match self {
            Launcher::Heroic => ExternalLauncherKind::Heroic,
            Launcher::Lutris => ExternalLauncherKind::Lutris,
            Launcher::Bottles => ExternalLauncherKind::Bottles,
            Launcher::Faugus => ExternalLauncherKind::Faugus,
            Launcher::Playnite => ExternalLauncherKind::Playnite,
            Launcher::Itch => ExternalLauncherKind::Itch,
            Launcher::Scummvm => ExternalLauncherKind::Scummvm,
        }
    }

    /// Its own name; never translated.
    pub fn name(self) -> &'static str {
        self.to_kind().display_name()
    }

    pub(crate) fn id(self) -> &'static str {
        self.to_kind().id()
    }

    /// Its mark where Irori has one, else the import icon.
    pub fn icon(self) -> Icon {
        StoreLogo::of_importer(self.id())
            .map(StoreLogo::icon)
            .unwrap_or_else(|| Icon::new(IconName::Import))
    }

    fn import(self, cx: &mut App) -> Task<anyhow::Result<ImportOutcome>> {
        let task = match self {
            Launcher::Heroic => {
                let task = hooks::import_from_heroic(cx);
                return cx.spawn(async move |_| Ok(ImportOutcome::Heroic(task.await?)));
            }
            Launcher::Lutris => hooks::import_from_lutris(cx),
            Launcher::Bottles => hooks::import_from_bottles(cx),
            Launcher::Faugus => hooks::import_from_faugus(cx),
            Launcher::Playnite => hooks::import_from_playnite(cx),
            Launcher::Itch => hooks::import_from_itch(cx),
            Launcher::Scummvm => {
                return cx.spawn(async move |_| {
                    Ok(ImportOutcome::Launcher(LutrisSummary {
                        launcher: Some("ScummVM".into()),
                        ..Default::default()
                    }))
                });
            }
        };
        cx.spawn(async move |_| Ok(ImportOutcome::Launcher(task.await?)))
    }
}

/// The launchers with data on this computer (honouring user-configured custom
/// paths), in platform order. Reads the disk: call it off the UI thread.
pub fn detect_with(paths: &LauncherPaths) -> Vec<Launcher> {
    launchers_detect::probe_all(paths)
        .into_iter()
        .filter(|(_, probe)| probe.detected)
        .map(|(kind, _)| Launcher::from_kind(kind))
        .collect()
}

/// Find the launchers off the UI thread using the current `launcher_paths`.
pub fn detect_in_background(cx: &mut App) -> irori_ui::BackendTask<anyhow::Result<Vec<Launcher>>> {
    let paths = models(cx).settings.read(cx).app.launcher_paths.clone();
    let b = irori_ui::backend(cx);
    irori_ui::run(cx, async move {
        Ok(b.spawn_blocking(move || detect_with(&paths)).await?)
    })
}

/// Result of a completed import.
#[derive(Debug, Clone)]
pub enum ImportOutcome {
    Heroic(ImportSummary),
    Launcher(LutrisSummary),
}

/// Refresh the library and open the summary dialog for launchers that use it.
fn on_import_ok(outcome: &ImportOutcome, window: &mut gpui_kit::Window, cx: &mut App) {
    irori_ui::models::refresh_library(false, cx);
    if let ImportOutcome::Launcher(summary) = outcome {
        irori_ui_dialogs::lutris_summary::open_lutris_summary(summary.clone(), window, cx);
    }
}

/// Start `launcher` import on `this`'s `Imports` state and apply the outcome when done.
pub(crate) fn spawn_import<V: 'static>(
    imports: impl Fn(&mut V) -> &mut Imports + Copy + 'static,
    launcher: Launcher,
    this: &mut V,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::Context<V>,
) {
    if launcher == Launcher::Scummvm {
        spawn_scummvm_import(imports, this, window, cx);
        return;
    }
    let Some(task) = imports(this).start(launcher, cx) else {
        return;
    };
    cx.notify();
    cx.spawn_in(window, async move |this, cx| {
        let result = task.await;
        if let Err(e) = this.update_in(cx, |this, window, cx| {
            if let Ok(outcome) = &result {
                on_import_ok(outcome, window, cx);
            }
            imports(this).finish(launcher, result);
            cx.notify();
        }) {
            tracing::debug!("view dropped before launcher import finished: {e:#}");
        }
    })
    .detach();
}

/// Prompt the user for a custom launcher folder, identify the launcher off the
/// UI thread, save the path in settings, and add it to `imports`.
pub(crate) fn spawn_locate_launcher<V: 'static>(
    imports: impl Fn(&mut V) -> &mut Imports + Copy + 'static,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::Context<V>,
) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(t("manage.onboarding.launcher.locate_prompt")),
    });
    let b = backend(cx);
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = paths.await else {
            return;
        };
        let Some(folder) = paths.into_iter().next() else {
            return;
        };
        let identified = b
            .spawn_blocking(move || irori_extras::launchers_detect::identify_folder(&folder))
            .await
            .ok()
            .flatten();
        if let Err(e) = this.update_in(cx, |this, window, cx| match identified {
            Some((kind, resolved)) => {
                let id = kind.id();
                let resolved_str = resolved.to_string_lossy().into_owned();
                backend_op(cx, move |b| {
                    b.settings.update_app(|s| {
                        s.launcher_paths.set_for_id(id, Some(resolved_str.clone()));
                    });
                });
                imports(this).insert_detected(Launcher::from_kind(kind));
                notify_success(
                    t_args(
                        "manage.onboarding.launcher.located",
                        &[("launcher", kind.display_name())],
                    ),
                    window,
                    cx,
                );
                cx.notify();
            }
            None => notify_error(
                t("manage.onboarding.launcher.locate_not_found"),
                &anyhow::anyhow!(""),
                window,
                cx,
            ),
        }) {
            tracing::debug!("view dropped before launcher folder probe finished: {e:#}");
        }
    })
    .detach();
}

fn spawn_scummvm_import<V: 'static>(
    imports: impl Fn(&mut V) -> &mut Imports + Copy + 'static,
    this: &mut V,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::Context<V>,
) {
    if !imports(this).mark_running(Launcher::Scummvm) {
        return;
    }
    cx.notify();
    let custom = models(cx)
        .settings
        .read(cx)
        .app
        .launcher_paths
        .scummvm_path();
    let plan_task = irori_ui::run(cx, async move {
        irori_extras::scummvm_import::plan_async(custom).await
    });
    cx.spawn_in(window, async move |this, cx| {
        let result = plan_task.await;
        if let Err(e) = this.update_in(cx, |this, window, cx| match result {
            Ok(plan) => {
                let found = plan.games.len();
                let warnings = plan.warnings.clone();
                let view = cx.entity().downgrade();
                irori_ui::hooks::open_scummvm_import_dialog(
                    plan,
                    Box::new(move |report, _window, cx| {
                        if let Err(e) = view.update(cx, |this, cx| {
                            match report {
                                Some(rep) => {
                                    let summary = LutrisSummary {
                                        launcher: Some("ScummVM".into()),
                                        found,
                                        imported: rep.imported + rep.updated,
                                        matched: rep.unchanged,
                                        warnings: warnings.clone(),
                                        ..Default::default()
                                    };
                                    imports(this).finish(
                                        Launcher::Scummvm,
                                        Ok(ImportOutcome::Launcher(summary)),
                                    );
                                }
                                None => imports(this).reset_idle(Launcher::Scummvm),
                            }
                            cx.notify();
                        }) {
                            tracing::debug!(
                                "onboarding view dropped before ScummVM import closed: {e:#}"
                            );
                        }
                    }),
                    window,
                    cx,
                );
            }
            Err(e) => {
                imports(this).finish(Launcher::Scummvm, Err(e));
                cx.notify();
            }
        }) {
            tracing::debug!("onboarding view dropped before ScummVM plan completed: {e:#}");
        }
    })
    .detach();
}

/// Where one import stands.
#[derive(Debug, Clone, Default)]
pub enum ImportState {
    #[default]
    Idle,
    Running,
    Done(ImportOutcome),
    Failed(SharedString),
}

/// One import per launcher found, run from any screen that lists them.
#[derive(Debug, Clone, Default)]
pub struct Imports {
    pub entries: Vec<(Launcher, ImportState)>,
}

impl Imports {
    pub fn new(found: &[Launcher]) -> Self {
        Self {
            entries: found.iter().map(|l| (*l, ImportState::Idle)).collect(),
        }
    }

    /// Update the list of detected launchers while preserving any in-progress
    /// or completed import states.
    pub fn sync_detected(&mut self, found: &[Launcher]) {
        self.entries
            .retain(|(l, state)| found.contains(l) || !matches!(state, ImportState::Idle));
        for &launcher in found {
            self.insert_detected(launcher);
        }
    }

    /// Ensure `launcher` is present (e.g. after manual folder selection).
    pub fn insert_detected(&mut self, launcher: Launcher) {
        if !self.entries.iter().any(|(l, _)| *l == launcher) {
            self.entries.push((launcher, ImportState::Idle));
        }
    }

    #[cfg(test)]
    pub fn state(&self, launcher: Launcher) -> Option<&ImportState> {
        self.entries
            .iter()
            .find(|(l, _)| *l == launcher)
            .map(|(_, s)| s)
    }

    /// Mark `launcher` as importing and start it; `None` when it already
    /// runs or isn't listed.
    pub fn start(
        &mut self,
        launcher: Launcher,
        cx: &mut App,
    ) -> Option<Task<anyhow::Result<ImportOutcome>>> {
        let (_, state) = self.entries.iter_mut().find(|(l, _)| *l == launcher)?;
        if matches!(state, ImportState::Running) {
            return None;
        }
        *state = ImportState::Running;
        Some(launcher.import(cx))
    }

    /// Mark `launcher` as running without dispatching a direct hook task.
    pub fn mark_running(&mut self, launcher: Launcher) -> bool {
        let Some((_, state)) = self.entries.iter_mut().find(|(l, _)| *l == launcher) else {
            return false;
        };
        if matches!(state, ImportState::Running) {
            return false;
        }
        *state = ImportState::Running;
        true
    }

    /// Return `launcher` to idle (for example when an interactive picker is cancelled).
    pub fn reset_idle(&mut self, launcher: Launcher) {
        if let Some((_, state)) = self.entries.iter_mut().find(|(l, _)| *l == launcher) {
            *state = ImportState::Idle;
        }
    }

    /// Record how the import of `launcher` ended.
    pub fn finish(&mut self, launcher: Launcher, result: anyhow::Result<ImportOutcome>) {
        if let Some((_, state)) = self.entries.iter_mut().find(|(l, _)| *l == launcher) {
            *state = match result {
                Ok(outcome) => ImportState::Done(outcome),
                Err(e) => ImportState::Failed(format!("{e:#}").into()),
            };
        }
    }
}

/// Compact non-primary capsule for one launcher import (Getting started).
pub fn import_status_tonal(
    launcher: Launcher,
    state: &ImportState,
    run: impl Fn(&mut gpui_kit::Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let (id, name) = (launcher.id(), launcher.name());
    let c = UiColors::of(cx);
    match state {
        ImportState::Idle | ImportState::Running => {
            let label = match launcher {
                Launcher::Heroic => t("manage.onboarding.import.run"),
                _ => t_args("manage.onboarding.launcher.run", &[("launcher", name)]),
            };
            tonal_accent(
                Button::new(SharedString::from(format!("import-{id}")))
                    .debug_selector(move || format!("import-{id}"))
                    .small()
                    .rounded(PILL),
                c.secondary,
                cx,
            )
            .icon(IconName::Import)
            .label(label)
            .loading(matches!(state, ImportState::Running))
            .on_click(move |_, window, cx| run(window, cx))
            .into_any_element()
        }
        ImportState::Done(ImportOutcome::Heroic(summary)) => {
            let lines = import_summary_lines(summary);
            let text = if lines.is_empty() {
                t("manage.onboarding.import.nothing").to_string()
            } else {
                lines.join(" · ")
            };
            v_flex()
                .gap_1()
                .child(success_dot_pill(
                    t("manage.onboarding.import.done"),
                    c.secondary,
                    cx,
                ))
                .child(div().text_xs().text_color(c.muted).child(text))
                .into_any_element()
        }
        ImportState::Done(ImportOutcome::Launcher(summary)) => {
            let summary = summary.clone();
            v_flex()
                .gap_2()
                .child(
                    Alert::success(
                        SharedString::from(format!("import-{id}-done")),
                        irori_ui_dialogs::lutris_summary::summary_lines(&summary).join("\n"),
                    )
                    .title(t_args(
                        "manage.onboarding.launcher.done",
                        &[("launcher", name)],
                    )),
                )
                .child(
                    div().child(
                        outline_pill(
                            SharedString::from(format!("import-{id}-details")),
                            t("manage.onboarding.lutris.details"),
                        )
                        .on_click(move |_, window, cx| {
                            irori_ui_dialogs::lutris_summary::open_lutris_summary(
                                summary.clone(),
                                window,
                                cx,
                            )
                        }),
                    ),
                )
                .into_any_element()
        }
        ImportState::Failed(message) => {
            let title = match launcher {
                Launcher::Heroic => t("manage.onboarding.import.failed"),
                _ => t_args("manage.onboarding.launcher.failed", &[("launcher", name)]),
            };
            v_flex()
                .gap_2()
                .child(
                    Alert::error(
                        SharedString::from(format!("import-{id}-failed")),
                        message.clone(),
                    )
                    .title(title),
                )
                .child(
                    div().child(
                        outline_pill(
                            SharedString::from(format!("import-{id}-retry")),
                            t("manage.onboarding.import.retry"),
                        )
                        .on_click(move |_, window, cx| run(window, cx)),
                    ),
                )
                .into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_import_runs_once_at_a_time_and_keeps_its_result() {
        let mut imports = Imports::new(&[Launcher::Heroic, Launcher::Bottles, Launcher::Faugus]);
        assert!(matches!(
            imports.state(Launcher::Heroic),
            Some(ImportState::Idle)
        ));
        assert!(matches!(
            imports.state(Launcher::Bottles),
            Some(ImportState::Idle)
        ));
        assert!(imports.state(Launcher::Lutris).is_none());
        if let Some((_, s)) = imports
            .entries
            .iter_mut()
            .find(|(l, _)| *l == Launcher::Bottles)
        {
            *s = ImportState::Running;
        }
        imports.finish(
            Launcher::Bottles,
            Ok(ImportOutcome::Launcher(LutrisSummary {
                imported: 2,
                ..Default::default()
            })),
        );
        assert!(matches!(
            imports.state(Launcher::Bottles),
            Some(ImportState::Done(ImportOutcome::Launcher(s))) if s.imported == 2
        ));
        imports.finish(Launcher::Faugus, Err(anyhow::anyhow!("no games.json")));
        assert!(matches!(
            imports.state(Launcher::Faugus),
            Some(ImportState::Failed(m)) if m.contains("games.json")
        ));

        // Syncing newly detected launchers preserves completed states and adds new ones.
        imports.sync_detected(&[Launcher::Heroic, Launcher::Lutris, Launcher::Itch]);
        assert!(imports.state(Launcher::Lutris).is_some());
        assert!(matches!(
            imports.state(Launcher::Itch),
            Some(ImportState::Idle)
        ));
        assert!(matches!(
            imports.state(Launcher::Bottles),
            Some(ImportState::Done(_))
        ));
    }
}
