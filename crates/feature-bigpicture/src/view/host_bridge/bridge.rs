//! Re-entrancy-safe bridge state shared between [`BigPictureView`] and its
//! mounted satellite controllers (`irori-bp-overlay`, `irori-bp-tuning`,
//! `irori-bp-store`).
//!
//! GPUI leases an entity exclusively while it is inside `update`/`render`.
//! When `BigPictureView` synchronously invokes a satellite controller, the
//! bridge caches a fresh read snapshot and queues any host mutations into
//! `pending`, which `BigPictureView` drains immediately once the satellite call
//! returns. Async completions and satellite-owned click handlers execute when
//! `depth == 0` and update `BigPictureView` directly via `WeakEntity`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, SharedString};
use irori_core::{GameId, GameInfo};
use irori_ui_bigpicture::hooks::{BpHostAction, BpHostSnapshot, PickerOption, SystemSheet};
use irori_ui_bigpicture::layout::HomeLayout;
use irori_ui_bigpicture::nav_sound::Cue;
use irori_ui_bigpicture::quick_types::QuickTab;
use irori_ui_bigpicture::types::{
    EditorRow, FilePickerMode, FilePickerTarget, InstallChoiceRow, Overlay, PerfTab, PickerKind,
    Tab,
};

use super::super::BigPictureView;

pub(super) enum DeferredOp {
    EmitCue(Cue),
    Refocus,
    Notify,
    SetOverlay(Option<Overlay>),
    SetTab(Tab),
    OpenGamePage(GameId),
    OpenQuickAccess(QuickTab),
    OpenPicker(PickerKind),
    OpenPerfStudio(PerfTab, Option<(GameId, String)>),
    OpenHudCustomizer,
    OpenModStore(Option<GameId>),
    OpenMediaActivity,
    OpenPowerMenu,
    OpenEditor,
    OpenSystemSheet(SystemSheet),
    OpenFilePicker {
        target: FilePickerTarget,
        mode: FilePickerMode,
        initial: Option<PathBuf>,
        title: SharedString,
    },
    RunAction(BpHostAction),
    SetEnhancerRestart(bool),
    RestartRunningGame(GameId),
    ExitPageOptionsToHero,
    ApplyEditorChoice(EditorRow, usize),
    ApplyInstallChoice(InstallChoiceRow, usize),
    SetHomeLayout(HomeLayout),
    RefreshOutputs,
    TriggerLudusaviRestore(GameId, usize),
}

#[derive(Default)]
pub(crate) struct BpBridge {
    pub(super) depth: usize,
    pub(super) overlay: Option<Overlay>,
    pub(super) focused_game: Option<Arc<GameInfo>>,
    pub(super) snapshot: BpHostSnapshot,
    pub(super) editor_options: HashMap<EditorRow, Vec<PickerOption>>,
    pub(super) install_options: HashMap<InstallChoiceRow, Vec<PickerOption>>,
    pub(super) pending: Vec<DeferredOp>,
}

impl BpBridge {
    pub(super) fn is_active(&self) -> bool {
        self.depth > 0
    }
}

pub(in crate::view) struct BridgeGuard(Rc<RefCell<BpBridge>>);

impl Drop for BridgeGuard {
    fn drop(&mut self) {
        let mut b = self.0.borrow_mut();
        b.depth = b.depth.saturating_sub(1);
    }
}

impl BigPictureView {
    /// Refresh the bridge's cached read snapshot from `self`.
    pub(in crate::view) fn sync_bridge(&self, cx: &App) {
        let snapshot = self.build_host_snapshot(true, cx);
        let overlay = self.overlay.clone();
        let focused_game = self.focused_game().cloned();
        let mut editor_options = HashMap::new();
        if self.look.editor.is_some() {
            for row in [
                EditorRow::Layout,
                EditorRow::Theme,
                EditorRow::Accent,
                EditorRow::Backdrop,
                EditorRow::HomeShelves,
            ] {
                editor_options.insert(row, self.editor_choice_options(row));
            }
        }
        let mut install_options = HashMap::new();
        if self.install_sheet.is_some() {
            for row in [
                InstallChoiceRow::Platform,
                InstallChoiceRow::Language,
                InstallChoiceRow::Branch,
            ] {
                install_options.insert(row, self.install_choice_options(row));
            }
        }
        let mut b = self.bridge.borrow_mut();
        b.overlay = overlay;
        b.focused_game = focused_game;
        b.snapshot = snapshot;
        b.editor_options = editor_options;
        b.install_options = install_options;
    }

    /// Enter a read-only satellite call (used by `&self` render and hints paths).
    pub(in crate::view) fn enter_bridge_read(&self, cx: &App) -> BridgeGuard {
        self.sync_bridge(cx);
        self.bridge.borrow_mut().depth += 1;
        BridgeGuard(self.bridge.clone())
    }

    pub(super) fn pop_bridge_op(&self) -> Option<DeferredOp> {
        let mut b = self.bridge.borrow_mut();
        if b.pending.is_empty() {
            None
        } else {
            Some(b.pending.remove(0))
        }
    }
}
