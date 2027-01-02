//! Deferred bridge drain and `BpHostAction` dispatch for [`BigPictureView`].

use gpui_kit::{Context, Window};
use irori_ui_bigpicture::hooks::BpHostAction;
use irori_ui_bigpicture::types::Overlay;

use super::super::{BigPictureView, PageView};
use super::bridge::DeferredOp;

impl BigPictureView {
    pub(super) fn drain_bridge(&mut self, mut window: Option<&mut Window>, cx: &mut Context<Self>) {
        macro_rules! ops {
            ($op:expr; $($pat:pat => $body:expr),+ $(,)?) => { match $op { $($pat => { $body; })+ } };
        }
        while let Some(op) = self.pop_bridge_op() {
            ops!(op;
                DeferredOp::EmitCue(c) => self.emit_cue(c, cx),
                DeferredOp::Refocus => if let Some(w) = window.as_deref_mut() { self.focus.focus(w, cx); },
                DeferredOp::Notify => cx.notify(),
                DeferredOp::SetOverlay(o) => { self.overlay = o; cx.notify(); },
                DeferredOp::SetTab(t) => self.set_tab(t, cx),
                DeferredOp::OpenGamePage(id) => self.open_page(id, cx),
                DeferredOp::OpenQuickAccess(t) => self.open_quick_access(t, cx),
                DeferredOp::OpenPicker(k) => self.open_picker(k, cx),
                DeferredOp::OpenPerfStudio(t, g) => self.open_perf_studio_with_game(t, g, cx),
                DeferredOp::OpenHudCustomizer => self.open_hud_customizer(cx),
                DeferredOp::OpenModStore(g) => self.open_mod_store(g, cx),
                DeferredOp::OpenMediaActivity => self.open_media_activity(cx),
                DeferredOp::OpenPowerMenu => self.open_power_menu(cx),
                DeferredOp::OpenEditor => self.open_editor(cx),
                DeferredOp::OpenSystemSheet(s) => self.open_system_sheet(s, cx),
                DeferredOp::OpenFilePicker { target, mode, initial, title } => {
                    self.open_file_picker_with_mode(title, initial.unwrap_or_default(), target, mode, cx);
                },
                DeferredOp::RunAction(a) => self.handle_host_action(a, window.as_deref_mut(), cx),
                DeferredOp::SetEnhancerRestart(n) => { self.enhancer_restart_needed = n; cx.notify(); },
                DeferredOp::RestartRunningGame(id) => self.restart_running_game(id, cx),
                DeferredOp::ExitPageOptionsToHero => { if let Some(p) = self.page.as_mut() { p.view = PageView::Hero; } cx.notify(); },
                DeferredOp::ApplyEditorChoice(r, i) => self.editor_apply_choice(r, i, cx),
                DeferredOp::ApplyInstallChoice(r, i) => self.apply_install_choice(r, i, cx),
                DeferredOp::SetHomeLayout(l) => self.set_home_layout(l, cx),
                DeferredOp::RefreshOutputs => self.refresh_outputs(cx),
                DeferredOp::TriggerLudusaviRestore(id, ix) => if let Some(w) = window.as_deref_mut() { self.confirm_ludusavi_restore(id, ix, w, cx); },
            );
        }
    }

    pub(super) fn handle_host_action(
        &mut self,
        action: BpHostAction,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        use BpHostAction as A;
        macro_rules! acts {
            ($($pat:pat => $kind:ident($($arg:tt)*)),+ $(,)?) => {
                match action { $($pat => { acts!(@a $kind; $($arg)*); })+ }
            };
            (@a win; $m:ident($($a:expr),*)) => { if let Some(w) = window { self.$m($($a,)* w, cx); } };
            (@a tun; $m:ident($($a:expr),*)) => { self.with_tuning(window, false, cx, |t, cx| t.$m($($a,)* cx)) };
            (@a tunw; $m:ident($($a:expr),*)) => { self.with_tuning_win(window, cx, |t, w, cx| t.$m($($a,)* w, cx)) };
            (@a raw; $e:expr) => { $e };
        }
        acts!(
            A::RunMenuItem(i) => win(activate_menu_item(i)),
            A::ClosePageAndSetTab(t) => raw({ self.overlay = None; self.page = None; self.set_tab(t, cx); }),
            A::SetHomeLayout(l) => raw(self.set_home_layout(l, cx)),
            A::OpenAudioOutputPicker => win(open_audio_output_picker()),
            A::CycleAudioOutput(s) => win(switch_output(s)),
            A::SelectAudioOutputIndex(i) => win(select_output_index(i)),
            A::RefreshPower => raw(self.refresh_power(cx)),
            A::RefreshOutputs => raw(self.refresh_outputs(cx)),
            A::RefreshOpenWindows => raw(self.refresh_open_windows(cx)),
            A::SyncRomm => win(sync_romm()),
            A::ConfigureGame(id) => raw(if let Some(g) = self.find_game(&id).cloned() {
                if self.page.as_ref().is_none_or(|p| p.id != id) { self.open_page(id, cx); }
                self.enter_options_view(&g, cx);
            }),
            A::ResumeRunningGame(id) => win(resume_running_game(id)),
            A::StopRunningGame(id) => win(stop_running_game(id)),
            A::RestartRunningGame(id) => raw(self.restart_running_game(id, cx)),
            A::SwitchRunningGame { running, next, platform, vanilla, with_log } => win(switch_running_game_and_launch(running, next, platform, vanilla, with_log)),
            A::SetEnhancerRestart(n) => raw({ self.enhancer_restart_needed = n; cx.notify(); }),
            A::RestartRunningGameForEnhancers => tun(restart_game_for_perf()),
            A::RefreshSystemHub => raw(self.refresh_system_hub(cx)),
            A::SetConfirmCloseWindow(id) => tun(set_confirm_close_window(id)),
            A::FocusOpenWindow(id) => tun(focus_open_window(id)),
            A::CloseOpenWindow(id) => tun(close_open_window(id)),
            A::UnlockKeyring => tunw(unlock_keyring()),
            A::ConfigureDsuEmulators => tunw(configure_dsu_emulators()),
            A::StepBrightness(d) => tunw(step_brightness(d)),
            A::MutatePageControllerProfile { id, profile } => raw(self.mutate_page_game_settings(id, move |s| s.controller_profile = profile, cx)),
            A::TriggerLudusaviRestore { id, backup_ix } => win(confirm_ludusavi_restore(id, backup_ix)),
            A::ApplyEditorChoice { row, ix } => raw(self.editor_apply_choice(row, ix, cx)),
            A::CaptureVisualEditorSnapshot => raw(self.capture_visual_editor_snapshot()),
            A::PreviewEditorChoice { row, ix } => raw(self.editor_preview_choice(row, ix, cx)),
            A::ApplyEditorAccentHue { hue_deg } => raw(self.editor_apply_accent_hue(hue_deg, cx)),
            A::ApplyEditorBackdropOpacity { opacity } => raw(self.editor_apply_backdrop_opacity(opacity, cx)),
            A::CommitVisualPickerHistory => raw(self.commit_visual_picker_history()),
            A::CancelVisualPicker => raw(self.cancel_visual_picker(cx)),
            A::ApplyInstallChoice { row, ix } => raw(self.apply_install_choice(row, ix, cx)),
            A::OpenTransferCopySettings(id) => win(open_bp_copy_settings(id)),
            A::OpenTransferExportSettings(id) => win(open_bp_export_settings(id)),
            A::OpenTransferImportSettings(id) => win(open_bp_import_settings(id)),
            A::OpenTransferPrefixBackup(id) => win(open_bp_backup_prefix(id)),
            A::OpenTransferPrefixRestore(id) => win(open_bp_restore_prefix_picker(id)),
            A::ClearBgGrab => raw({ self.bg_grab = None; }),
            A::ExitPageOptionsToHero => raw({ if let Some(p) = self.page.as_mut() { p.view = PageView::Hero; } cx.notify(); }),
            A::OpenPowerConfirm(a) => raw({ self.overlay = Some(Overlay::Power { action: a, choice: 0 }); cx.notify(); }),
            A::DismissAllOverlays => raw(self.dismiss_transient_overlays(cx)),
        )
    }
}
