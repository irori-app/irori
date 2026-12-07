//! ReShade for one game, in the game's dedicated ReShade section: install
//! (asking first when the game has anticheat, and before taking over a ReShade
//! installed by hand), turn on or off, update, remove, and configure
//! `ReShade.ini` hotkeys, presets, Performance Mode, and overlay options.
//! Removing ReShade removes the RenoDX mod it loads too, so the RenoDX panel
//! is told.
//!
//! Steam starts its games itself, so a Steam game under Proton loads
//! ReShade only when Steam's launch options set `WINEDLLOVERRIDES`. After
//! each change the panel brings that line in step when Steam is closed, and
//! otherwise offers to, asking before it closes Steam.

mod key_capture;
mod render;

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, PathPromptOptions, SharedString, Subscription,
    Window,
};
use irori_core::GameId;
use irori_core::process::CancellationToken;
use irori_reshade::{GraphicsMod, Manifest, ReshadeConfigPatch, ReshadeError, ReshadeKey, Step};
use irori_services::{ReshadeStatus, reshade_needs_steam_overrides, supports_reshade};
use irori_steam::{LaunchOptionsState, SteamRunning, SteamStore};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use self::key_capture::{ReshadeKeyCapture, ReshadeKeyCaptured};
use crate::form::ChoiceItem;
use crate::graphics_mods::{
    self, GraphicsModsChanged, Report, progress_channel, removed_notification,
};

pub(super) enum Load {
    Idle,
    Loading,
    Ready(Box<ReshadeStatus>),
    Failed(SharedString),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Busy {
    Installing,
    Toggling,
    Removing,
}

/// The ReShade panel of one game.
pub(crate) struct ReshadePanel {
    id: GameId,
    pub(super) load: Load,
    pub(super) busy: Option<Busy>,
    pub(super) saving_config: bool,
    pub(super) step: Option<Step>,
    pub(super) percent: Option<f32>,
    pub(super) cancel: Option<CancellationToken>,
    /// A Steam game under Proton: Steam's launch options, once read.
    pub(super) steam: Option<SteamLine>,
    overlay_key: Entity<ReshadeKeyCapture>,
    effects_key: Entity<ReshadeKeyCapture>,
    preset_select: Entity<SelectState<Vec<ChoiceItem>>>,
    syncing_controls: bool,
    #[cfg(test)]
    force_applies: bool,
    _subscriptions: Vec<Subscription>,
}

/// Steam's launch options of a game whose ReShade needs them.
pub(super) struct SteamLine {
    store: Arc<SteamStore>,
    pub(super) state: Option<LaunchOptionsState>,
    /// The DLLs a ReShade that was removed had Steam load, to take out.
    removed: Vec<String>,
    /// Bring the line in step on the next read when Steam is closed.
    follow: bool,
    pub(super) saving: bool,
}

/// The launch line ReShade's install wants: its DLLs loaded from the game
/// folder while it is on and complete, nothing about them otherwise (or
/// about those of a ReShade just removed). `None` when the line is right.
pub(super) fn wanted_line(
    current: Option<&str>,
    manifest: Option<&Manifest>,
    removed: &[String],
) -> Option<Option<String>> {
    let line = current.unwrap_or_default();
    let on = manifest.is_some_and(|m| m.enabled && m.complete);
    let ours: Vec<&str> = manifest
        .map(|m| m.overrides.iter().map(String::as_str).collect())
        .unwrap_or_default();
    let unset: Vec<&str> = ours
        .iter()
        .copied()
        .chain(removed.iter().map(String::as_str))
        .collect();
    let set: &[&str] = if on { &ours } else { &[] };
    let next = irori_steam::with_dll_overrides(line, set, &unset);
    (next != line.trim()).then(|| (!next.is_empty()).then_some(next))
}

fn error_text(e: &anyhow::Error) -> SharedString {
    graphics_mods::error_text(e, GraphicsMod::Reshade)
}

impl EventEmitter<GraphicsModsChanged> for ReshadePanel {}

impl ReshadePanel {
    pub(crate) fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let steam = backend(cx)
            .game(&id)
            .filter(|g| reshade_needs_steam_overrides(g))
            .and_then(|_| crate::stores::steam(cx))
            .map(|store| SteamLine {
                store,
                state: None,
                removed: Vec::new(),
                follow: false,
                saving: false,
            });
        let overlay_key = cx.new(|cx| {
            ReshadeKeyCapture::new("reshade-overlay-key", None, Some(ReshadeKey::HOME), cx)
        });
        let effects_key =
            cx.new(|cx| ReshadeKeyCapture::new("reshade-effects-key", None, None, cx));
        let preset_select = cx.new(|cx| {
            SelectState::new(Vec::<ChoiceItem>::new(), None, window, cx).searchable(true)
        });
        let subs = vec![
            cx.subscribe_in(
                &overlay_key,
                window,
                |this, _, event: &ReshadeKeyCaptured, window, cx| {
                    this.update_config(
                        ReshadeConfigPatch {
                            overlay_key: Some(event.0),
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                },
            ),
            cx.subscribe_in(
                &effects_key,
                window,
                |this, _, event: &ReshadeKeyCaptured, window, cx| {
                    this.update_config(
                        ReshadeConfigPatch {
                            effects_key: Some(event.0),
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                },
            ),
            cx.subscribe_in(
                &preset_select,
                window,
                |this, _, event: &SelectEvent<Vec<ChoiceItem>>, window, cx| {
                    if this.syncing_controls {
                        return;
                    }
                    let SelectEvent::Confirm(Some(key)) = event else {
                        return;
                    };
                    this.update_config(
                        ReshadeConfigPatch {
                            preset_path: Some(key.to_string()),
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                },
            ),
        ];
        Self {
            id,
            load: Load::Idle,
            busy: None,
            saving_config: false,
            step: None,
            percent: None,
            cancel: None,
            steam,
            overlay_key,
            effects_key,
            preset_select,
            syncing_controls: false,
            #[cfg(test)]
            force_applies: false,
            _subscriptions: subs,
        }
    }

    #[cfg(test)]
    pub(crate) fn set_status_for_test(
        &mut self,
        status: ReshadeStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.force_applies = true;
        self.sync_config_controls(&status, window, cx);
        self.load = Load::Ready(Box::new(status));
        cx.notify();
    }

    fn sync_config_controls(
        &mut self,
        status: &ReshadeStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let disabled = self.busy.is_some() || self.saving_config;
        let overlay = status.config.as_ref().and_then(|c| c.overlay_key);
        let effects = status.config.as_ref().and_then(|c| c.effects_key);
        self.overlay_key.update(cx, |k, cx| {
            k.set_value(overlay, cx);
            k.set_disabled(disabled, cx);
        });
        self.effects_key.update(cx, |k, cx| {
            k.set_value(effects, cx);
            k.set_disabled(disabled, cx);
        });
        let mut preset_names = status.presets.clone();
        let active = status.config.as_ref().and_then(|c| c.preset_path.clone());
        if let Some(current) = &active
            && !preset_names.iter().any(|p| p == current)
        {
            preset_names.insert(0, current.clone());
        }
        let items: Vec<ChoiceItem> = preset_names
            .into_iter()
            .map(|p| ChoiceItem::new(p.clone(), p))
            .collect();
        self.syncing_controls = true;
        self.preset_select.update(cx, |s, cx| {
            s.set_items(items, window, cx);
            if let Some(current) = &active {
                s.set_selected_value(&SharedString::from(current.clone()), window, cx);
            }
        });
        self.syncing_controls = false;
    }

    /// Read Steam's launch options, then write the line ReShade wants when
    /// a change asked to and Steam is closed.
    fn read_steam_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(steam) = &self.steam else { return };
        let store = steam.store.clone();
        let app = self.id.app_name.to_string();
        let task = irori_ui::run(cx, async move { store.launch_options(&app).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                let Some(steam) = &mut this.steam else { return };
                match result {
                    Ok(state) => steam.state = Some(state),
                    Err(e) => tracing::info!("Steam's launch options: {e:#}"),
                }
                let follow = std::mem::take(&mut steam.follow);
                let closed = steam.state.as_ref().is_some_and(|s| !s.steam_running);
                if follow && closed && this.steam_change().is_some() {
                    this.write_steam_line(false, window, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The line to write into Steam, when it differs from Steam's.
    pub(super) fn steam_change(&self) -> Option<Option<String>> {
        let steam = self.steam.as_ref()?;
        let state = steam.state.as_ref()?;
        let manifest = self.status().and_then(|s| s.manifest.as_ref());
        wanted_line(state.line.as_deref(), manifest, &steam.removed)
    }

    /// Update Steam's launch options, asking to close Steam when it runs.
    pub(super) fn update_steam_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.steam.as_ref().and_then(|s| s.state.as_ref()) else {
            return;
        };
        if !state.steam_running {
            self.write_steam_line(false, window, cx);
            return;
        }
        if !state.can_close_steam {
            window.push_notification(
                Notification::error(t("settings.steam_launch.session"))
                    .title(t("settings.steam_launch.save_failed")),
                cx,
            );
            return;
        }
        let title = self.title(cx);
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .title(t_args(
                    "settings.steam_launch.close.title",
                    &[("title", &title)],
                ))
                .description(t("settings.steam_launch.close.description"))
                .show_cancel(true)
                .cancel_text(t("settings.common.cancel"))
                .ok_text(t("settings.steam_launch.close.confirm"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, cx| this.write_steam_line(true, window, cx))
                        .ok();
                    true
                })
        });
    }

    fn write_steam_line(&mut self, close_steam: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.steam_change() else {
            return;
        };
        let Some(steam) = &mut self.steam else { return };
        if steam.saving {
            return;
        }
        steam.saving = true;
        let store = steam.store.clone();
        let app = self.id.app_name.to_string();
        let task = irori_ui::run(cx, async move {
            if close_steam {
                store.close_steam().await?;
            }
            store.set_launch_options(&app, line).await
        });
        let title = self.title(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                if let Some(steam) = &mut this.steam {
                    steam.saving = false;
                    if result.is_ok() {
                        steam.removed.clear();
                    }
                }
                match result {
                    Ok(()) => window.push_notification(
                        Notification::success(t_args(
                            "settings.reshade.steam.updated",
                            &[("title", &title)],
                        )),
                        cx,
                    ),
                    Err(e) if e.downcast_ref::<SteamRunning>().is_some() => {}
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("settings.steam_launch.save_failed")),
                        cx,
                    ),
                }
                this.read_steam_line(window, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn follow_in_steam(&mut self) {
        if let Some(steam) = &mut self.steam {
            steam.follow = true;
        }
    }

    pub(super) fn applies(&self, cx: &Context<Self>) -> bool {
        #[cfg(test)]
        if self.force_applies {
            return true;
        }
        backend(cx)
            .game(&self.id)
            .is_some_and(|g| supports_reshade(&g))
    }

    fn title(&self, cx: &Context<Self>) -> String {
        backend(cx)
            .game(&self.id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| self.id.app_name.to_string())
    }

    /// Read the install state the first time the panel is shown.
    pub(crate) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.load, Load::Idle) && self.applies(cx) {
            self.reload(window, cx);
        }
    }

    /// Read the install state again when it was read before: another
    /// graphics mod changed it.
    pub(crate) fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.load, Load::Idle) && self.busy.is_none() {
            self.reload(window, cx);
        }
    }

    pub(super) fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load = Load::Loading;
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.reshade_status(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.load = match result {
                    Ok(status) => {
                        this.sync_config_controls(&status, window, cx);
                        Load::Ready(Box::new(status))
                    }
                    Err(e) => Load::Failed(error_text(&e)),
                };
                this.read_steam_line(window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn status(&self) -> Option<&ReshadeStatus> {
        match &self.load {
            Load::Ready(s) => Some(s),
            _ => None,
        }
    }

    pub(super) fn update_config(
        &mut self,
        patch: ReshadeConfigPatch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() || self.saving_config {
            return;
        }
        self.saving_config = true;
        self.overlay_key
            .update(cx, |k, cx| k.set_disabled(true, cx));
        self.effects_key
            .update(cx, |k, cx| k.set_disabled(true, cx));
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.reshade_update_config(&id, patch).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.saving_config = false;
                match result {
                    Ok(cfg) => {
                        if let Load::Ready(status) = &mut this.load {
                            status.config = Some(cfg);
                            let snap = (**status).clone();
                            this.sync_config_controls(&snap, window, cx);
                        }
                    }
                    Err(e) => {
                        if let Load::Ready(status) = &this.load {
                            let snap = (**status).clone();
                            this.sync_config_controls(&snap, window, cx);
                        }
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.reshade.config.save_failed")),
                            cx,
                        );
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn choose_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() || self.saving_config {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("settings.reshade.config.import_prompt")),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(src) = paths.into_iter().next()
            {
                this.update_in(cx, |this, window, cx| this.import_preset(src, window, cx))
                    .ok();
            }
        })
        .detach();
    }

    fn import_preset(&mut self, src: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() || self.saving_config {
            return;
        }
        self.saving_config = true;
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.reshade_import_preset(&id, src).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.saving_config = false;
                match result {
                    Ok((name, cfg, presets)) => {
                        if let Load::Ready(status) = &mut this.load {
                            status.config = Some(cfg);
                            status.presets = presets;
                            let snap = (**status).clone();
                            this.sync_config_controls(&snap, window, cx);
                        }
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.reshade.config.preset_imported",
                                &[("name", &name)],
                            )),
                            cx,
                        );
                    }
                    Err(e) => {
                        if let Load::Ready(status) = &this.load {
                            let snap = (**status).clone();
                            this.sync_config_controls(&snap, window, cx);
                        }
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.reshade.config.import_failed")),
                            cx,
                        );
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Install, after asking when the game has anticheat.
    pub(super) fn ask_install(
        &mut self,
        chosen: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let anticheat = self
            .status()
            .map(|s| s.anticheat.join(", "))
            .unwrap_or_default();
        let installed = self.status().is_some_and(|s| s.manifest.is_some());
        if anticheat.is_empty() || installed {
            self.install(chosen, false, window, cx);
            return;
        }
        let title = self.title(cx);
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            let chosen = chosen.clone();
            alert
                .title(t_args(
                    "settings.reshade.anticheat.title",
                    &[("title", &title)],
                ))
                .description(t_args(
                    "settings.reshade.anticheat.description",
                    &[("title", &title), ("anticheat", &anticheat)],
                ))
                .show_cancel(true)
                .cancel_text(t("settings.common.cancel"))
                .ok_text(t("settings.reshade.anticheat.confirm"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, cx| {
                        this.install(chosen.clone(), false, window, cx)
                    })
                    .ok();
                    true
                })
        });
    }

    fn ask_adopt(&mut self, chosen: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title(cx);
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            let chosen = chosen.clone();
            alert
                .title(t_args("settings.reshade.adopt.title", &[("title", &title)]))
                .description(t("settings.reshade.adopt.description"))
                .show_cancel(true)
                .cancel_text(t("settings.common.cancel"))
                .ok_text(t("settings.reshade.adopt.confirm"))
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, cx| {
                        this.install(chosen.clone(), true, window, cx)
                    })
                    .ok();
                    true
                })
        });
    }

    pub(super) fn choose_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("settings.reshade.choose_prompt")),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(exe) = paths.into_iter().next()
            {
                this.update_in(cx, |this, window, cx| {
                    this.ask_install(Some(exe), window, cx)
                })
                .ok();
            }
        })
        .detach();
    }

    pub(super) fn install(
        &mut self,
        chosen: Option<PathBuf>,
        adopt: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        let asked = chosen.clone();
        self.busy = Some(Busy::Installing);
        self.step = None;
        self.percent = None;
        let cancel = CancellationToken::new();
        self.cancel = Some(cancel.clone());
        let (step, progress, mut rx) = progress_channel();
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move {
            b.install_reshade(&id, chosen, adopt, step, progress, cancel)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(report) = rx.recv().await {
                let alive = this.update(cx, |this, cx| {
                    match report {
                        Report::Step(s) => {
                            this.step = Some(s);
                            this.percent = None;
                        }
                        Report::Percent(p) => this.percent = p,
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        let title = self.title(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = None;
                this.cancel = None;
                this.step = None;
                this.follow_in_steam();
                match result {
                    Ok(_) => window.push_notification(
                        Notification::success(t_args(
                            "settings.reshade.installed_notice",
                            &[("title", &title)],
                        )),
                        cx,
                    ),
                    Err(e) if irori_runtime::is_cancelled(&e) => window
                        .push_notification(Notification::info(t("settings.reshade.cancelled")), cx),
                    Err(e)
                        if !adopt
                            && matches!(
                                ReshadeError::of(&e),
                                Some(ReshadeError::ManualInstall { .. })
                            ) =>
                    {
                        this.ask_adopt(asked.clone(), window, cx)
                    }
                    Err(e) => window.push_notification(
                        Notification::error(error_text(&e))
                            .title(t("settings.reshade.install_failed")),
                        cx,
                    ),
                }
                this.reload(window, cx);
                cx.emit(GraphicsModsChanged);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn set_enabled(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(Busy::Toggling);
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.set_reshade_enabled(&id, enabled).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = None;
                this.follow_in_steam();
                if let Err(e) = result {
                    window.push_notification(
                        Notification::error(error_text(&e)).title(t("settings.reshade.failed")),
                        cx,
                    );
                }
                this.reload(window, cx);
                cx.emit(GraphicsModsChanged);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn confirm_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title(cx);
        let description = if self.status().is_some_and(|s| s.renodx.is_some()) {
            t("settings.reshade.remove.description_renodx")
        } else {
            t("settings.reshade.remove.description")
        };
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .title(t_args(
                    "settings.reshade.remove.title",
                    &[("title", &title)],
                ))
                .description(description.clone())
                .show_cancel(true)
                .cancel_text(t("settings.common.cancel"))
                .ok_text(t("settings.reshade.remove.confirm"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, cx| this.remove(window, cx)).ok();
                    true
                })
        });
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(Busy::Removing);
        let overrides = self
            .status()
            .and_then(|s| s.manifest.as_ref())
            .map(|m| m.overrides.clone());
        if let Some(steam) = &mut self.steam
            && let Some(overrides) = overrides
        {
            steam.removed = overrides;
        }
        let b = backend(cx);
        let id = self.id.clone();
        let title = self.title(cx);
        let task = irori_ui::run(cx, async move { b.remove_reshade(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = None;
                this.follow_in_steam();
                match result {
                    Ok(report) => {
                        let removed =
                            t_args("settings.reshade.removed_notice", &[("title", &title)]);
                        window.push_notification(removed_notification(removed, &report), cx);
                    }
                    Err(e) => window.push_notification(
                        Notification::error(error_text(&e)).title(t("settings.reshade.failed")),
                        cx,
                    ),
                }
                this.reload(window, cx);
                cx.emit(GraphicsModsChanged);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
