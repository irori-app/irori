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
use irori_ui::i18n::{t, t_args};
use irori_ui::style::visible_size;
use irori_ui::{backend, models};

use super::ops::{EngineOps, core_key, engine_key, engine_ops};
use super::{
    InstallTarget, bios_line, can_install_engine, choice_name, install_choice, start_install,
};
use crate::common::notify_error;

const TICK: Duration = Duration::from_millis(300);

/// Open the single-screen emulation setup dialog.
pub fn open_emulation_setup(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let guide = cx.new(|cx| SetupGuide::new(window, cx));
    let rem = window.rem_size();
    let width = (rem * 38.).min((visible_size(window).width - rem * 3.).max(rem * 20.));
    window.open_dialog(cx, move |d, _, _| {
        d.title(t("manage.setup.title"))
            .width(width)
            .child(guide.clone())
    });
}

struct SetupGuide {
    scanning: bool,
    statuses: Option<Vec<EngineStatus>>,
    bios: HashMap<String, SystemBios>,
    detected_bios: Vec<DetectedBiosFolder>,
    /// Usual ROM folders found on this computer and not yet added.
    found: Option<RomPlan>,
    /// How many ROM folders settings currently name, to notice changes.
    rom_folders: usize,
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

impl Render for SetupGuide {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let border = theme.border;
        let radius = theme.radius;
        let bg = theme.background;
        let warning = theme.warning;
        let success = theme.success;
        let info = theme.info;

        let app = models(cx).settings.read(cx).app.clone();
        let folders = app.rom_folders.clone();
        let counts = self.counts(cx);
        let games: usize = counts.values().sum();
        let choices = self.choices(cx);
        let missing_count = choices
            .iter()
            .filter(|(_, _, c, ready)| c.is_some() && !*ready)
            .count();
        let any_installing = !self.ops.read(cx).running.is_empty();
        let found_add: Vec<PathBuf> = self.found.as_ref().map(found_paths).unwrap_or_default();
        let found_systems = self.found.as_ref().map_or(0, |f| f.add.len());
        let host = Host::current();
        let has_fp = irori_engines::flatpak::is_available();

        let bios_rows: Vec<AnyElement> = counts
            .keys()
            .filter_map(|system| {
                let status = self.bios.get(system)?;
                let (warn, text) = bios_line(status)?;
                let name = systems::get(system).map_or(system.clone(), |s| s.name.clone());
                let saved = app
                    .system_bios_folders
                    .get(system)
                    .filter(|s| !s.trim().is_empty())
                    .cloned()
                    .or_else(|| {
                        (!app.bios_folder.trim().is_empty()).then(|| app.bios_folder.clone())
                    });
                let open_dir = saved.as_deref().map(PathBuf::from);
                let is_ready = status.state == SystemState::Ready;
                let file_sys_id = system.clone();
                let file_sys_name = name.clone();
                let sys_id = system.clone();
                let sys_name = name.clone();
                let subtitle: SharedString = if is_ready {
                    saved
                        .map(SharedString::from)
                        .unwrap_or_else(|| t("manage.emulators.bios.ready"))
                } else if saved.is_none() {
                    format!("{text} · {}", t("manage.emulators.bios.not_chosen")).into()
                } else {
                    text
                };
                Some(
                    h_flex()
                        .id(ElementId::Name(format!("setup-bios-{system}").into()))
                        .gap_2()
                        .py_1p5()
                        .px_2p5()
                        .items_center()
                        .justify_between()
                        .border_b_1()
                        .border_color(border.opacity(0.6))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    h_flex()
                                        .gap_1p5()
                                        .items_center()
                                        .child(div().text_xs().font_semibold().child(name))
                                        .when(is_ready, |r| {
                                            r.child(
                                                Tag::success()
                                                    .xsmall()
                                                    .child(t("manage.emulators.bios.ready")),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(if warn { warning } else { muted })
                                        .truncate()
                                        .child(subtitle),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .gap_1()
                                .items_center()
                                .when_some(open_dir, |r, dir| {
                                    r.child(
                                        Button::new(ElementId::Name(
                                            format!("setup-bios-open-{system}").into(),
                                        ))
                                        .ghost()
                                        .xsmall()
                                        .compact()
                                        .icon(IconName::ExternalLink)
                                        .tooltip(t("manage.emulators.bios.open_folder"))
                                        .on_click(move |_, _, cx| cx.reveal_path(&dir)),
                                    )
                                })
                                .child(
                                    Button::new(ElementId::Name(
                                        format!("setup-bios-file-{system}").into(),
                                    ))
                                    .outline()
                                    .xsmall()
                                    .icon(IconName::File)
                                    .label(t("manage.emulators.bios.add_file"))
                                    .disabled(self.scanning)
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.pick_system_bios_files(
                                                file_sys_id.clone(),
                                                file_sys_name.clone(),
                                                window,
                                                cx,
                                            )
                                        },
                                    )),
                                )
                                .child(
                                    Button::new(ElementId::Name(
                                        format!("setup-bios-pick-{system}").into(),
                                    ))
                                    .outline()
                                    .xsmall()
                                    .icon(IconName::FolderOpen)
                                    .label(if is_ready {
                                        t("manage.emulators.bios.change_folder")
                                    } else {
                                        t("manage.emulators.bios.folder_short")
                                    })
                                    .disabled(self.scanning)
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.pick_system_bios(
                                                sys_id.clone(),
                                                sys_name.clone(),
                                                window,
                                                cx,
                                            )
                                        },
                                    )),
                                ),
                        )
                        .into_any_element(),
                )
            })
            .collect();

        let rem = window.rem_size();
        let max_body_h = (visible_size(window).height - rem * 15.).max(rem * 12.);

        let emulators_section = (!choices.is_empty()).then(|| {
            let rows: Vec<AnyElement> = choices
                .iter()
                .map(|(system, count, choice, ready)| {
                    let name = systems::get(system).map_or(system.clone(), |s| s.name.clone());
                    let progress = self.choice_progress(choice.as_ref(), cx);
                    let row_install: Option<(EngineRef, bool)> = (!*ready && progress.is_none())
                        .then(|| {
                            let c = choice.as_ref()?;
                            let st = self
                                .statuses
                                .as_ref()?
                                .iter()
                                .find(|s| s.manifest.id == c.engine)?;
                            let can_dl = can_install_engine(&st.manifest, host, has_fp)
                                || (c.core.is_some() && st.is_installed());
                            can_dl.then(|| (c.clone(), st.is_installed()))
                        })
                        .flatten();
                    let state: AnyElement = if let Some(pct) = progress {
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(Spinner::new().xsmall())
                            .when_some(pct, |r, p| {
                                r.child(div().text_xs().text_color(muted).child(t_args(
                                    "manage.emulators.progress.percent",
                                    &[("percent", &format!("{p:.0}"))],
                                )))
                            })
                            .into_any_element()
                    } else if *ready {
                        Tag::success()
                            .xsmall()
                            .child(t("manage.emulators.system.ready"))
                            .into_any_element()
                    } else if let Some((c, eng_inst)) = row_install {
                        Button::new(ElementId::Name(format!("setup-install-{system}").into()))
                            .outline()
                            .xsmall()
                            .icon(IconName::Download)
                            .label(t("manage.emulators.install"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                install_choice(&c, eng_inst, cx);
                                this.ensure_ticker(window, cx);
                            }))
                            .into_any_element()
                    } else {
                        Tag::secondary()
                            .xsmall()
                            .child(t("manage.setup.emulators.to_install"))
                            .into_any_element()
                    };
                    let engine = choice.as_ref().map(choice_name).unwrap_or_default();
                    let meta = if *count == 1 {
                        t_args("manage.setup.emulators.row_one", &[("engine", &engine)])
                    } else {
                        t_args(
                            "manage.setup.emulators.row_other",
                            &[("count", &count.to_string()), ("engine", &engine)],
                        )
                    };
                    h_flex()
                        .id(ElementId::Name(format!("setup-{system}").into()))
                        .gap_3()
                        .py_1p5()
                        .px_2p5()
                        .border_b_1()
                        .border_color(border.opacity(0.6))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(div().text_sm().font_medium().truncate().child(name))
                                .child(div().text_xs().text_color(muted).truncate().child(meta)),
                        )
                        .child(state)
                        .into_any_element()
                })
                .collect();
            v_flex()
                .gap_2()
                .pt_2()
                .border_t_1()
                .border_color(border)
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child(t("manage.setup.emulators.heading")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t("manage.setup.emulators.intro")),
                )
                .child(
                    v_flex()
                        .rounded(radius)
                        .border_1()
                        .border_color(border)
                        .bg(bg)
                        .overflow_hidden()
                        .children(rows),
                )
        });

        let matching_detected_bios: Option<DetectedBiosFolder> = self
            .detected_bios
            .iter()
            .find(|det| {
                counts.keys().any(|sys_id| {
                    det.systems.contains(sys_id)
                        && self
                            .bios
                            .get(sys_id)
                            .is_some_and(|b| b.state != SystemState::Ready)
                })
            })
            .cloned();

        let bios_section = (!bios_rows.is_empty()).then(|| {
            v_flex()
                .gap_2()
                .pt_2()
                .border_t_1()
                .border_color(border)
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child(t("manage.emulators.bios.dialog_title")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t("manage.emulators.bios.description")),
                )
                .when_some(matching_detected_bios, |col, det| {
                    let sys_names: Vec<String> = det
                        .systems
                        .iter()
                        .take(3)
                        .map(|id| {
                            systems::get(id)
                                .map(|s| s.short.clone())
                                .unwrap_or_else(|| id.clone())
                        })
                        .collect();
                    let label = t_args(
                        "manage.emulators.bios.detected_found",
                        &[("source", &det.label), ("systems", &sys_names.join(", "))],
                    );
                    col.child(
                        h_flex()
                            .gap_2()
                            .px_2p5()
                            .py_2()
                            .rounded(radius)
                            .bg(info.opacity(0.1))
                            .border_1()
                            .border_color(info.opacity(0.35))
                            .items_center()
                            .child(Icon::new(IconName::FolderSearch).small().text_color(info))
                            .child(div().flex_1().min_w_0().text_xs().truncate().child(label))
                            .child(
                                Button::new("setup-use-detected-bios")
                                    .primary()
                                    .xsmall()
                                    .label(t("manage.emulators.bios.use_detected"))
                                    .disabled(self.scanning)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.apply_detected_bios(det.clone(), window, cx)
                                    })),
                            ),
                    )
                })
                .child(
                    v_flex()
                        .rounded(radius)
                        .border_1()
                        .border_color(border)
                        .bg(bg)
                        .overflow_hidden()
                        .children(bios_rows),
                )
        });

        let add_folder_primary = games == 0 && found_add.is_empty();

        v_flex()
            .id("emulation-setup-dialog")
            .debug_selector(|| "emulation-setup-dialog".into())
            .gap_3p5()
            .child(
                v_flex()
                    .id("emulation-setup-scroll")
                    .max_h(max_body_h)
                    .overflow_y_scrollbar()
                    .gap_3()
                    .child(div().text_sm().child(t("manage.setup.folders.intro")))
                    .when(!found_add.is_empty(), |d| {
                        let paths = found_add.clone();
                        d.child(
                            h_flex()
                                .gap_3()
                                .p_3()
                                .rounded(radius)
                                .bg(info.opacity(0.1))
                                .border_1()
                                .border_color(info.opacity(0.35))
                                .items_center()
                                .child(Icon::new(IconName::FolderSearch).small().text_color(info))
                                .child(div().flex_1().min_w_0().text_xs().child(
                                    if found_systems == 1 {
                                        t("manage.rom_sources.found_one")
                                    } else {
                                        t_args(
                                            "manage.rom_sources.found_other",
                                            &[("count", &found_systems.to_string())],
                                        )
                                    },
                                ))
                                .child(
                                    Button::new("setup-add-found")
                                        .debug_selector(|| "setup-add-found".into())
                                        .small()
                                        .primary()
                                        .label(t("manage.setup.folders.add_found"))
                                        .disabled(self.scanning)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.add_folders(paths.clone(), window, cx);
                                        })),
                                ),
                        )
                    })
                    .when(!folders.is_empty(), |d| {
                        d.child(v_flex().gap_1p5().children(folders.iter().enumerate().map(
                            |(ix, folder)| {
                                let remove_path = folder.clone();
                                h_flex()
                                    .gap_2()
                                    .px_2p5()
                                    .py_1p5()
                                    .rounded(radius)
                                    .bg(bg)
                                    .border_1()
                                    .border_color(border)
                                    .items_center()
                                    .child(Icon::new(IconName::Folder).small().text_color(muted))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_xs()
                                            .truncate()
                                            .child(folder.clone()),
                                    )
                                    .child(
                                        Button::new(ElementId::Name(
                                            format!("setup-remove-folder-{ix}").into(),
                                        ))
                                        .xsmall()
                                        .ghost()
                                        .icon(IconName::X)
                                        .tooltip(t("manage.setup.folders.remove"))
                                        .disabled(self.scanning)
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.remove_folder(remove_path.clone(), window, cx);
                                            }),
                                        ),
                                    )
                            },
                        )))
                    })
                    .child(
                        h_flex()
                            .gap_2p5()
                            .items_center()
                            .flex_wrap()
                            .child(
                                Button::new("setup-add-folder")
                                    .debug_selector(|| "setup-add-folder".into())
                                    .small()
                                    .map(|b| {
                                        if add_folder_primary {
                                            b.primary()
                                        } else {
                                            b.outline()
                                        }
                                    })
                                    .icon(IconName::FolderPlus)
                                    .label(t("manage.emulators.folders.add"))
                                    .disabled(self.scanning)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.pick_rom_folders(window, cx)
                                    })),
                            )
                            .when(self.scanning || !folders.is_empty(), |row| {
                                row.child(
                                    h_flex()
                                        .gap_1p5()
                                        .items_center()
                                        .text_xs()
                                        .text_color(if games > 0 && !self.scanning {
                                            success
                                        } else {
                                            muted
                                        })
                                        .when(self.scanning, |d| d.child(Spinner::new().xsmall()))
                                        .child(if self.scanning {
                                            t("manage.emulators.folders.scanning")
                                        } else if games == 0 {
                                            t("manage.emulators.folders.none_found")
                                        } else if games == 1 {
                                            t("manage.emulators.folders.found_one")
                                        } else {
                                            t_args(
                                                "manage.emulators.folders.found",
                                                &[
                                                    ("games", &games.to_string()),
                                                    ("systems", &counts.len().to_string()),
                                                ],
                                            )
                                        }),
                                )
                            }),
                    )
                    .children(emulators_section)
                    .children(bios_section),
            )
            .child(
                h_flex()
                    .pt_2()
                    .border_t_1()
                    .border_color(border)
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("manage.setup.files_stay")),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                Button::new("setup-close")
                                    .ghost()
                                    .label(t("manage.emulators.close"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .when(games > 0 && missing_count > 0 && !any_installing, |d| {
                                d.child(
                                    Button::new("setup-install-all")
                                        .debug_selector(|| "setup-install-all".into())
                                        .primary()
                                        .icon(IconName::Download)
                                        .label(if missing_count == 1 {
                                            t("manage.setup.emulators.install_one")
                                        } else {
                                            t_args(
                                                "manage.setup.emulators.install_other",
                                                &[("count", &missing_count.to_string())],
                                            )
                                        })
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.install_missing(window, cx)
                                        })),
                                )
                            })
                            .when(games > 0 && (missing_count == 0 || any_installing), |d| {
                                d.child(
                                    Button::new("setup-play")
                                        .debug_selector(|| "setup-play".into())
                                        .primary()
                                        .icon(IconName::Play)
                                        .label(t("manage.setup.done.open_library"))
                                        .on_click(|_, window, cx| {
                                            window.close_dialog(cx);
                                            irori_ui::hooks::open_emulated_library(None, cx);
                                        }),
                                )
                            }),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn found_paths_deduplicates_detected_folders() {
        let plan = RomPlan {
            add: vec![
                ("n64".into(), PathBuf::from("/roms/n64")),
                ("n64".into(), PathBuf::from("/roms/n64")),
                ("ps2".into(), PathBuf::from("/roms/ps2")),
            ],
            already: 0,
            unplayable: Vec::new(),
        };
        assert_eq!(
            found_paths(&plan),
            vec![PathBuf::from("/roms/n64"), PathBuf::from("/roms/ps2")]
        );
    }
}
