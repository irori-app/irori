//! "Add games": unified single-screen ROM folder and emulation setup.
//! Pick custom folders or tick auto-detected EmuDeck/RetroDECK/ROMs folders in
//! one click, override per-folder systems, install missing emulators, and configure
//! BIOS folders on the same screen without moving or modifying any game files.

use irori_services::screenscraper::RomMedia as _;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::SelectState;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, ExternalPaths,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div,
};
use irori_core::{GameId, Runner};
use irori_engines::bios::{DetectedBiosFolder, SystemBios, SystemState};
use irori_engines::{EngineRef, Host};
use irori_services::screenscraper::ScreenScraperStatus;
use irori_services::{EngineStatus, RomPlan, RomSource};
use irori_ui::components::{PillTone, SectionCard, inline_empty_state};
use irori_ui::i18n::{LanguageStamp, t, t_args};
use irori_ui::style::{caption, visible_size};
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use super::found::source_name;
use super::ops::{EngineOps, InstallTarget, core_key, engine_key, engine_ops, start_install};
use super::ui::{
    TitledDialog, bios_line, btn, can_install_choice, choice_name, close_btn, close_then_open,
    detected_bios_label, discrete_link, install_choice, label_xs, neutral_pill, open_titled_dialog,
    prompt_paths, scrollable_viewport, semantic_pill, spawn_ops_ticker, system_name,
};
use crate::common::{
    info_tip, muted_xs, notify_error, plain_tooltip, row_between, status_banner_card,
};

/// Open the unified single-screen ROM folders and emulation setup dialog.
pub fn open_emulation_setup(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let guide = cx.new(|cx| SetupGuide::new(window, cx));
    open_titled_dialog(
        TitledDialog {
            width_rem: 38.,
            icon: IconName::FolderPlus,
            tone: PillTone::Primary,
            title: t("manage.setup.title"),
            tip: Some(("setup-dialog-tip", t("manage.setup.files_stay"))),
        },
        Rc::new(move |_, _| guide.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

type FolderSelectEntry = (
    String,
    Entity<SelectState<Vec<folders::FolderSystemChoice>>>,
    Subscription,
);

struct SetupGuide {
    scanning: bool,
    statuses: Option<Vec<EngineStatus>>,
    bios: HashMap<String, SystemBios>,
    detected_bios: Vec<DetectedBiosFolder>,
    found: Option<RomPlan>,
    found_sources: Vec<RomSource>,
    excluded_found: HashSet<PathBuf>,
    ss_status: Option<ScreenScraperStatus>,
    recent_roms: Vec<GameId>,
    rom_folders: usize,
    folder_selects: BTreeMap<PathBuf, FolderSelectEntry>,
    language: LanguageStamp,
    ops: Entity<EngineOps>,
    _ticker: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl SetupGuide {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ops = engine_ops(cx);
        let m = models(cx).clone();
        let subscriptions = vec![
            cx.observe(&m.library, |_, _, cx| cx.notify()),
            cx.observe_in(&m.settings, window, |this, settings, window, cx| {
                let folders = settings.read(cx).app.rom_folders.len();
                if folders != this.rom_folders {
                    this.rom_folders = folders;
                    this.load(window, cx);
                }
                cx.notify();
            }),
            cx.observe_in(&ops, window, |this, _, window, cx| {
                this.load(window, cx);
                this.ensure_ticker(window, cx);
            }),
        ];
        let mut this = Self {
            scanning: false,
            statuses: None,
            bios: HashMap::new(),
            detected_bios: Vec::new(),
            found: None,
            found_sources: Vec::new(),
            excluded_found: HashSet::new(),
            ss_status: None,
            recent_roms: Vec::new(),
            rom_folders: m.settings.read(cx).app.rom_folders.len(),
            folder_selects: BTreeMap::new(),
            language: LanguageStamp::new(),
            ops,
            _ticker: None,
            _subscriptions: subscriptions,
        };
        this.load(window, cx);
        this
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let (statuses, bios, roms, detected_bios, ss_status) = futures::join!(
                b.engine_statuses(),
                b.bios_statuses(),
                b.rom_sources(),
                b.detected_bios_folders(),
                b.metadata.screenscraper_status(),
            );
            Ok((statuses, bios, roms.0, roms.1, detected_bios, ss_status))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((statuses, bios, sources, found, detected_bios, ss_status)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.apply_found_reload(sources, found);
                this.statuses = Some(statuses);
                this.bios = bios.into_iter().map(|b| (b.system.clone(), b)).collect();
                this.detected_bios = detected_bios;
                this.ss_status = Some(ss_status);
                cx.notify();
            });
        })
        .detach();
        self.ensure_ticker(window, cx);
    }

    pub(super) fn apply_found_reload(&mut self, sources: Vec<RomSource>, found: RomPlan) {
        let valid: HashSet<&PathBuf> = found.add.iter().map(|(_, p)| p).collect();
        self.excluded_found.retain(|p| valid.contains(p));
        self.found_sources = sources;
        self.found = Some(found);
    }

    pub(super) fn selected_found_paths(&self) -> Vec<PathBuf> {
        self.found
            .as_ref()
            .map(|plan| selected_paths_excluding(plan, &self.excluded_found))
            .unwrap_or_default()
    }

    pub(super) fn found_source_label(&self, path: &std::path::Path) -> Option<SharedString> {
        self.found_sources
            .iter()
            .find(|s| path.starts_with(&s.root))
            .map(|s| source_name(s.kind))
    }

    fn ensure_ticker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self._ticker.is_some() || self.ops.read(cx).running.is_empty() {
            return;
        }
        self._ticker = Some(spawn_ops_ticker(self.ops.clone(), window, cx, |this| {
            this._ticker = None;
        }));
    }

    fn counts(&self, cx: &App) -> BTreeMap<String, usize> {
        backend(cx).emulated_counts()
    }

    fn run_scan_op<T: Send + 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl std::future::Future<Output = anyhow::Result<T>> + Send + 'static,
    ) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        cx.notify();
        let task = irori_ui::run(cx, work);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.scanning = false;
                if let Err(e) = result {
                    notify_error(t("manage.emulators.folders.scan_failed"), &e, window, cx);
                }
                this.load(window, cx);
            }) {
                tracing::debug!("setup dialog closed before BIOS import: {err:#}");
            }
        })
        .detach();
    }

    fn emulated_ids(&self, cx: &App) -> Vec<GameId> {
        models(cx)
            .library
            .read(cx)
            .snapshot
            .games
            .iter()
            .filter(|g| g.runner() == Runner::Emulation)
            .map(|g| g.id())
            .collect()
    }

    fn download_media(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = if !self.recent_roms.is_empty() {
            self.recent_roms.clone()
        } else {
            self.emulated_ids(cx)
        };
        if ids.is_empty() {
            return;
        }
        let connected = self
            .ss_status
            .as_ref()
            .is_some_and(|s| s.configured && s.username.is_some());
        if connected {
            let b = backend(cx);
            let task = irori_ui::run(cx, async move {
                b.metadata
                    .screenscraper_start(ids, b.metadata.screenscraper_options())
                    .await
                    .map_err(anyhow::Error::from)
            });
            cx.spawn_in(window, async move |_, cx| {
                if let Err(e) = task.await {
                    cx.update(|window, cx| {
                        notify_error(t("manage.setup.media.download"), &e, window, cx);
                    })
                    .ok();
                }
            })
            .detach();
        } else {
            close_then_open(window, cx, move |w, cx| {
                irori_ui::hooks::open_scrape_dialog(ids.clone(), w, cx);
            });
        }
    }

    fn add_folders(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if paths.is_empty() || self.scanning {
            return;
        }
        let before: HashSet<GameId> = self.emulated_ids(cx).into_iter().collect();
        self.scanning = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.add_rom_folders(paths).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.scanning = false;
                match result {
                    Ok(()) => {
                        let added: Vec<GameId> = this
                            .emulated_ids(cx)
                            .into_iter()
                            .filter(|id| !before.contains(id))
                            .collect();
                        if !added.is_empty() {
                            if backend(cx).metadata.first_media_offer(&added) {
                                irori_ui::hooks::open_scrape_dialog(added.clone(), window, cx);
                            }
                            this.recent_roms = added;
                        }
                    }
                    Err(e) => {
                        notify_error(t("manage.emulators.folders.scan_failed"), &e, window, cx)
                    }
                }
                this.load(window, cx);
            });
        })
        .detach();
    }

    fn remove_folder(&mut self, folder: String, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        self.run_scan_op(
            window,
            cx,
            async move { b.remove_rom_folder(&folder).await },
        );
    }

    fn set_folder_system(
        &mut self,
        folder: PathBuf,
        system: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        self.run_scan_op(window, cx, async move {
            b.set_rom_folder_system(folder, system).await
        });
    }

    fn pick_rom_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        prompt_paths(
            false,
            true,
            true,
            t("manage.emulators.folders.add"),
            window,
            cx,
            |this, paths, window, cx| this.add_folders(paths, window, cx),
        );
    }

    fn apply_detected_bios(
        &mut self,
        detected: DetectedBiosFolder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let path = detected.path;
        let single_sys = (detected.systems.len() == 1)
            .then(|| detected.systems.into_iter().next())
            .flatten();
        self.run_scan_op(window, cx, async move {
            match single_sys {
                Some(sys_id) => b.set_system_bios_folder(sys_id, path).await,
                None => b.set_bios_folder(path).await,
            }
        });
    }

    /// The recommended emulator of each detected system.
    fn choices(&self, cx: &App) -> Vec<(String, usize, Option<EngineRef>, bool)> {
        let Some(statuses) = &self.statuses else {
            return Vec::new();
        };
        let b = backend(cx);
        self.counts(cx)
            .into_iter()
            .map(|(system, count)| {
                let choice = b.system_engine(&system, statuses);
                let ready = choice.as_ref().is_some_and(|c| {
                    statuses
                        .iter()
                        .any(|s| s.manifest.id == c.engine && s.plays(c))
                });
                (system, count, choice, ready)
            })
            .collect()
    }

    fn import_bios_files_for_system(
        &mut self,
        system_id: String,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() || self.scanning {
            return;
        }
        let b = backend(cx);
        self.scanning = true;
        cx.notify();
        let task = irori_ui::run(cx, async move {
            if paths.len() == 1
                && let Some(only) = paths.first()
                && only.is_dir()
            {
                b.set_system_bios_folder(system_id, only.clone()).await
            } else {
                b.import_system_bios_files(system_id, paths).await
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.scanning = false;
                if let Err(e) = result {
                    notify_error(t("manage.emulators.folders.scan_failed"), &e, window, cx);
                }
                this.load(window, cx);
            }) {
                tracing::debug!("setup dialog closed before BIOS import: {err:#}");
            }
        })
        .detach();
    }

    fn pick_bios_files_for_system(
        &mut self,
        system_id: String,
        system_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t_args(
                "manage.emulators.bios.choose_file_for_system",
                &[("system", &system_name)],
            )),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.import_bios_files_for_system(system_id, paths, window, cx);
            }) {
                tracing::debug!("setup dialog closed before BIOS pick: {err:#}");
            }
        })
        .detach();
    }

    /// 1-click "Set up all": adds checked detected ROM folders, applies any
    /// detected BIOS folder, and starts installing all missing emulators/cores.
    fn set_up_all(
        &mut self,
        rom_paths: Vec<PathBuf>,
        detected_bios: Option<DetectedBiosFolder>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.scanning {
            return;
        }
        let b = backend(cx);
        self.scanning = true;
        cx.notify();
        let task = irori_ui::run(cx, async move {
            if !rom_paths.is_empty() {
                b.add_rom_folders(rom_paths).await?;
            }
            if let Some(det) = detected_bios {
                let single_sys = (det.systems.len() == 1)
                    .then(|| det.systems.into_iter().next())
                    .flatten();
                match single_sys {
                    Some(sys_id) => {
                        b.set_system_bios_folder(sys_id, det.path).await?;
                    }
                    None => {
                        b.set_bios_folder(det.path).await?;
                    }
                }
            }
            let statuses = b.engine_statuses().await;
            let bios = b.bios_statuses().await;
            Ok((statuses, bios))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.scanning = false;
                match result {
                    Ok((statuses, bios)) => {
                        this.statuses = Some(statuses);
                        this.bios = bios.into_iter().map(|b| (b.system.clone(), b)).collect();
                        this.install_missing(window, cx);
                        this.load(window, cx);
                    }
                    Err(e) => {
                        notify_error(t("manage.emulators.folders.scan_failed"), &e, window, cx);
                        this.load(window, cx);
                    }
                }
            }) {
                tracing::debug!("setup dialog closed before set_up_all finished: {err:#}");
            }
        })
        .detach();
    }

    fn install_missing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(statuses) = self.statuses.clone() else {
            return;
        };
        let mut engines = Vec::new();
        let mut cores = Vec::new();
        for (_, _, choice, ready) in self.choices(cx) {
            let Some(c) = choice.filter(|_| !ready) else {
                continue;
            };
            let installed = statuses
                .iter()
                .any(|s| s.manifest.id == c.engine && s.is_installed());
            if !installed && !engines.contains(&c.engine) {
                engines.push(c.engine.clone());
            }
            if let Some(core) = c.core
                && !cores.contains(&core)
            {
                cores.push(core);
            }
        }
        for id in engines {
            start_install(super::ui::install_engine_target(id), cx);
        }
        for id in cores {
            start_install(InstallTarget::Core { id }, cx);
        }
        self.ensure_ticker(window, cx);
        cx.notify();
    }

    fn choice_progress(&self, choice: Option<&EngineRef>, cx: &App) -> Option<Option<f32>> {
        let choice = choice?;
        let running = &self.ops.read(cx).running;
        if let Some(op) = running.get(&engine_key(&choice.engine)) {
            return Some(op.snapshot().progress.and_then(|p| p.percent));
        }
        choice
            .core
            .as_deref()
            .and_then(|core| running.get(&core_key(core)))
            .map(|op| op.snapshot().progress.and_then(|p| p.percent))
    }
}

/// Deduplicated folders from a [`RomPlan`] minus any paths unchecked by the user.
fn selected_paths_excluding(plan: &RomPlan, excluded: &HashSet<PathBuf>) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for (_, path) in &plan.add {
        if !excluded.contains(path) && !paths.contains(path) {
            paths.push(path.clone());
        }
    }
    paths
}

#[cfg(test)]
fn found_paths(plan: &RomPlan) -> Vec<PathBuf> {
    selected_paths_excluding(plan, &HashSet::new())
}

mod folders;
mod media;
mod render;
#[cfg(test)]
mod tests;
