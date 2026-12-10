//! "Add games": a single-screen, 1-click setup for console and retro games.
//! Pick a folder (or add the folders Irori detected on this PC in one click),
//! see the games and recommended emulators live on the same screen, optionally
//! point at a BIOS folder when needed, and install missing emulators or jump
//! straight to the Library.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::SelectState;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _,
    Subscription, Task, Window, div,
};
use irori_engines::bios::{DetectedBiosFolder, SystemBios, SystemState};
use irori_engines::{EngineRef, Host, systems};
use irori_services::{EngineStatus, RomPlan};
use irori_ui::i18n::{LanguageStamp, t, t_args};
use irori_ui::style::visible_size;
use irori_ui::{backend, models};

use super::ops::{EngineOps, core_key, engine_key, engine_ops};
use super::{
    InstallTarget, bios_line, can_install_engine, choice_name, install_choice, start_install,
};
use crate::common::{PILL, info_tip, notify_error};

const TICK: Duration = Duration::from_millis(300);

/// Open the single-screen emulation setup dialog.
pub fn open_emulation_setup(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let guide = cx.new(|cx| SetupGuide::new(window, cx));
    let rem = window.rem_size();
    let width = (rem * 36.).min((visible_size(window).width - rem * 4.).max(rem * 20.));
    window.open_dialog(cx, move |d, _, _| {
        d.title(t("manage.setup.title"))
            .width(width)
            .child(guide.clone())
    });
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
    /// Usual ROM folders found on this computer and not yet added.
    found: Option<RomPlan>,
    /// How many ROM folders settings currently name, to notice changes.
    rom_folders: usize,
    /// Per-folder system override Select widgets, keyed by expanded path.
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
            let (statuses, bios, roms, detected_bios) = futures::join!(
                b.engine_statuses(),
                b.bios_statuses(),
                b.rom_sources(),
                b.detected_bios_folders(),
            );
            Ok((statuses, bios, roms.1, detected_bios))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((statuses, bios, found, detected_bios)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.found = Some(found);
                this.statuses = Some(statuses);
                this.bios = bios.into_iter().map(|b| (b.system.clone(), b)).collect();
                this.detected_bios = detected_bios;
                cx.notify();
            });
        })
        .detach();
        self.ensure_ticker(window, cx);
    }

    fn ensure_ticker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self._ticker.is_some() || self.ops.read(cx).running.is_empty() {
            return;
        }
        self._ticker = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let Ok(busy) = this.update(cx, |this, cx| {
                    cx.notify();
                    !this.ops.read(cx).running.is_empty()
                }) else {
                    return;
                };
                if !busy {
                    let _ = this.update(cx, |this, _| this._ticker = None);
                    return;
                }
            }
        }));
    }

    fn counts(&self, cx: &App) -> BTreeMap<String, usize> {
        backend(cx).emulated_counts()
    }

    fn add_folders(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if paths.is_empty() || self.scanning {
            return;
        }
        let b = backend(cx);
        self.scanning = true;
        cx.notify();
        let task = irori_ui::run(cx, async move { b.add_rom_folders(paths).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.scanning = false;
                if let Err(e) = result {
                    notify_error(t("manage.emulators.folders.scan_failed"), &e, window, cx);
                }
                this.load(window, cx);
            });
        })
        .detach();
    }

    fn remove_folder(&mut self, folder: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.scanning {
            return;
        }
        let b = backend(cx);
        self.scanning = true;
        cx.notify();
        let task = irori_ui::run(cx, async move { b.remove_rom_folder(&folder).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.scanning = false;
                if let Err(e) = result {
                    notify_error(t("manage.emulators.folders.scan_failed"), &e, window, cx);
                }
                this.load(window, cx);
            });
        })
        .detach();
    }

    fn set_folder_system(
        &mut self,
        folder: PathBuf,
        system: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.scanning {
            return;
        }
        let b = backend(cx);
        self.scanning = true;
        cx.notify();
        let task = irori_ui::run(
            cx,
            async move { b.set_rom_folder_system(folder, system).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.scanning = false;
                if let Err(e) = result {
                    notify_error(t("manage.emulators.folders.scan_failed"), &e, window, cx);
                }
                this.load(window, cx);
            });
        })
        .detach();
    }

    fn pick_rom_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some(t("manage.emulators.folders.add")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.add_folders(paths, window, cx);
            });
        })
        .detach();
    }

    fn pick_system_bios(
        &mut self,
        system_id: String,
        system_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t_args(
                "manage.emulators.bios.choose_for_system",
                &[("system", &system_name)],
            )),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let b = backend(cx);
                this.scanning = true;
                cx.notify();
                let id = system_id.clone();
                let task =
                    irori_ui::run(cx, async move { b.set_system_bios_folder(id, path).await });
                cx.spawn_in(window, async move |this, cx| {
                    let result = task.await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.scanning = false;
                        if let Err(e) = result {
                            notify_error(t("manage.emulators.folders.scan_failed"), &e, window, cx);
                        }
                        this.load(window, cx);
                    });
                })
                .detach();
            });
        })
        .detach();
    }

    fn pick_system_bios_files(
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
            if paths.is_empty() {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                let b = backend(cx);
                this.scanning = true;
                cx.notify();
                let id = system_id.clone();
                let task = irori_ui::run(
                    cx,
                    async move { b.import_system_bios_files(id, paths).await },
                );
                cx.spawn_in(window, async move |this, cx| {
                    let result = task.await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.scanning = false;
                        if let Err(e) = result {
                            notify_error(t("manage.emulators.folders.scan_failed"), &e, window, cx);
                        }
                        this.load(window, cx);
                    });
                })
                .detach();
            });
        })
        .detach();
    }

    fn apply_detected_bios(
        &mut self,
        detected: DetectedBiosFolder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.scanning {
            return;
        }
        let b = backend(cx);
        self.scanning = true;
        cx.notify();
        let path = detected.path;
        let single_sys = (detected.systems.len() == 1)
            .then(|| detected.systems.into_iter().next())
            .flatten();
        let task = irori_ui::run(cx, async move {
            match single_sys {
                Some(sys_id) => b.set_system_bios_folder(sys_id, path).await,
                None => b.set_bios_folder(path).await,
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.scanning = false;
                if let Err(e) = result {
                    notify_error(t("manage.emulators.folders.scan_failed"), &e, window, cx);
                }
                this.load(window, cx);
            });
        })
        .detach();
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
            start_install(
                InstallTarget::Engine {
                    id,
                    release: None,
                    make_default: true,
                },
                cx,
            );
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
        if let Some(core) = choice.core.as_deref()
            && let Some(op) = running.get(&core_key(core))
        {
            return Some(op.snapshot().progress.and_then(|p| p.percent));
        }
        None
    }
}

/// Deduplicated folders from a [`RomPlan`] ready for 1-click adding.
fn found_paths(plan: &RomPlan) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for (_, path) in &plan.add {
        if !paths.contains(path) {
            paths.push(path.clone());
        }
    }
    paths
}

mod folders;
mod render;
#[cfg(test)]
mod tests;
