//! Save-backup, Ludusavi, and Wine/Proton prefix backup/snapshot hooks
//! decoupling `irori-ui` from `irori-services-backups` and `irori-backups-ui`.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Context, Empty, EntityId, Subscription, Window,
};
use irori_core::{GameId, GameInfo, Runner};

use super::Hooks;

/// Optional store cloud-save sync callback provided by feature-game callers.
pub type SyncSavesCallback = Box<dyn Fn(&mut Window, &mut App) + 'static>;

/// Minimal Ludusavi detection info surfaced by [`LudusaviPanelHandle`] so
/// `feature-settings` never depends directly on `feature-backups-ui`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LudusaviStatusInfo {
    pub version: Option<String>,
    pub is_flatpak: bool,
    pub command: String,
}

/// Callback invoked when an observed panel changes.
pub type PanelChangeCallback = Box<dyn Fn(&mut App)>;
/// Observer factory attached to an opaque panel handle.
pub type PanelObserveFn = Rc<dyn Fn(PanelChangeCallback, &mut App) -> Subscription>;
/// Reader returning Ludusavi probe status from an opaque [`LudusaviPanelHandle`].
pub type LudusaviInfoFn = Rc<dyn Fn(&App) -> Option<Option<LudusaviStatusInfo>>>;
/// Renderer for per-game save backup history inside [`SaveBackupsPanelHandle`].
pub type SaveHistoryRenderFn = Rc<dyn Fn(bool, &App) -> Option<AnyElement>>;

/// Opaque handle to a `LudusaviPanel` shared between `BackupPanel` and `SyncPanel`.
#[derive(Clone)]
pub struct LudusaviPanelHandle {
    pub view: AnyView,
    pub info: LudusaviInfoFn,
    pub observe: PanelObserveFn,
}

impl LudusaviPanelHandle {
    pub fn entity_id(&self) -> EntityId {
        self.view.entity_id()
    }

    pub fn info(&self, cx: &App) -> Option<Option<LudusaviStatusInfo>> {
        (self.info)(cx)
    }

    pub fn observe(&self, on_change: impl Fn(&mut App) + 'static, cx: &mut App) -> Subscription {
        (self.observe)(Box::new(on_change), cx)
    }

    /// Observe this panel and trigger `cx.notify()` on `V` whenever it changes.
    pub fn notify_on_change<V: 'static>(&self, cx: &mut Context<V>) -> Subscription {
        let weak = cx.entity().downgrade();
        self.observe(
            move |cx| {
                if weak.update(cx, |_, cx| cx.notify()).is_err() {
                    tracing::trace!("observer dropped before LudusaviPanel notification");
                }
            },
            cx,
        )
    }
}

impl std::fmt::Debug for LudusaviPanelHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LudusaviPanelHandle")
            .field("entity_id", &self.view.entity_id())
            .finish()
    }
}

impl PartialEq for LudusaviPanelHandle {
    fn eq(&self, other: &Self) -> bool {
        self.view.entity_id() == other.view.entity_id()
    }
}

impl Eq for LudusaviPanelHandle {}

/// Opaque handle to a per-game `SaveBackupsPanel` hosted inside Settings.
#[derive(Clone)]
pub struct SaveBackupsPanelHandle {
    pub view: AnyView,
    pub is_missing: Rc<dyn Fn(&App) -> bool>,
    pub has_history: Rc<dyn Fn(&App) -> bool>,
    pub backup_count: Rc<dyn Fn(&App) -> usize>,
    pub render_summary: Rc<dyn Fn(&App) -> AnyElement>,
    pub render_history: SaveHistoryRenderFn,
    pub observe: PanelObserveFn,
}

impl SaveBackupsPanelHandle {
    /// Observe this panel and trigger `cx.notify()` on `V` whenever it changes.
    pub fn notify_on_change<V: 'static>(&self, cx: &mut Context<V>) -> Subscription {
        let weak = cx.entity().downgrade();
        (self.observe)(
            Box::new(move |cx| {
                if weak.update(cx, |_, cx| cx.notify()).is_err() {
                    tracing::trace!("observer dropped before SaveBackupsPanel notification");
                }
            }),
            cx,
        )
    }
}

pub type SaveBackupsPanelFn =
    Arc<dyn Fn(GameId, bool, &mut Window, &mut App) -> SaveBackupsPanelHandle + Send + Sync>;
pub type LudusaviPanelFn =
    Arc<dyn Fn(bool, &mut Window, &mut App) -> LudusaviPanelHandle + Send + Sync>;
pub type GameWindowFn = Arc<dyn Fn(GameId, &mut Window, &mut App) + Send + Sync>;
pub type GameRefWindowFn = Arc<dyn Fn(&GameId, &mut Window, &mut App) + Send + Sync>;
pub type PopulateSavesSubmenuFn = Arc<
    dyn Fn(PopupMenu, &GameId, &Arc<GameInfo>, bool, Option<SyncSavesCallback>, &App) -> PopupMenu
        + Send
        + Sync,
>;
pub type PrefixBackupDialogFn =
    Arc<dyn Fn(PathBuf, Option<String>, &mut Window, &mut App) + Send + Sync>;
pub type PrefixRestorePickerFn =
    Arc<dyn Fn(Option<PathBuf>, Option<GameId>, &mut Window, &mut App) + Send + Sync>;
pub type PrefixRestoreDialogFn =
    Arc<dyn Fn(PathBuf, Option<PathBuf>, Option<GameId>, &mut Window, &mut App) + Send + Sync>;

/// Hook bundle installed by `irori` shell from `irori-backups-ui`.
#[derive(Clone, Default)]
pub struct BackupsHooks {
    pub save_backups_panel: Option<SaveBackupsPanelFn>,
    pub ludusavi_panel: Option<LudusaviPanelFn>,
    pub open_save_backups_sheet: Option<GameWindowFn>,
    pub back_up_now: Option<GameRefWindowFn>,
    pub open_save_folder: Option<GameRefWindowFn>,
    pub toggle_auto_backup: Option<GameRefWindowFn>,
    pub populate_saves_submenu: Option<PopulateSavesSubmenuFn>,
    pub open_backup_prefix_dialog: Option<PrefixBackupDialogFn>,
    pub open_backup_game_prefix_dialog: Option<GameWindowFn>,
    pub open_restore_prefix_picker: Option<PrefixRestorePickerFn>,
    pub open_restore_game_prefix_picker: Option<GameWindowFn>,
    pub open_restore_prefix_dialog: Option<PrefixRestoreDialogFn>,
    pub open_prefix_snapshots_dialog: Option<PrefixBackupDialogFn>,
    pub open_game_prefix_snapshots_dialog: Option<GameWindowFn>,
}

/// Whether Ludusavi can back up `game`: browser games keep no saves, and
/// Ludusavi's data set knows programs, not the ROMs an emulator plays.
pub fn offers_backups(game: &GameInfo) -> bool {
    game.browser_url.is_none() && !matches!(game.runner(), Runner::Emulation | Runner::Psn)
}

/// Suggested `.tar.zst` archive filename for a prefix or game title.
pub fn backup_filename(name: &str) -> String {
    let clean = irori_core::paths::sanitize(name);
    let stem = if clean.trim_matches(['_', ' ', '.']).is_empty() {
        "prefix".to_string()
    } else {
        clean
    };
    format!("irori-prefix-{stem}.tar.zst")
}

pub fn save_backups_panel(
    id: GameId,
    embedded: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<SaveBackupsPanelHandle> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.backups.save_backups_panel.clone())?;
    Some(f(id, embedded, window, cx))
}

pub fn ludusavi_panel(status_only: bool, window: &mut Window, cx: &mut App) -> LudusaviPanelHandle {
    if let Some(f) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.backups.ludusavi_panel.clone())
    {
        return f(status_only, window, cx);
    }
    let placeholder = cx.new(|_| Empty);
    let view: AnyView = placeholder.clone().into();
    LudusaviPanelHandle {
        view,
        info: Rc::new(|_| None),
        observe: Rc::new(move |cb, cx| cx.observe(&placeholder, move |_, cx| cb(cx))),
    }
}

pub fn open_save_backups_sheet(id: GameId, window: &mut Window, cx: &mut App) {
    if let Some(f) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.backups.open_save_backups_sheet.clone())
    {
        f(id, window, cx);
    }
}

pub fn back_up_now(id: &GameId, window: &mut Window, cx: &mut App) {
    if let Some(f) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.backups.back_up_now.clone())
    {
        f(id, window, cx);
    }
}

pub fn open_save_folder(id: &GameId, window: &mut Window, cx: &mut App) {
    if let Some(f) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.backups.open_save_folder.clone())
    {
        f(id, window, cx);
    }
}

pub fn toggle_auto_backup(id: &GameId, window: &mut Window, cx: &mut App) {
    if let Some(f) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.backups.toggle_auto_backup.clone())
    {
        f(id, window, cx);
    }
}

pub fn populate_saves_submenu(
    sub: PopupMenu,
    id: &GameId,
    game: &Arc<GameInfo>,
    include_sheet: bool,
    sync_action: Option<SyncSavesCallback>,
    cx: &App,
) -> PopupMenu {
    if let Some(f) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.backups.populate_saves_submenu.clone())
    {
        f(sub, id, game, include_sheet, sync_action, cx)
    } else {
        sub
    }
}

pub fn open_backup_prefix_dialog(
    prefix: PathBuf,
    display_name: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(f) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.backups.open_backup_prefix_dialog.clone())
    {
        f(prefix, display_name, window, cx);
    }
}

pub fn open_backup_game_prefix_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    if let Some(f) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.backups.open_backup_game_prefix_dialog.clone())
    {
        f(id, window, cx);
    }
}

pub fn open_restore_prefix_picker(
    target_prefix: Option<PathBuf>,
    attach_game: Option<GameId>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(f) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.backups.open_restore_prefix_picker.clone())
    {
        f(target_prefix, attach_game, window, cx);
    }
}

pub fn open_restore_game_prefix_picker(id: GameId, window: &mut Window, cx: &mut App) {
    if let Some(f) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.backups.open_restore_game_prefix_picker.clone())
    {
        f(id, window, cx);
    }
}

pub fn open_restore_prefix_dialog(
    archive: PathBuf,
    target_prefix: Option<PathBuf>,
    attach_game: Option<GameId>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(f) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.backups.open_restore_prefix_dialog.clone())
    {
        f(archive, target_prefix, attach_game, window, cx);
    }
}

pub fn open_prefix_snapshots_dialog(
    prefix: PathBuf,
    display_name: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(f) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.backups.open_prefix_snapshots_dialog.clone())
    {
        f(prefix, display_name, window, cx);
    }
}

pub fn open_game_prefix_snapshots_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    if let Some(f) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.backups.open_game_prefix_snapshots_dialog.clone())
    {
        f(id, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_filename_sanitizes_name() {
        assert_eq!(
            backup_filename("Cyberpunk 2077"),
            "irori-prefix-Cyberpunk 2077.tar.zst"
        );
        assert_eq!(backup_filename("///"), "irori-prefix-prefix.tar.zst");
    }
}
