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

use gpui_kit::{App, SharedString, WeakEntity, Window};
use irori_core::{GameId, GameInfo};
use irori_ui_bigpicture::hooks::{
    BpCurrentOverlayFn, BpEditorOptionsFn, BpFocusedGameFn, BpHostAction, BpHostSnapshot,
    BpInstallOptionsFn, BpLudusaviRestoreFn, BpReadSnapshotFn, BpRunActionFn, BpRunAppActionFn,
    BpSetOverlayFn, BpWindowFn, PickerOption, SystemSheet,
};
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
                EditorRow::Looks,
                EditorRow::Layout,
                EditorRow::CoverShape,
                EditorRow::Theme,
                EditorRow::Accent,
                EditorRow::Backdrop,
                EditorRow::BackdropBlur,
                EditorRow::BackdropOpacity,
                EditorRow::AnimatedArtwork,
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

pub(super) struct HostBridgeCbs {
    pub(super) refocus: BpWindowFn,
    pub(super) set_overlay: BpSetOverlayFn,
    pub(super) current_overlay: BpCurrentOverlayFn,
    pub(super) focused_game: BpFocusedGameFn,
    pub(super) run_action: BpRunActionFn,
    pub(super) run_app_action: BpRunAppActionFn,
    pub(super) read_snapshot: BpReadSnapshotFn,
    pub(super) editor_choice_options: BpEditorOptionsFn,
    pub(super) install_choice_options: BpInstallOptionsFn,
    pub(super) trigger_ludusavi_restore: BpLudusaviRestoreFn,
}

pub(super) fn build_host_bridge_cbs(
    weak: WeakEntity<BigPictureView>,
    bridge: Rc<RefCell<BpBridge>>,
    include_tuning_in_snapshot: bool,
) -> HostBridgeCbs {
    use super::bp_update;
    macro_rules! read_cb {
        ($b:ident => $cached:expr, $e:ident, $cx:ident => $live:expr) => {
            Rc::new({
                let (w, b) = (weak.clone(), bridge.clone());
                move |$cx: &App| {
                    let $b = b.borrow();
                    if $b.is_active() {
                        $cached
                    } else {
                        w.upgrade().map(|$e| $live).unwrap_or_default()
                    }
                }
            })
        };
        (|$arg:ident| $b:ident => $cached:expr, $e:ident, $cx:ident => $live:expr) => {
            Rc::new({
                let (w, b) = (weak.clone(), bridge.clone());
                move |$arg, $cx: &App| {
                    let $b = b.borrow();
                    if $b.is_active() {
                        $cached
                    } else {
                        w.upgrade().map(|$e| $live).unwrap_or_default()
                    }
                }
            })
        };
    }
    macro_rules! win_cb {
        ($name:literal, || $op:expr, |$this:ident, $win:ident, $cx:ident| $live:expr) => {
            win_cb!($name, | | $op, |$this, $win, $cx| $live)
        };
        ($name:literal, |$($arg:ident),*| $op:expr, |$this:ident, $win:ident, $cx:ident| $live:expr) => {
            Rc::new({
                let (w, b) = (weak.clone(), bridge.clone());
                move |$($arg,)* $win: &mut Window, $cx: &mut App| {
                    if b.borrow().is_active() {
                        b.borrow_mut().pending.push($op);
                    } else {
                        bp_update(&w, $cx, $name, |$this, $cx| $live);
                    }
                }
            })
        };
    }
    HostBridgeCbs {
        refocus: win_cb!("refocus", || DeferredOp::Refocus, |this, window, cx| this
            .focus
            .focus(window, cx)),
        set_overlay: Rc::new({
            let (w, b) = (weak.clone(), bridge.clone());
            move |overlay: Option<Overlay>, cx: &mut App| {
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
        current_overlay: read_cb!(br => br.overlay.clone(), e, cx => e.read(cx).overlay.clone()),
        focused_game: read_cb!(br => br.focused_game.clone(), e, cx => e.read(cx).focused_game().cloned()),
        run_action: win_cb!(
            "run_action",
            |action| DeferredOp::RunAction(action),
            |this, window, cx| this.handle_host_action(action, Some(window), cx)
        ),
        run_app_action: Rc::new({
            let (w, b) = (weak.clone(), bridge.clone());
            move |action, cx: &mut App| {
                if b.borrow().is_active() {
                    b.borrow_mut().pending.push(DeferredOp::RunAction(action));
                } else {
                    bp_update(&w, cx, "run_app_action", |this, cx| {
                        this.handle_host_action(action, None, cx)
                    });
                }
            }
        }),
        read_snapshot: read_cb!(br => br.snapshot.clone(), e, cx => e.read(cx).build_host_snapshot(include_tuning_in_snapshot, cx)),
        editor_choice_options: read_cb!(|row| br => br.editor_options.get(&row).cloned().unwrap_or_default(), e, cx => e.read(cx).editor_choice_options(row)),
        install_choice_options: read_cb!(|row| br => br.install_options.get(&row).cloned().unwrap_or_default(), e, cx => e.read(cx).install_choice_options(row)),
        trigger_ludusavi_restore: win_cb!(
            "trigger_ludusavi_restore",
            |id, backup_ix| DeferredOp::TriggerLudusaviRestore(id, backup_ix),
            |this, window, cx| this.confirm_ludusavi_restore(id, backup_ix, window, cx)
        ),
    }
}
