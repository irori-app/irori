//! ReShade for one game: install, toggle, update, remove, shader packs,
//! and `ReShade.ini` config. Removing ReShade removes RenoDX too. Steam games
//! under Proton also keep `WINEDLLOVERRIDES` in step.

use irori_services_media_tuning::MediaTuningServiceExt as _;
mod key_capture;
mod packs_card;
mod render;
mod steam;

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, SharedString, Subscription, Window,
};
use irori_core::GameId;
#[cfg(test)]
use irori_reshade::Manifest;
use irori_reshade::{GraphicsMod, ReshadeConfigPatch, ReshadeError, ReshadeKey};
use irori_services_media_tuning::{ReshadeStatus, reshade_needs_steam_overrides};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use irori_ui::settings_widgets::ChoiceItem;
use irori_ui::store_ports::steam_port;

use self::key_capture::{ReshadeKeyCapture, ReshadeKeyCaptured};
use self::steam::SteamLine;
#[cfg(test)]
use self::steam::wanted_line;
use crate::graphics_mods::{
    self, GraphicsModsChanged, ModBusy, ModLoad, ModState, confirm_panel_action, confirm_spec,
    game_supports_reshade, game_title, notify_install_result, notify_remove_result,
    pick_single_file, spawn_progress_drain, spawn_task,
};

pub struct ReshadePanel {
    id: GameId,
    pub(super) state: ModState<ReshadeStatus>,
    pub(super) saving_config: bool,
    steam: Option<SteamLine>,
    overlay_key: Entity<ReshadeKeyCapture>,
    effects_key: Entity<ReshadeKeyCapture>,
    preset_select: Entity<SelectState<Vec<ChoiceItem>>>,
    syncing_controls: bool,
    pub(super) shaders_dir: Option<PathBuf>,
    pub(super) installed_packs: Vec<irori_reshade::ShaderPackId>,
    pub(super) installing_pack: Option<irori_reshade::ShaderPackId>,
    pub(super) packs_open: bool,
    #[cfg(test)]
    force_applies: bool,
    _subscriptions: Vec<Subscription>,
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
            .and_then(|_| steam_port(cx))
            .map(SteamLine::new);
        let overlay_key = cx.new(|cx| {
            ReshadeKeyCapture::new("reshade-overlay-key", None, Some(ReshadeKey::HOME), cx)
        });
        let effects_key =
            cx.new(|cx| ReshadeKeyCapture::new("reshade-effects-key", None, None, cx));
        let preset_select = cx.new(|cx| {
            SelectState::new(Vec::<ChoiceItem>::new(), None, window, cx).searchable(true)
        });
        let sub_key = |ctrl: &Entity<ReshadeKeyCapture>,
                       make: fn(Option<ReshadeKey>) -> ReshadeConfigPatch,
                       w: &mut Window,
                       cx: &mut Context<Self>| {
            cx.subscribe_in(ctrl, w, move |this, _, ev: &ReshadeKeyCaptured, w, cx| {
                this.update_config(make(ev.0), w, cx);
            })
        };
        let subs = vec![
            sub_key(
                &overlay_key,
                |k| ReshadeConfigPatch {
                    overlay_key: Some(k),
                    ..Default::default()
                },
                window,
                cx,
            ),
            sub_key(
                &effects_key,
                |k| ReshadeConfigPatch {
                    effects_key: Some(k),
                    ..Default::default()
                },
                window,
                cx,
            ),
            cx.subscribe_in(
                &preset_select,
                window,
                |this, _, ev: &SelectEvent<Vec<ChoiceItem>>, w, cx| {
                    if !this.syncing_controls
                        && let SelectEvent::Confirm(Some(key)) = ev
                    {
                        this.update_config(
                            ReshadeConfigPatch {
                                preset_path: Some(key.to_string()),
                                ..Default::default()
                            },
                            w,
                            cx,
                        );
                    }
                },
            ),
        ];
        Self {
            id,
            state: ModState::default(),
            saving_config: false,
            steam,
            overlay_key,
            effects_key,
            preset_select,
            syncing_controls: false,
            shaders_dir: None,
            installed_packs: Vec::new(),
            installing_pack: None,
            packs_open: false,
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
        self.state.load = ModLoad::Ready(Box::new(status));
        cx.notify();
    }

    fn sync_config_controls(
        &mut self,
        status: &ReshadeStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let disabled = self.state.busy.is_some() || self.saving_config;
        let overlay = status.config.as_ref().and_then(|c| c.overlay_key);
        let effects = status.config.as_ref().and_then(|c| c.effects_key);
        for (ctrl, val) in [(&self.overlay_key, overlay), (&self.effects_key, effects)] {
            ctrl.update(cx, |k, cx| {
                k.set_value(val, cx);
                k.set_disabled(disabled, cx);
            });
        }
        let mut presets = status.presets.clone();
        let active = status.config.as_ref().and_then(|c| c.preset_path.clone());
        if let Some(cur) = &active
            && !presets.iter().any(|p| p == cur)
        {
            presets.insert(0, cur.clone());
        }
        let items = presets
            .into_iter()
            .map(|p| ChoiceItem::new(p.clone(), p))
            .collect();
        self.syncing_controls = true;
        self.preset_select.update(cx, |s, cx| {
            s.set_items(items, window, cx);
            if let Some(cur) = &active {
                s.set_selected_value(&SharedString::from(cur.clone()), window, cx);
            }
        });
        self.syncing_controls = false;
    }

    fn finish_config_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.saving_config = false;
        if let Some(snap) = self.state.status().cloned() {
            self.sync_config_controls(&snap, window, cx);
        }
        cx.notify();
    }

    pub(super) fn applies(&self, cx: &Context<Self>) -> bool {
        #[cfg(test)]
        if self.force_applies {
            return true;
        }
        game_supports_reshade(&self.id, cx)
    }

    fn title(&self, cx: &Context<Self>) -> String {
        game_title(&self.id, cx)
    }

    pub(crate) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.state.load, ModLoad::Idle) && self.applies(cx) {
            self.reload(window, cx);
        }
    }

    pub(crate) fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.state.load, ModLoad::Idle) && self.state.busy.is_none() {
            self.reload(window, cx);
        }
    }

    pub(super) fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.load = ModLoad::Loading;
        let (b, id) = (backend(cx), self.id.clone());
        spawn_task(
            window,
            cx,
            async move { b.reshade_status(&id).await },
            |this, res, w, cx| {
                this.state.load = match res {
                    Ok(status) => {
                        this.sync_config_controls(&status, w, cx);
                        if status.manifest.is_some() {
                            this.load_shader_packs(w, cx);
                        }
                        ModLoad::Ready(Box::new(status))
                    }
                    Err(e) => ModLoad::Failed(error_text(&e)),
                };
                this.read_steam_line(w, cx);
                cx.notify();
            },
        );
        cx.notify();
    }

    pub(super) fn status(&self) -> Option<&ReshadeStatus> {
        self.state.status()
    }

    pub(crate) fn is_active(&self) -> bool {
        self.status()
            .and_then(|s| s.manifest.as_ref())
            .is_some_and(|m| m.enabled && m.complete)
    }

    pub(crate) fn overlay_key_label(&self) -> String {
        self.status()
            .and_then(|s| s.config.as_ref())
            .and_then(|c| c.overlay_key)
            .unwrap_or(ReshadeKey::HOME)
            .display_label()
    }

    pub(crate) fn enable_from_sibling(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .status()
            .and_then(|s| s.manifest.as_ref())
            .is_some_and(|m| !m.enabled && m.complete)
        {
            self.set_enabled(true, window, cx);
        }
    }

    pub(super) fn update_config(
        &mut self,
        patch: ReshadeConfigPatch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.busy.is_some() || self.saving_config {
            return;
        }
        self.saving_config = true;
        for ctrl in [&self.overlay_key, &self.effects_key] {
            ctrl.update(cx, |k, cx| k.set_disabled(true, cx));
        }
        let (b, id) = (backend(cx), self.id.clone());
        spawn_task(
            window,
            cx,
            async move { b.reshade_update_config(&id, patch).await },
            |this, res, w, cx| {
                match res {
                    Ok(cfg) => {
                        if let ModLoad::Ready(s) = &mut this.state.load {
                            s.config = Some(cfg);
                        }
                    }
                    Err(e) => w.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("settings.reshade.config.save_failed")),
                        cx,
                    ),
                }
                this.finish_config_save(w, cx);
            },
        );
        cx.notify();
    }

    pub(super) fn choose_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.busy.is_none() && !self.saving_config {
            pick_single_file(
                t("settings.reshade.config.import_prompt"),
                window,
                cx,
                Self::import_preset,
            );
        }
    }

    fn import_preset(&mut self, src: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.busy.is_some() || self.saving_config {
            return;
        }
        self.saving_config = true;
        let (b, id) = (backend(cx), self.id.clone());
        spawn_task(
            window,
            cx,
            async move { b.reshade_import_preset(&id, src).await },
            |this, res, w, cx| {
                match res {
                    Ok((name, cfg, presets)) => {
                        if let ModLoad::Ready(s) = &mut this.state.load {
                            s.config = Some(cfg);
                            s.presets = presets;
                        }
                        w.push_notification(
                            Notification::success(t_args(
                                "settings.reshade.config.preset_imported",
                                &[("name", &name)],
                            )),
                            cx,
                        );
                    }
                    Err(e) => w.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("settings.reshade.config.import_failed")),
                        cx,
                    ),
                }
                this.finish_config_save(w, cx);
            },
        );
        cx.notify();
    }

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
        if anticheat.is_empty() || self.status().is_some_and(|s| s.manifest.is_some()) {
            self.install(chosen, false, window, cx);
            return;
        }
        let title = self.title(cx);
        let spec = confirm_spec(
            "reshade-anticheat",
            IconName::TriangleAlert,
            t_args("settings.reshade.anticheat.title", &[("title", &title)]),
            t_args(
                "settings.reshade.anticheat.description",
                &[("title", &title), ("anticheat", &anticheat)],
            ),
            t("settings.reshade.anticheat.confirm"),
            true,
        );
        confirm_panel_action(spec, window, cx, move |this, w, cx| {
            this.install(chosen.clone(), false, w, cx)
        });
    }

    fn ask_adopt(&mut self, chosen: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title(cx);
        let spec = confirm_spec(
            "reshade-adopt",
            IconName::Sparkles,
            t_args("settings.reshade.adopt.title", &[("title", &title)]),
            t("settings.reshade.adopt.description"),
            t("settings.reshade.adopt.confirm"),
            false,
        );
        confirm_panel_action(spec, window, cx, move |this, w, cx| {
            this.install(chosen.clone(), true, w, cx)
        });
    }

    pub(super) fn choose_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        pick_single_file(
            t("settings.reshade.choose_prompt"),
            window,
            cx,
            |this, exe, w, cx| {
                this.ask_install(Some(exe), w, cx);
            },
        );
    }

    fn finish_op(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.finish();
        self.follow_in_steam();
        self.reload(window, cx);
        cx.emit(GraphicsModsChanged);
    }

    pub(super) fn install(
        &mut self,
        chosen: Option<PathBuf>,
        adopt: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.busy.is_some() {
            return;
        }
        let asked = chosen.clone();
        let (step, progress, rx, cancel) = self.state.begin_install();
        let (b, id, title) = (backend(cx), self.id.clone(), self.title(cx));
        spawn_progress_drain(rx, window, cx, |this, r| this.state.apply_report(r));
        spawn_task(
            window,
            cx,
            async move {
                b.install_reshade(&id, chosen, adopt, step, progress, cancel)
                    .await
            },
            move |this, res, w, cx| {
                if let Err(e) = &res
                    && !adopt
                    && matches!(
                        ReshadeError::of(e),
                        Some(ReshadeError::ManualInstall { .. })
                    )
                {
                    this.ask_adopt(asked, w, cx);
                } else {
                    notify_install_result(
                        res,
                        t_args("settings.reshade.installed_notice", &[("title", &title)]),
                        t("settings.reshade.cancelled"),
                        t("settings.reshade.install_failed"),
                        GraphicsMod::Reshade,
                        w,
                        cx,
                    );
                }
                this.finish_op(w, cx);
            },
        );
        cx.notify();
    }

    pub(super) fn set_enabled(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.busy.is_some() {
            return;
        }
        self.state.busy = Some(ModBusy::Toggling);
        let (b, id) = (backend(cx), self.id.clone());
        spawn_task(
            window,
            cx,
            async move { b.set_reshade_enabled(&id, enabled).await },
            |this, res, w, cx| {
                if let Err(e) = res {
                    w.push_notification(
                        Notification::error(error_text(&e)).title(t("settings.reshade.failed")),
                        cx,
                    );
                }
                this.finish_op(w, cx);
            },
        );
        cx.notify();
    }

    pub(super) fn confirm_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title(cx);
        let desc = if self.status().is_some_and(|s| s.renodx.is_some()) {
            t("settings.reshade.remove.description_renodx")
        } else {
            t("settings.reshade.remove.description")
        };
        let spec = confirm_spec(
            "reshade-remove",
            IconName::Trash,
            t_args("settings.reshade.remove.title", &[("title", &title)]),
            desc,
            t("settings.reshade.remove.confirm"),
            true,
        );
        confirm_panel_action(spec, window, cx, Self::remove);
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.busy.is_some() {
            return;
        }
        self.state.busy = Some(ModBusy::Removing);
        if let Some(overrides) = self
            .status()
            .and_then(|s| s.manifest.as_ref())
            .map(|m| m.overrides.clone())
            && let Some(steam) = &mut self.steam
        {
            steam.removed = overrides;
        }
        let (b, id, title) = (backend(cx), self.id.clone(), self.title(cx));
        spawn_task(
            window,
            cx,
            async move { b.remove_reshade(&id).await },
            move |this, res, w, cx| {
                notify_remove_result(
                    res,
                    t_args("settings.reshade.removed_notice", &[("title", &title)]),
                    t("settings.reshade.failed"),
                    GraphicsMod::Reshade,
                    w,
                    cx,
                );
                this.finish_op(w, cx);
            },
        );
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
