//! Deferred bridge drain and `BpHostAction` dispatch for [`BigPictureView`].

use gpui_kit::{Context, Window};
use irori_ui_bigpicture::hooks::BpHostAction;
use irori_ui_bigpicture::types::Overlay;

use super::super::{BigPictureView, PageView};
use super::bridge::DeferredOp;

impl BigPictureView {
    pub(super) fn drain_bridge(&mut self, mut window: Option<&mut Window>, cx: &mut Context<Self>) {
        while let Some(op) = self.pop_bridge_op() {
            match op {
                DeferredOp::EmitCue(cue) => self.emit_cue(cue, cx),
                DeferredOp::Refocus => {
                    if let Some(w) = window.as_deref_mut() {
                        self.focus.focus(w, cx);
                    }
                }
                DeferredOp::Notify => cx.notify(),
                DeferredOp::SetOverlay(overlay) => {
                    self.overlay = overlay;
                    cx.notify();
                }
                DeferredOp::SetTab(tab) => self.set_tab(tab, cx),
                DeferredOp::OpenGamePage(id) => self.open_page(id, cx),
                DeferredOp::OpenQuickAccess(tab) => self.open_quick_access(tab, cx),
                DeferredOp::OpenPicker(kind) => self.open_picker(kind, cx),
                DeferredOp::OpenPerfStudio(tab, game) => {
                    self.open_perf_studio_with_game(tab, game, cx);
                }
                DeferredOp::OpenHudCustomizer => self.open_hud_customizer(cx),
                DeferredOp::OpenModStore(game_id) => self.open_mod_store(game_id, cx),
                DeferredOp::OpenMediaActivity => self.open_media_activity(cx),
                DeferredOp::OpenPowerMenu => self.open_power_menu(cx),
                DeferredOp::OpenEditor => self.open_editor(cx),
                DeferredOp::OpenSystemSheet(sheet) => self.open_system_sheet(sheet, cx),
                DeferredOp::OpenFilePicker {
                    target,
                    mode,
                    initial,
                    title,
                } => {
                    self.open_file_picker_with_mode(
                        title,
                        initial.unwrap_or_default(),
                        target,
                        mode,
                        cx,
                    );
                }
                DeferredOp::RunAction(action) => {
                    self.handle_host_action(action, window.as_deref_mut(), cx);
                }
                DeferredOp::SetEnhancerRestart(needed) => {
                    self.enhancer_restart_needed = needed;
                    cx.notify();
                }
                DeferredOp::RestartRunningGame(id) => self.restart_running_game(id, cx),
                DeferredOp::ExitPageOptionsToHero => {
                    if let Some(page) = self.page.as_mut() {
                        page.view = PageView::Hero;
                    }
                    cx.notify();
                }
                DeferredOp::ApplyEditorChoice(row, ix) => self.editor_apply_choice(row, ix, cx),
                DeferredOp::ApplyInstallChoice(row, ix) => self.apply_install_choice(row, ix, cx),
                DeferredOp::SetHomeLayout(layout) => self.set_home_layout(layout, cx),
                DeferredOp::RefreshOutputs => self.refresh_outputs(cx),
                DeferredOp::TriggerLudusaviRestore(id, backup_ix) => {
                    if let Some(w) = window.as_deref_mut() {
                        self.confirm_ludusavi_restore(id, backup_ix, w, cx);
                    }
                }
            }
        }
    }

    pub(super) fn handle_host_action(
        &mut self,
        action: BpHostAction,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        match action {
            BpHostAction::RunMenuItem(item) => {
                if let Some(w) = window {
                    self.activate_menu_item(item, w, cx);
                }
            }
            BpHostAction::ClosePageAndSetTab(tab) => {
                self.overlay = None;
                self.page = None;
                self.set_tab(tab, cx);
            }
            BpHostAction::SetHomeLayout(layout) => self.set_home_layout(layout, cx),
            BpHostAction::OpenAudioOutputPicker => {
                if let Some(w) = window {
                    self.open_audio_output_picker(w, cx);
                }
            }
            BpHostAction::CycleAudioOutput(step) => {
                if let Some(w) = window {
                    self.switch_output(step, w, cx);
                }
            }
            BpHostAction::SelectAudioOutputIndex(ix) => {
                if let Some(w) = window {
                    self.select_output_index(ix, w, cx);
                }
            }
            BpHostAction::RefreshPower => self.refresh_power(cx),
            BpHostAction::RefreshOutputs => self.refresh_outputs(cx),
            BpHostAction::RefreshOpenWindows => self.refresh_open_windows(cx),
            BpHostAction::SyncRomm => {
                if let Some(w) = window {
                    self.sync_romm(w, cx);
                }
            }
            BpHostAction::ConfigureGame(id) => {
                if let Some(game) = self.find_game(&id).cloned() {
                    if self.page.as_ref().is_none_or(|page| page.id != id) {
                        self.open_page(id, cx);
                    }
                    self.enter_options_view(&game, cx);
                }
            }
            BpHostAction::ResumeRunningGame(id) => {
                if let Some(w) = window {
                    self.resume_running_game(id, w, cx);
                }
            }
            BpHostAction::StopRunningGame(id) => {
                if let Some(w) = window {
                    self.stop_running_game(id, w, cx);
                }
            }
            BpHostAction::RestartRunningGame(id) => self.restart_running_game(id, cx),
            BpHostAction::SwitchRunningGame {
                generation,
                running,
                next,
                platform,
                vanilla,
                with_log,
            } => {
                if let Some(w) = window {
                    self.switch_running_game_and_launch(
                        running, generation, next, platform, vanilla, with_log, w, cx,
                    );
                }
            }
            BpHostAction::SetEnhancerRestart(needed) => {
                self.enhancer_restart_needed = needed;
                cx.notify();
            }
            BpHostAction::RestartRunningGameForEnhancers => {
                self.with_bridge(window, cx, |this, _, cx| {
                    if let Some(tuning) = this.tuning.as_ref() {
                        tuning.restart_game_for_perf(cx);
                    }
                });
            }
            BpHostAction::RefreshQuickTab(tab) => self.refresh_quick_tab(tab, cx),
            BpHostAction::SetConfirmCloseWindow(id) => {
                self.with_bridge(window, cx, |this, _, cx| {
                    if let Some(tuning) = this.tuning.as_ref() {
                        tuning.set_confirm_close_window(id, cx);
                    }
                });
            }
            BpHostAction::FocusOpenWindow(id) => {
                self.with_bridge(window, cx, |this, _, cx| {
                    if let Some(tuning) = this.tuning.as_ref() {
                        tuning.focus_open_window(id, cx);
                    }
                });
            }
            BpHostAction::CloseOpenWindow(id) => {
                self.with_bridge(window, cx, |this, _, cx| {
                    if let Some(tuning) = this.tuning.as_ref() {
                        tuning.close_open_window(id, cx);
                    }
                });
            }
            BpHostAction::UnlockKeyring => {
                self.with_bridge(window, cx, |this, w, cx| {
                    if let (Some(tuning), Some(w)) = (this.tuning.as_ref(), w.as_deref_mut()) {
                        tuning.unlock_keyring(w, cx);
                    }
                });
            }
            BpHostAction::ConfigureDsuEmulators => {
                self.with_bridge(window, cx, |this, w, cx| {
                    if let (Some(tuning), Some(w)) = (this.tuning.as_ref(), w.as_deref_mut()) {
                        tuning.configure_dsu_emulators(w, cx);
                    }
                });
            }
            BpHostAction::StepBrightness(delta) => {
                self.with_bridge(window, cx, |this, w, cx| {
                    if let (Some(tuning), Some(w)) = (this.tuning.as_ref(), w.as_deref_mut()) {
                        tuning.step_brightness(delta, w, cx);
                    }
                });
            }
            BpHostAction::MutatePageControllerProfile { id, profile } => {
                self.mutate_page_game_settings(id, move |s| s.controller_profile = profile, cx);
            }
            BpHostAction::TriggerLudusaviRestore { id, backup_ix } => {
                if let Some(w) = window {
                    self.confirm_ludusavi_restore(id, backup_ix, w, cx);
                }
            }
            BpHostAction::ApplyEditorChoice { row, ix } => self.editor_apply_choice(row, ix, cx),
            BpHostAction::CaptureVisualEditorSnapshot => self.capture_visual_editor_snapshot(),
            BpHostAction::PreviewEditorChoice { row, ix } => {
                self.editor_preview_choice(row, ix, cx);
            }
            BpHostAction::ApplyEditorAccentHue { hue_deg } => {
                self.editor_apply_accent_hue(hue_deg, cx);
            }
            BpHostAction::ApplyEditorBackdropOpacity { opacity } => {
                self.editor_apply_backdrop_opacity(opacity, cx);
            }
            BpHostAction::CommitVisualPickerHistory => self.commit_visual_picker_history(),
            BpHostAction::CancelVisualPicker => self.cancel_visual_picker(cx),
            BpHostAction::ApplyInstallChoice { row, ix } => self.apply_install_choice(row, ix, cx),
            BpHostAction::OpenTransferCopySettings(id) => {
                if let Some(w) = window {
                    self.open_bp_copy_settings(id, w, cx);
                }
            }
            BpHostAction::OpenTransferExportSettings(id) => {
                if let Some(w) = window {
                    self.open_bp_export_settings(id, w, cx);
                }
            }
            BpHostAction::OpenTransferImportSettings(id) => {
                if let Some(w) = window {
                    self.open_bp_import_settings(id, w, cx);
                }
            }
            BpHostAction::OpenTransferPrefixBackup(id) => {
                if let Some(w) = window {
                    self.open_bp_backup_prefix(id, w, cx);
                }
            }
            BpHostAction::OpenTransferPrefixRestore(id) => {
                if let Some(w) = window {
                    self.open_bp_restore_prefix_picker(id, w, cx);
                }
            }
            BpHostAction::ClearBgGrab => {
                self.bg_grab = None;
            }
            BpHostAction::ExitPageOptionsToHero => {
                if let Some(page) = self.page.as_mut() {
                    page.view = PageView::Hero;
                }
                cx.notify();
            }
            BpHostAction::OpenPowerConfirm(action) => {
                self.overlay = Some(Overlay::Power { action, choice: 0 });
                cx.notify();
            }
            BpHostAction::DismissAllOverlays => self.dismiss_transient_overlays(cx),
        }
    }
}
