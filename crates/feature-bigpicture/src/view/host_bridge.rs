//! Bridge between `BigPictureView` (core) and the three mounted Big Picture
//! satellite controllers (`irori-bp-overlay`, `irori-bp-tuning`, `irori-bp-store`).

mod actions;
mod bridge;
mod options;

pub(super) use bridge::BpBridge;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use bridge::DeferredOp;
use gpui_kit::{App, Context, WeakEntity, Window};
use irori_core::{GameId, GameSettings};
use irori_ui_bigpicture::hooks::{
    BpHost, BpHostSnapshot, EditorThemeChoice, PageBackupInfo, SystemHubSnapshot, SystemSheet,
};
use irori_ui_bigpicture::nav_sound::Cue;
use irori_ui_bigpicture::quick_types::QuickTab;
use irori_ui_bigpicture::types::{FilePickerTarget, Overlay, PerfTab, PickerKind};

use super::sound::Outputs;
use super::{BigPictureView, PageView};

fn bp_update<F: FnOnce(&mut BigPictureView, &mut Context<BigPictureView>)>(
    weak: &WeakEntity<BigPictureView>,
    cx: &mut App,
    name: &'static str,
    f: F,
) {
    if let Err(err) = weak.update(cx, f) {
        tracing::debug!(?err, "bp host {name} dropped");
    }
}

macro_rules! host_cb {
    ($weak:expr, $bridge:expr, $name:literal, |$($arg:ident),+| $op:expr, |$this:ident, $cx:ident| $body:expr) => {
        Rc::new({
            let w = $weak.clone();
            let b = $bridge.clone();
            move |$($arg),+, cx: &mut App| {
                if b.borrow().is_active() {
                    b.borrow_mut().pending.push($op);
                } else {
                    bp_update(&w, cx, $name, |$this, $cx| $body);
                }
            }
        })
    };
    ($weak:expr, $bridge:expr, $name:literal, $op:expr, |$this:ident, $cx:ident| $body:expr) => {
        Rc::new({
            let w = $weak.clone();
            let b = $bridge.clone();
            move |cx: &mut App| {
                if b.borrow().is_active() {
                    b.borrow_mut().pending.push($op);
                } else {
                    bp_update(&w, cx, $name, |$this, $cx| $body);
                }
            }
        })
    };
}

pub(super) struct MountedSatellites {
    pub(super) quick_access: Option<Box<dyn irori_ui_bigpicture::hooks::QuickAccessController>>,
    pub(super) tuning: Option<Box<dyn irori_ui_bigpicture::hooks::BpTuningController>>,
    pub(super) store: Option<Box<dyn irori_ui_bigpicture::hooks::BpStoreController>>,
    pub(super) bridge: Rc<RefCell<BpBridge>>,
}

impl BigPictureView {
    pub(super) fn mount_satellites(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> MountedSatellites {
        irori_core::activity_metrics::mark("bp_mount_start");
        let bridge = Rc::new(RefCell::new(BpBridge::default()));
        let host_full = Self::build_host(cx.weak_entity(), bridge.clone(), true);
        let host_tuning = Self::build_host(cx.weak_entity(), bridge.clone(), false);
        let hooks = irori_ui_bigpicture::hooks::bp_hooks(cx);
        let quick_access = hooks
            .quick_access
            .as_ref()
            .map(|f| f(host_full.clone(), window, cx));
        let tuning = hooks.tuning.as_ref().map(|f| f(host_tuning, window, cx));
        let store = hooks.store.as_ref().map(|f| f(host_full, window, cx));
        irori_core::activity_metrics::mark("bp_mount_done");
        MountedSatellites {
            quick_access,
            tuning,
            store,
            bridge,
        }
    }

    /// Build a [`BpHost`] callback handle backed by `bridge` to prevent GPUI
    /// entity re-entrancy when `BigPictureView` calls into satellites.
    pub(super) fn build_host(
        weak: WeakEntity<Self>,
        bridge: Rc<RefCell<BpBridge>>,
        include_tuning_in_snapshot: bool,
    ) -> BpHost {
        let (w, b) = (&weak, &bridge);
        let cbs =
            bridge::build_host_bridge_cbs(weak.clone(), bridge.clone(), include_tuning_in_snapshot);
        BpHost {
            emit_cue: host_cb!(
                w,
                b,
                "emit_cue",
                |cue| DeferredOp::EmitCue(cue),
                |this, cx| this.emit_cue(cue, cx)
            ),
            refocus: cbs.refocus,
            notify: host_cb!(w, b, "notify", DeferredOp::Notify, |_this, cx| cx.notify()),
            set_overlay: cbs.set_overlay,
            current_overlay: cbs.current_overlay,
            focused_game: cbs.focused_game,
            set_tab: host_cb!(
                w,
                b,
                "set_tab",
                |tab| DeferredOp::SetTab(tab),
                |this, cx| this.set_tab(tab, cx)
            ),
            open_game_page: host_cb!(
                w,
                b,
                "open_game_page",
                |id| DeferredOp::OpenGamePage(id),
                |this, cx| this.open_page(id, cx)
            ),
            open_quick_access: host_cb!(
                w,
                b,
                "open_quick_access",
                |tab| DeferredOp::OpenQuickAccess(tab),
                |this, cx| this.open_quick_access(tab, cx)
            ),
            open_picker: host_cb!(
                w,
                b,
                "open_picker",
                |kind| DeferredOp::OpenPicker(kind),
                |this, cx| this.open_picker(kind, cx)
            ),
            open_perf_studio: host_cb!(
                w,
                b,
                "open_perf_studio",
                |tab, game| DeferredOp::OpenPerfStudio(tab, game),
                |this, cx| {
                    this.open_perf_studio_with_game(tab, game, cx);
                }
            ),
            open_hud_customizer: host_cb!(
                w,
                b,
                "open_hud_customizer",
                DeferredOp::OpenHudCustomizer,
                |this, cx| this.open_hud_customizer(cx)
            ),
            open_mod_store: host_cb!(
                w,
                b,
                "open_mod_store",
                |game_id| DeferredOp::OpenModStore(game_id),
                |this, cx| this.open_mod_store(game_id, cx)
            ),
            open_media_activity: host_cb!(
                w,
                b,
                "open_media_activity",
                DeferredOp::OpenMediaActivity,
                |this, cx| this.open_media_activity(cx)
            ),
            open_power_menu: host_cb!(
                w,
                b,
                "open_power_menu",
                DeferredOp::OpenPowerMenu,
                |this, cx| this.open_power_menu(cx)
            ),
            open_editor: host_cb!(w, b, "open_editor", DeferredOp::OpenEditor, |this, cx| this
                .open_editor(cx)),
            open_system_sheet: host_cb!(
                w,
                b,
                "open_system_sheet",
                |sheet| DeferredOp::OpenSystemSheet(sheet),
                |this, cx| this.open_system_sheet(sheet, cx)
            ),
            open_file_picker: host_cb!(
                w,
                b,
                "open_file_picker",
                |target, mode, initial, title| DeferredOp::OpenFilePicker {
                    target,
                    mode,
                    initial,
                    title
                },
                |this, cx| {
                    this.open_file_picker_with_mode(
                        title,
                        initial.unwrap_or_default(),
                        target,
                        mode,
                        cx,
                    );
                }
            ),
            run_action: cbs.run_action,
            run_app_action: cbs.run_app_action,
            read_snapshot: cbs.read_snapshot,
            editor_choice_options: cbs.editor_choice_options,
            install_choice_options: cbs.install_choice_options,
            set_enhancer_restart: host_cb!(
                w,
                b,
                "set_enhancer_restart",
                |needed| DeferredOp::SetEnhancerRestart(needed),
                |this, cx| {
                    this.enhancer_restart_needed = needed;
                    cx.notify();
                }
            ),
            restart_running_game: host_cb!(
                w,
                b,
                "restart_running_game",
                |id| DeferredOp::RestartRunningGame(id),
                |this, cx| this.restart_running_game(id, cx)
            ),
            exit_page_options_to_hero: host_cb!(
                w,
                b,
                "exit_page_options_to_hero",
                DeferredOp::ExitPageOptionsToHero,
                |this, cx| {
                    if let Some(page) = this.page.as_mut() {
                        page.view = PageView::Hero;
                    }
                    cx.notify();
                }
            ),
            apply_editor_choice: host_cb!(
                w,
                b,
                "apply_editor_choice",
                |row, ix| DeferredOp::ApplyEditorChoice(row, ix),
                |this, cx| this.editor_apply_choice(row, ix, cx)
            ),
            apply_install_choice: host_cb!(
                w,
                b,
                "apply_install_choice",
                |row, ix| DeferredOp::ApplyInstallChoice(row, ix),
                |this, cx| this.apply_install_choice(row, ix, cx)
            ),
            set_home_layout: host_cb!(
                w,
                b,
                "set_home_layout",
                |layout| DeferredOp::SetHomeLayout(layout),
                |this, cx| this.set_home_layout(layout, cx)
            ),
            refresh_outputs: host_cb!(
                w,
                b,
                "refresh_outputs",
                DeferredOp::RefreshOutputs,
                |this, cx| this.refresh_outputs(cx)
            ),
            trigger_ludusavi_restore: cbs.trigger_ludusavi_restore,
        }
    }

    /// Execute a synchronous satellite call with the re-entrancy bridge active,
    /// then drain all queued host mutations on `self` once the call returns.
    pub(in crate::view) fn with_bridge<R>(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
        f: impl FnOnce(&Self, &mut Option<&mut Window>, &mut Context<Self>) -> R,
    ) -> R {
        let mut window = window;
        let out = {
            let _guard = self.enter_bridge_read(cx);
            f(self, &mut window, cx)
        };
        if !self.bridge.borrow().is_active() {
            self.drain_bridge(window, cx);
        }
        out
    }

    pub(super) fn build_host_snapshot(&self, include_tuning: bool, cx: &App) -> BpHostSnapshot {
        let page_game_id = self.page.as_ref().map(|p| p.id.clone());
        let page_game_settings = page_game_id.as_ref().map(|id| {
            if include_tuning {
                self.effective_game_settings(id, cx)
            } else {
                let b = irori_ui::backend(cx);
                let app = irori_ui::models(cx).settings.read(cx).app.clone();
                b.settings
                    .cached_overrides(id)
                    .map(|o| o.apply(&app.game))
                    .unwrap_or_else(|| b.settings.game(id))
            }
        });
        let page_backups = self
            .page
            .as_ref()
            .and_then(|p| p.extras.ludusavi_backups.as_ref())
            .map(|b| {
                b.backups
                    .iter()
                    .map(|item| PageBackupInfo {
                        id: item.id.clone(),
                        when: item.when.clone(),
                        bytes: item.bytes,
                        files: 0,
                        differential: item.differential,
                        comment: item.comment.clone(),
                        locked: item.locked,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let page_wine_builds = self
            .page
            .as_ref()
            .map(|p| p.extras.wine_builds.clone())
            .unwrap_or_default();
        let page_sc_profiles = self
            .page
            .as_ref()
            .map(|p| p.extras.sc_controller.profiles.clone())
            .unwrap_or_default();
        let (outputs, outputs_loaded, outputs_failed) = match &self.outputs {
            Outputs::Ready(list) => (list.clone(), true, false),
            Outputs::Failed(_) => (Vec::new(), true, true),
            Outputs::Loading => (Vec::new(), false, false),
        };
        let system_hub = if include_tuning {
            self.tuning
                .as_ref()
                .map(|t| t.system_hub_snapshot(cx))
                .unwrap_or_default()
        } else {
            SystemHubSnapshot::default()
        };
        let editor_accent_hue_deg = self
            .look
            .editor
            .as_ref()
            .and_then(|ed| ed.accent_override)
            .or(self.look.accent)
            .map(irori_ui_bigpicture::theme::looks::hue_from_rgb)
            .unwrap_or(24);
        let editor_backdrop_opacity = self.look.backdrop_opacity();
        let editor_theme_choices = if self.look.editor.is_some() {
            self.look
                .choices()
                .into_iter()
                .map(|choice| {
                    let theme = self.look.find(&choice);
                    let label = match &choice {
                        crate::theme::store::ThemeRef::BuiltIn(id)
                            if id == crate::theme::gallery::DEFAULT_ID =>
                        {
                            irori_ui::i18n::t("bigpicture.editor.scheme_follow_app")
                        }
                        _ => theme
                            .as_ref()
                            .map(|th| gpui_kit::SharedString::from(th.name.clone()))
                            .unwrap_or_else(|| gpui_kit::SharedString::from(choice.setting())),
                    };
                    EditorThemeChoice {
                        label,
                        bg: theme
                            .as_ref()
                            .and_then(|th| th.palette.background)
                            .map(|r| r.hsla()),
                        surface: theme
                            .as_ref()
                            .and_then(|th| th.palette.surface)
                            .map(|r| r.hsla()),
                        accent: theme
                            .as_ref()
                            .and_then(|th| th.palette.accent)
                            .map(|r| r.hsla()),
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        BpHostSnapshot {
            tab: self.tab,
            active_quick_tab: matches!(self.overlay, Some(Overlay::Menu { .. }))
                .then(|| self.quick_tab(cx)),
            layout: self.look.layout,
            has_page: self.page.is_some(),
            page_game_id,
            page_game_settings,
            page_backups,
            page_wine_builds,
            page_sc_profiles,
            power_actions: self.power.clone(),
            menu_items: self.menu(cx),
            outputs,
            outputs_loaded,
            outputs_failed,
            current_output_name: self.current_output_name(),
            switching_output: self.switching_output,
            syncing_romm: self.syncing_romm,
            enhancer_restart_needed: self.enhancer_restart_needed,
            active_collection: self.focused_category_ref(),
            system_hub,
            has_bp_tuning: self.tuning.is_some(),
            has_bp_store: self.store.is_some(),
            has_mod_store: self.store.as_ref().is_some_and(|s| s.supports_mod_store()),
            editor_accent_hue_deg,
            editor_backdrop_opacity,
            editor_theme_choices,
        }
    }

    pub(crate) fn dismiss_transient_overlays(&mut self, cx: &mut Context<Self>) {
        self.with_bridge(None, cx, |this, _, cx| {
            if let Some(tuning) = this.tuning.as_ref() {
                tuning.stop_bluetooth_discovery(cx);
                tuning.revert_unconfirmed_display_mode(cx);
                tuning.clear_wifi_prompt(cx);
                tuning.set_confirm_close_window(None, cx);
                tuning.clear_picker(cx);
                tuning.clear_hud_customizer(cx);
            }
            if let Some(store) = this.store.as_ref() {
                store.clear_transfer_sheet(cx);
            }
        });
        self.overlay = None;
        self.file_picker = None;
        cx.notify();
    }

    pub(crate) fn quick_tab(&self, cx: &App) -> QuickTab {
        self.quick_access
            .as_ref()
            .map(|qa| qa.tab(cx))
            .unwrap_or_default()
    }

    pub(crate) fn open_quick_access(&mut self, tab: QuickTab, cx: &mut Context<Self>) {
        let was_open = matches!(self.overlay, Some(Overlay::Menu { .. }));
        if self.quick_access.is_some() {
            self.with_bridge(None, cx, |this, _, cx| {
                if let Some(qa) = this.quick_access.as_ref() {
                    qa.on_open(tab, cx);
                }
            });
        } else {
            self.overlay = Some(Overlay::Menu { ix: 0 });
            if !was_open {
                self.emit_cue(Cue::MenuOpen, cx);
            }
        }
        if self.quick_access.is_some() {
            self.refresh_quick_tab(self.quick_tab(cx), cx);
        } else {
            self.refresh_power(cx);
            self.refresh_outputs(cx);
        }
        cx.notify();
    }

    pub(super) fn refresh_quick_tab(&mut self, tab: QuickTab, cx: &mut Context<Self>) {
        match tab {
            QuickTab::Menu => self.refresh_open_windows(cx),
            QuickTab::Audio => self.refresh_outputs(cx),
            QuickTab::System => self.refresh_system_hub(cx),
            QuickTab::Controllers => {
                if let Some(t) = &self.tuning {
                    t.refresh_controllers(cx);
                }
            }
            QuickTab::Performance => {}
        }
    }

    pub(crate) fn open_picker(&mut self, kind: PickerKind, cx: &mut Context<Self>) {
        self.with_bridge(None, cx, |this, _, cx| {
            if let Some(tuning) = this.tuning.as_ref() {
                tuning.open_picker(kind, cx);
            }
        });
        cx.notify();
    }

    pub(crate) fn close_picker(&mut self, cx: &mut Context<Self>) {
        self.with_bridge(None, cx, |this, _, cx| {
            if let Some(tuning) = this.tuning.as_ref() {
                tuning.close_picker(cx);
            }
        });
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn open_perf_studio(&mut self, tab: PerfTab, cx: &mut Context<Self>) {
        self.open_perf_studio_with_game(tab, None, cx);
    }

    pub(crate) fn open_perf_studio_with_game(
        &mut self,
        tab: PerfTab,
        explicit_game: Option<(GameId, String)>,
        cx: &mut Context<Self>,
    ) {
        self.with_bridge(None, cx, |this, _, cx| {
            if let Some(tuning) = this.tuning.as_ref() {
                tuning.open_perf_studio(tab, explicit_game, cx);
            }
        });
        cx.notify();
    }

    pub(crate) fn open_hud_customizer(&mut self, cx: &mut Context<Self>) {
        self.with_bridge(None, cx, |this, _, cx| {
            if let Some(tuning) = this.tuning.as_ref() {
                tuning.open_hud_customizer(cx);
            }
        });
        cx.notify();
    }

    pub(crate) fn open_system_sheet(&mut self, sheet: SystemSheet, cx: &mut Context<Self>) {
        self.with_bridge(None, cx, |this, _, cx| {
            if let Some(tuning) = this.tuning.as_ref() {
                tuning.open_system_sheet(sheet, cx);
            }
        });
        cx.notify();
    }

    pub(crate) fn open_game_osk_modal(&mut self, cx: &mut Context<Self>) {
        self.open_system_sheet(SystemSheet::GameOsk, cx);
    }

    pub(crate) fn refresh_system_hub(&mut self, cx: &mut Context<Self>) {
        self.with_bridge(None, cx, |this, _, cx| {
            if let Some(tuning) = this.tuning.as_ref() {
                tuning.refresh_system_hub(cx);
            }
        });
    }

    pub(crate) fn refresh_open_windows(&mut self, cx: &mut Context<Self>) {
        self.with_bridge(None, cx, |this, _, cx| {
            if let Some(tuning) = this.tuning.as_ref() {
                tuning.refresh_open_windows(cx);
            }
        });
    }

    pub(crate) fn open_mod_store(&mut self, initial_game: Option<GameId>, cx: &mut Context<Self>) {
        self.with_bridge(None, cx, |this, _, cx| {
            if let Some(store) = this.store.as_ref() {
                store.open_mod_store(initial_game, cx);
            }
        });
        cx.notify();
    }

    pub(crate) fn open_media_activity(&mut self, cx: &mut Context<Self>) {
        self.with_bridge(None, cx, |this, _, cx| {
            if let Some(store) = this.store.as_ref() {
                store.open_media_activity(cx);
            }
        });
        cx.notify();
    }

    pub(crate) fn open_bp_copy_settings(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_bridge(Some(window), cx, |this, w, cx| {
            if let (Some(store), Some(w)) = (this.store.as_ref(), w.as_deref_mut()) {
                store.open_copy_settings(id, w, cx);
            }
        });
        cx.notify();
    }

    pub(crate) fn open_bp_export_settings(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_bridge(Some(window), cx, |this, w, cx| {
            if let (Some(store), Some(w)) = (this.store.as_ref(), w.as_deref_mut()) {
                store.open_export_settings(id, w, cx);
            }
        });
        cx.notify();
    }

    pub(crate) fn open_bp_import_settings(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_bridge(Some(window), cx, |this, w, cx| {
            if let (Some(store), Some(w)) = (this.store.as_ref(), w.as_deref_mut()) {
                store.open_import_settings(id, w, cx);
            }
        });
        cx.notify();
    }

    pub(crate) fn open_bp_backup_prefix(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_bridge(Some(window), cx, |this, w, cx| {
            if let (Some(store), Some(w)) = (this.store.as_ref(), w.as_deref_mut()) {
                store.open_prefix_backup(id, w, cx);
            }
        });
        cx.notify();
    }

    pub(crate) fn open_bp_restore_prefix_picker(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_bridge(Some(window), cx, |this, w, cx| {
            if let (Some(store), Some(w)) = (this.store.as_ref(), w.as_deref_mut()) {
                store.open_prefix_restore(id, w, cx);
            }
        });
        cx.notify();
    }

    pub(crate) fn effective_game_settings(&self, id: &GameId, cx: &App) -> GameSettings {
        if let Some(gs) = self
            .tuning
            .as_ref()
            .and_then(|t| t.effective_game_settings(id, cx))
        {
            return gs;
        }
        let b = irori_ui::backend(cx);
        let app = irori_ui::models(cx).settings.read(cx).app.clone();
        b.settings
            .cached_overrides(id)
            .map(|o| o.apply(&app.game))
            .unwrap_or_else(|| b.settings.game(id))
    }

    pub(crate) fn mutate_page_game_settings(
        &mut self,
        id: GameId,
        f: impl FnOnce(&mut GameSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        let mut effective = self.effective_game_settings(&id, cx);
        f(&mut effective);
        self.with_bridge(None, cx, |this, _, cx| {
            if let Some(tuning) = this.tuning.as_ref() {
                tuning.sync_mutated_game_settings(&id, &effective, cx);
            }
        });
        let save_id = id;
        irori_ui::run(cx, async move {
            b.settings.set_game(&save_id, &effective);
            Ok::<_, anyhow::Error>(())
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn game_title_or_id(&self, id: &GameId) -> String {
        self.find_game(id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| id.app_name.to_string())
    }

    pub(crate) fn handle_store_file_picker_result(
        &mut self,
        target: FilePickerTarget,
        chosen: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.with_bridge(Some(window), cx, |this, w, cx| {
            let Some(w) = w.as_deref_mut() else {
                return false;
            };
            this.store
                .as_ref()
                .is_some_and(|s| s.on_file_picker_result(target, chosen, w, cx))
        })
    }
}
