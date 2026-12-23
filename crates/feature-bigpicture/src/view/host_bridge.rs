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
    BpHost, BpHostSnapshot, PageBackupInfo, SystemHubSnapshot, SystemSheet,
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
        BpHost {
            emit_cue: host_cb!(
                w,
                b,
                "emit_cue",
                |cue| DeferredOp::EmitCue(cue),
                |this, cx| this.emit_cue(cue, cx)
            ),
            refocus: Rc::new({
                let (w, b) = (weak.clone(), bridge.clone());
                move |window, cx| {
                    if b.borrow().is_active() {
                        b.borrow_mut().pending.push(DeferredOp::Refocus);
                    } else {
                        bp_update(&w, cx, "refocus", |this, cx| this.focus.focus(window, cx));
                    }
                }
            }),
            notify: host_cb!(w, b, "notify", DeferredOp::Notify, |_this, cx| cx.notify()),
            set_overlay: Rc::new({
                let (w, b) = (weak.clone(), bridge.clone());
                move |overlay, cx| {
                    if b.borrow().is_active() {
                        let mut br = b.borrow_mut();
                        br.overlay = overlay.clone();
                        br.pending.push(DeferredOp::SetOverlay(overlay));
                    } else {
                        bp_update(&w, cx, "set_overlay", |this, cx| {
                            this.overlay = overlay;
                            cx.notify();
                        });
                    }
                }
            }),
            current_overlay: Rc::new({
                let (w, b) = (weak.clone(), bridge.clone());
                move |cx| {
                    if b.borrow().is_active() {
                        b.borrow().overlay.clone()
                    } else {
                        w.upgrade().and_then(|e| e.read(cx).overlay.clone())
                    }
                }
            }),
            focused_game: Rc::new({
                let (w, b) = (weak.clone(), bridge.clone());
                move |cx| {
                    if b.borrow().is_active() {
                        b.borrow().focused_game.clone()
                    } else {
                        w.upgrade().and_then(|e| e.read(cx).focused_game().cloned())
                    }
                }
            }),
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
            run_action: Rc::new({
                let (w, b) = (weak.clone(), bridge.clone());
                move |action, window, cx| {
                    if b.borrow().is_active() {
                        b.borrow_mut().pending.push(DeferredOp::RunAction(action));
                    } else {
                        bp_update(&w, cx, "run_action", |this, cx| {
                            this.handle_host_action(action, Some(window), cx);
                        });
                    }
                }
            }),
            read_snapshot: Rc::new({
                let (w, b) = (weak.clone(), bridge.clone());
                move |cx| {
                    if b.borrow().is_active() {
                        b.borrow().snapshot.clone()
                    } else {
                        w.upgrade()
                            .map(|e| {
                                e.read(cx)
                                    .build_host_snapshot(include_tuning_in_snapshot, cx)
                            })
                            .unwrap_or_default()
                    }
                }
            }),
            editor_choice_options: Rc::new({
                let (w, b) = (weak.clone(), bridge.clone());
                move |row, cx| {
                    if b.borrow().is_active() {
                        b.borrow()
                            .editor_options
                            .get(&row)
                            .cloned()
                            .unwrap_or_default()
                    } else {
                        w.upgrade()
                            .map(|e| e.read(cx).editor_choice_options(row))
                            .unwrap_or_default()
                    }
                }
            }),
            install_choice_options: Rc::new({
                let (w, b) = (weak.clone(), bridge.clone());
                move |row, cx| {
                    if b.borrow().is_active() {
                        b.borrow()
                            .install_options
                            .get(&row)
                            .cloned()
                            .unwrap_or_default()
                    } else {
                        w.upgrade()
                            .map(|e| e.read(cx).install_choice_options(row))
                            .unwrap_or_default()
                    }
                }
            }),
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
            trigger_ludusavi_restore: Rc::new({
                let (w, b) = (weak.clone(), bridge.clone());
                move |id, backup_ix, window, cx| {
                    if b.borrow().is_active() {
                        b.borrow_mut()
                            .pending
                            .push(DeferredOp::TriggerLudusaviRestore(id, backup_ix));
                    } else {
                        bp_update(&w, cx, "trigger_ludusavi_restore", |this, cx| {
                            this.confirm_ludusavi_restore(id, backup_ix, window, cx);
                        });
                    }
                }
            }),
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
        BpHostSnapshot {
            tab: self.tab,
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
        self.refresh_power(cx);
        self.refresh_outputs(cx);
        self.refresh_open_windows(cx);
        if tab == QuickTab::System || !was_open {
            self.refresh_system_hub(cx);
        }
        cx.notify();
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
