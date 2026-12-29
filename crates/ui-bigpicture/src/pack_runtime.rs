//! Shared Big Picture declarative pack runtime (`ResolvedBpPack`,
//! `GlyphPackCache`, `nav_sound_pack`, `PackAmbientController`),
//! `bigpicture_shelf` extension slot composition, and 10-foot Packs pane UI
//! primitives consumed by `irori-bigpicture`.

mod appearance;
mod ui;
pub use appearance::AppearanceSheet;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{AnyView, App, SharedString, Window};
use irori_core::settings::PackSlotsPrefs;
use irori_core::{AppSettings, GameInfo};
use irori_services::{Backend, CategoryIndex, LibrarySnapshot, UserData};
use irori_ui::ambient_media;
use irori_ui::gamepad::GamepadInput;
use irori_ui::hooks::AddonBpShelf;
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::pack_theme::{LoadedDesktopPack, active_pack_revision, load_installed_pack};

use crate::colors::Colors;
pub use crate::editor_draft;
use crate::glyphs::{self, GlyphPackCache};
use crate::model::Row;
use crate::nav_sound_pack::{self, PackSoundSource};
use crate::pack_ambient::{self, PackAmbientController, PackAmbientTrack};
use crate::shelves::{BpShelfSlot, ExtensionShelfData, ExtensionShelfEntry, build_rows_from_slots};
use crate::theme::{BpUserOverrides, ResolvedBpPack, Rgb, ShelfKind};

pub use ui::{
    PACK_ROW_H, PANE_BAR_H, PacksPaneOpts, PaneSelectFn, RowActivateFn, focus_frame_styled,
    render_bp_packs_pane, render_bp_trial_bar_overlay, render_editor_pane_tabs, render_editor_row,
};

/// Cache key tracking all inputs to Big Picture Home's shelf rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeRowsKey {
    pub lib_rev: u64,
    pub user_ptr: usize,
    pub max_recent: u32,
    pub slots: Vec<BpShelfSlot>,
    pub ext_shelves: Vec<ExtensionShelfData>,
    pub suppressed: bool,
}

/// Inputs required to recompute Big Picture Home's shelf rows.
pub struct HomeRowsInput<'a> {
    pub snapshot: &'a LibrarySnapshot,
    pub user: &'a UserData,
    pub categories: &'a Arc<CategoryIndex>,
    pub max_recent: u32,
    pub native_shelves: &'a [ShelfKind],
    pub pack_shelves: Option<&'a [BpShelfSlot]>,
    pub raw_shelves: Option<&'a [String]>,
    pub ext_shelves: &'a [ExtensionShelfData],
}

/// Returns `true` when `--safe-mode` / crash-recovery suppression is active.
pub fn is_addons_suppressed(cx: &App) -> bool {
    let b = irori_ui::backend(cx);
    b.boot_guard.is_suppressed() || b.ext_host.is_suppressed()
}

/// Returns `true` when an enabled extension declares `bigpicture_shelf` and
/// safe-mode suppression is not active.
pub fn has_bigpicture_shelf_extension(cx: &App) -> bool {
    !is_addons_suppressed(cx)
        && irori_ui::backend(cx)
            .ext_host
            .enabled_manifests()
            .iter()
            .any(|m| {
                m.permissions
                    .ui_slots
                    .iter()
                    .any(|s| s == "bigpicture_shelf")
            })
}

/// Convert cached [`AddonBpShelf`] entries into [`ExtensionShelfData`].
pub fn convert_addon_shelves(shelves: Vec<AddonBpShelf>) -> Vec<ExtensionShelfData> {
    shelves
        .into_iter()
        .map(|s| ExtensionShelfData {
            extension_id: s.extension_id,
            title: s.title,
            entries: s
                .entries
                .into_iter()
                .map(|e| ExtensionShelfEntry {
                    runner: e.runner,
                    app_name: e.app_name,
                    subtitle: e.subtitle,
                })
                .collect(),
        })
        .collect()
}

/// Read cached `bigpicture_shelf` entries without blocking the UI thread.
pub fn read_cached_extension_shelves(cx: &App) -> Vec<ExtensionShelfData> {
    if is_addons_suppressed(cx) {
        return Vec::new();
    }
    let raw = irori_ui::hooks::addons::bp_extension_shelves(cx);
    if raw.is_empty() {
        Vec::new()
    } else {
        convert_addon_shelves(raw)
    }
}

/// Resolve the ordered [`BpShelfSlot`] composition for Big Picture Home.
pub fn resolve_home_shelf_slots(
    native: &[ShelfKind],
    pack_slots: Option<&[BpShelfSlot]>,
    raw_ui_shelves: Option<&[String]>,
) -> Vec<BpShelfSlot> {
    if let Some(raw) = raw_ui_shelves {
        let mut out = BpShelfSlot::parse_list(raw.iter().map(String::as_str));
        if !out.iter().any(|s| {
            matches!(
                s,
                BpShelfSlot::AllCollections
                    | BpShelfSlot::SmartCategory(_)
                    | BpShelfSlot::ManualCollection(_)
            )
        }) {
            out.push(BpShelfSlot::AllCollections);
        }
        if !out.iter().any(|s| {
            matches!(
                s,
                BpShelfSlot::AllExtensionShelves | BpShelfSlot::ExtensionShelf(_)
            )
        }) {
            out.push(BpShelfSlot::AllExtensionShelves);
        }
        return out;
    }
    if let Some(slots) = pack_slots
        && !slots.is_empty()
    {
        return slots.to_vec();
    }
    let mut out = Vec::with_capacity(native.len() + 2);
    for &kind in native {
        let slot = BpShelfSlot::Native(kind);
        if !out.contains(&slot) {
            out.push(slot);
        }
    }
    out.push(BpShelfSlot::AllCollections);
    out.push(BpShelfSlot::AllExtensionShelves);
    out
}

/// Build Big Picture Home rows via [`build_rows_from_slots`], honoring
/// `suppressed` (`--safe-mode`) so zero extension shelves are added.
pub fn build_home_rows(
    library: &LibrarySnapshot,
    user: &UserData,
    max_recent: usize,
    slots: &[BpShelfSlot],
    index: &CategoryIndex,
    extension_shelves: &[ExtensionShelfData],
    suppressed: bool,
) -> Vec<Row> {
    let ext = if suppressed { &[] } else { extension_shelves };
    build_rows_from_slots(library, user, max_recent, slots, index, ext)
}

/// Recompute `rows` when any input in [`HomeRowsKey`] changed. Returns `true`
/// when `rows` was rebuilt.
pub fn sync_home_rows(
    rows: &mut Vec<Row>,
    rows_key: &mut Option<HomeRowsKey>,
    input: HomeRowsInput<'_>,
    cx: &App,
) -> bool {
    let suppressed = is_addons_suppressed(cx);
    let slots =
        resolve_home_shelf_slots(input.native_shelves, input.pack_shelves, input.raw_shelves);
    let key = HomeRowsKey {
        lib_rev: input.snapshot.revision,
        user_ptr: Arc::as_ptr(input.categories) as usize,
        max_recent: input.max_recent,
        slots,
        ext_shelves: if suppressed {
            Vec::new()
        } else {
            input.ext_shelves.to_vec()
        },
        suppressed,
    };
    if rows_key.as_ref() == Some(&key) {
        return false;
    }
    *rows = build_home_rows(
        input.snapshot,
        input.user,
        input.max_recent as usize,
        &key.slots,
        input.categories,
        &key.ext_shelves,
        suppressed,
    );
    *rows_key = Some(key);
    true
}

/// Active declarative Big Picture pack paired with its resolved settings.
pub struct ActiveBpPack {
    pub loaded: LoadedDesktopPack,
    pub is_trial: bool,
    pub resolved: ResolvedBpPack,
}

impl ActiveBpPack {
    /// Resolve dynamic colors for the focused game's artwork.
    pub fn resolve_colors(
        &self,
        overrides: &BpUserOverrides,
        focused: Option<&GameInfo>,
        cx: &mut App,
    ) -> Option<Colors> {
        let art_rgb = focused
            .and_then(|g| g.hero_art().or_else(|| g.cover_art()))
            .map(str::to_owned)
            .and_then(|url| irori_ui::art::ambient(&url, cx))
            .map(|amb| Rgb(amb.rgb));
        let base = Colors::base(cx);
        let is_dark = cx.theme().is_dark();
        let app = models(cx).settings.read(cx).app.clone();
        resolve_bp_pack_from_loaded(&self.loaded, base, &app, overrides, is_dark, art_rgb)
            .map(|r| r.colors)
    }
}

/// Lightweight summary of one installed pack discovered off the UI thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPackSummary {
    pub id: String,
    pub name: String,
    pub dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PackSyncKey {
    slots: PackSlotsPrefs,
    pack_rev: u64,
    suppressed: bool,
}

/// Controller-navigable row inside Big Picture's 10-foot Packs pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BpPacksRow {
    Imported,
    BigPictureSlot,
    GlyphSlot,
    SoundSlot,
    ResetSlots,
}

/// High-level action produced by [`BpPacksRuntime::handle_pane_input`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacksPaneAction {
    OpenImported,
    Moved,
    Activated,
    SwitchToSettings,
    Close,
    Ignored,
}

/// Decoded Big Picture pack assets returned from the off-thread loader.
pub struct LoadedBpAssets {
    pub installed: Vec<InstalledPackSummary>,
    pub bp_pack: Option<LoadedDesktopPack>,
    pub glyph_cache: Option<GlyphPackCache>,
    pub sound_source: Option<PackSoundSource>,
    pub ambient_track: Option<PackAmbientTrack>,
}

/// Per-view runtime state coordinating Big Picture packs, glyphs, sound packs,
/// pack ambient BGM, embedded `bp_packs_panel`, `trial_bar`, and extension
/// shelves.
#[derive(Default)]
pub struct BpPacksRuntime {
    pub pack_ambient: PackAmbientController,
    sync_key: Option<PackSyncKey>,
    pub load_gen: u64,
    pub installed: Vec<InstalledPackSummary>,
    pub bp_packs_panel: Option<AnyView>,
    pub bp_trial_bar: Option<AnyView>,
    trial_bar_key: Option<(u64, bool, bool)>,
    pub ext_shelves: Vec<ExtensionShelfData>,
}

/// Decision returned by [`BpPacksRuntime::prepare_sync`].
pub enum PackSyncAction {
    Unchanged,
    Suppressed,
    Load { generation: u64 },
}

impl BpPacksRuntime {
    /// A saved slot may outlive its pack. Only the live inventory or trial
    /// can make community controls available.
    pub fn show_packs_tab(&self, cx: &App) -> bool {
        (!self.installed.is_empty() || self.bp_trial_bar.is_some()) && !is_addons_suppressed(cx)
    }

    /// Use the same set of rows for drawing, pointer and controller input.
    fn community_rows(&self, imported: bool, cx: &App) -> Vec<BpPacksRow> {
        let mut rows = if self.show_packs_tab(cx) {
            packs_pane_rows(!models(cx).settings.read(cx).app.ui.pack_slots.is_empty())
        } else {
            Vec::new()
        };
        if imported {
            rows.insert(0, BpPacksRow::Imported);
        }
        rows
    }

    /// Force the next sync pass to reload pack assets.
    pub fn invalidate_sync(&mut self) {
        self.sync_key = None;
    }

    /// Update `bp_trial_bar` and decide whether pack assets need reloading.
    pub fn prepare_sync(&mut self, window: &mut Window, cx: &mut App) -> PackSyncAction {
        pack_ambient::ensure_ambient_media_stop_hook_registered();
        let suppressed = is_addons_suppressed(cx);
        let pack_rev = active_pack_revision(cx);
        let has_addons = irori_ui::hooks::addons::has_addons(cx);
        let trial_key = (pack_rev, suppressed, has_addons);
        if self.trial_bar_key != Some(trial_key) {
            self.trial_bar_key = Some(trial_key);
            self.bp_trial_bar = (!suppressed && has_addons)
                .then(|| irori_ui::hooks::addons::trial_bar_view(window, cx))
                .flatten();
        }
        let slots = models(cx).settings.read(cx).app.ui.pack_slots.clone();
        let key = PackSyncKey {
            slots,
            pack_rev,
            suppressed,
        };
        if self.sync_key.as_ref() == Some(&key) {
            return PackSyncAction::Unchanged;
        }
        self.sync_key = Some(key);
        self.load_gen = self.load_gen.wrapping_add(1);
        if suppressed {
            PackSyncAction::Suppressed
        } else {
            PackSyncAction::Load {
                generation: self.load_gen,
            }
        }
    }

    /// Apply loaded pack assets live (`nav_sound_pack`, `GlyphPackCache`,
    /// `PackAmbientController`) and resolve [`ActiveBpPack`].
    pub fn apply_loaded(
        &mut self,
        assets: LoadedBpAssets,
        overrides: &BpUserOverrides,
        cx: &mut App,
    ) -> Option<ActiveBpPack> {
        self.installed = assets.installed;
        if nav_sound_pack::active_sound_pack() != assets.sound_source {
            nav_sound_pack::invalidate_sound_pack_cache();
            nav_sound_pack::set_active_sound_pack(assets.sound_source);
        }
        match assets.glyph_cache {
            Some(c) => glyphs::set_active_glyph_pack(Some(Arc::new(c))),
            None => glyphs::invalidate_glyph_pack_cache(),
        }
        if self.pack_ambient.track() != assets.ambient_track.as_ref() {
            let report = self.pack_ambient.stop_immediate();
            tracing::debug!(
                generation = report.generation,
                "stopped previous pack ambient"
            );
            self.pack_ambient.set_track(assets.ambient_track.clone());
            if let Some(ctrl) = ambient_media::try_controller(cx) {
                let next = assets.ambient_track.map(|t| (t.pack_id, t.path, t.label));
                ctrl.update(cx, |c, cx| c.set_pack_ambient(next, cx));
            }
        }
        let loaded = assets.bp_pack?;
        let base = Colors::base(cx);
        let is_dark = cx.theme().is_dark();
        let app = models(cx).settings.read(cx).app.clone();
        let resolved = resolve_bp_pack_from_loaded(&loaded, base, &app, overrides, is_dark, None)?;
        Some(ActiveBpPack {
            loaded,
            is_trial: self.bp_trial_bar.is_some(),
            resolved,
        })
    }

    /// Zero-fade teardown of pack ambient, nav sound caches, and glyph caches.
    pub fn teardown(&mut self, cx: &mut App) {
        self.installed.clear();
        self.bp_packs_panel = None;
        self.bp_trial_bar = None;
        let report = self.pack_ambient.stop_immediate();
        tracing::debug!(generation = report.generation, "torndown pack ambient");
        self.pack_ambient.set_track(None);
        if let Some(ctrl) = ambient_media::try_controller(cx) {
            ctrl.update(cx, |c, cx| c.set_pack_ambient(None, cx));
        }
        nav_sound_pack::invalidate_sound_pack_cache();
        nav_sound_pack::set_active_sound_pack(None);
        glyphs::invalidate_glyph_pack_cache();
    }

    pub fn pack_display_name(&self, pack_id: Option<&str>) -> SharedString {
        let Some(id) = pack_id else {
            return t("bigpicture.options.compat_default");
        };
        self.installed
            .iter()
            .find(|p| p.id == id)
            .map(|p| SharedString::from(p.name.clone()))
            .unwrap_or_else(|| SharedString::from(id.to_owned()))
    }

    /// Cycle or reset one controller row in the 10-foot Packs pane.
    fn activate_row(&mut self, row: BpPacksRow, delta: isize, cx: &mut App) -> PacksPaneAction {
        let slots = models(cx).settings.read(cx).app.ui.pack_slots.clone();
        let ids: Vec<String> = self.installed.iter().map(|p| p.id.clone()).collect();
        let next = match row {
            BpPacksRow::Imported => return PacksPaneAction::OpenImported,
            BpPacksRow::BigPictureSlot => {
                cycle_pack_slot(&ids, slots.effective_bigpicture_pack(), delta)
            }
            BpPacksRow::GlyphSlot => cycle_pack_slot(&ids, slots.effective_glyph_pack(), delta),
            BpPacksRow::SoundSlot => cycle_pack_slot(&ids, slots.effective_sound_pack(), delta),
            BpPacksRow::ResetSlots => None,
        };
        apply_bp_pack_slot_change(row, next, cx);
        self.invalidate_sync();
        PacksPaneAction::Activated
    }

    /// Process one controller input inside the 10-foot Packs pane.
    pub fn handle_pane_input(
        &mut self,
        ix: &mut usize,
        imported: bool,
        input: GamepadInput,
        cx: &mut App,
    ) -> PacksPaneAction {
        let rows = self.community_rows(imported, cx);
        let len = rows.len();
        *ix = (*ix).min(len.saturating_sub(1));
        match input {
            GamepadInput::Up if len > 0 => {
                *ix = (*ix + len - 1) % len;
                PacksPaneAction::Moved
            }
            GamepadInput::Down if len > 0 => {
                *ix = (*ix + 1) % len;
                PacksPaneAction::Moved
            }
            GamepadInput::Left
            | GamepadInput::Right
            | GamepadInput::Confirm
            | GamepadInput::Alt => {
                let Some(&row) = rows.get(*ix) else {
                    return PacksPaneAction::SwitchToSettings;
                };
                let delta = if input == GamepadInput::Left { -1 } else { 1 };
                self.activate_row(row, delta, cx)
            }
            GamepadInput::PrevTrigger
            | GamepadInput::NextTrigger
            | GamepadInput::PrevPage
            | GamepadInput::NextPage => PacksPaneAction::SwitchToSettings,
            GamepadInput::Back | GamepadInput::Menu => PacksPaneAction::Close,
            _ => PacksPaneAction::Ignored,
        }
    }
}

/// Ordered 10-foot controller rows for `EditorPane::Packs`.
pub fn packs_pane_rows(has_any_slot: bool) -> Vec<BpPacksRow> {
    let mut rows = vec![
        BpPacksRow::BigPictureSlot,
        BpPacksRow::GlyphSlot,
        BpPacksRow::SoundSlot,
    ];
    if has_any_slot {
        rows.push(BpPacksRow::ResetSlots);
    }
    rows
}

/// Cycle `current` across `[None, ids[0], ids[1], ...]` by `delta`.
pub fn cycle_pack_slot(ids: &[String], current: Option<&str>, delta: isize) -> Option<String> {
    let total = ids.len() + 1;
    if total <= 1 {
        return None;
    }
    let cur = current
        .and_then(|id| ids.iter().position(|x| x == id).map(|i| i + 1))
        .unwrap_or(0);
    let next = (cur as isize + delta).rem_euclid(total as isize) as usize;
    next.checked_sub(1).and_then(|i| ids.get(i).cloned())
}

async fn list_pack_dir_ids(packs_root: &Path) -> Vec<String> {
    let Ok(meta) = tokio::fs::symlink_metadata(packs_root).await else {
        return Vec::new();
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Vec::new();
    }
    let Ok(mut entries) = tokio::fs::read_dir(packs_root).await else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        let Ok(m) = tokio::fs::symlink_metadata(entry.path()).await else {
            continue;
        };
        if !m.file_type().is_symlink()
            && m.file_type().is_dir()
            && let Some(name) = entry.file_name().to_str().filter(|n| !n.starts_with('.'))
        {
            ids.push(name.to_owned());
        }
    }
    ids.sort();
    ids
}

/// Load installed packs, Big Picture manifest, validated `GlyphPackCache`,
/// `PackSoundSource`, and `PackAmbientTrack` completely off the GPUI UI thread.
pub async fn load_bp_pack_assets(
    packs_root: PathBuf,
    lang: String,
    slots: PackSlotsPrefs,
    backend: Backend,
) -> anyhow::Result<LoadedBpAssets> {
    let dir_ids = list_pack_dir_ids(&packs_root).await;
    let (bp_id, glyph_id, sound_id) = (
        slots.effective_bigpicture_pack().map(str::to_owned),
        slots.effective_glyph_pack().map(str::to_owned),
        slots.effective_sound_pack().map(str::to_owned),
    );
    let (installed, bp_pack, glyph_target, sound_source, ambient_track) = backend
        .spawn_blocking(move || {
            let loaded: Vec<LoadedDesktopPack> = dir_ids
                .iter()
                .filter_map(|id| load_installed_pack(&packs_root, id))
                .collect();
            let installed = loaded
                .iter()
                .filter(|p| {
                    p.manifest
                        .targets
                        .contains(&irori_packs::PackTarget::Bigpicture)
                })
                .map(|p| InstalledPackSummary {
                    id: p.manifest.id.clone(),
                    name: p.manifest.localized_name(&lang).to_owned(),
                    dir: p.dir.clone(),
                })
                .collect();
            let find = |id: &str| loaded.iter().find(|p| p.manifest.id == id);
            let bp_pack = bp_id.as_deref().and_then(find).cloned();
            let glyph_target = glyph_id
                .as_deref()
                .and_then(find)
                .map(|p| (p.manifest.id.clone(), p.dir.clone()));
            let sound_source =
                sound_id
                    .as_deref()
                    .and_then(find)
                    .map(|p| PackSoundSource::InstalledPack {
                        pack_id: p.manifest.id.clone(),
                        pack_dir: p.dir.clone(),
                    });
            let ambient = sound_id
                .as_deref()
                .or(bp_id.as_deref())
                .and_then(find)
                .and_then(|p| {
                    PackAmbientTrack::discover(
                        &p.manifest.id,
                        &p.dir,
                        false,
                        p.manifest.localized_name(&lang).to_owned(),
                    )
                    .ok()
                    .flatten()
                });
            (installed, bp_pack, glyph_target, sound_source, ambient)
        })
        .await
        .map_err(|e| anyhow::anyhow!("loading Big Picture pack assets failed: {e}"))?;
    let glyph_cache = if let Some((id, dir)) = glyph_target {
        match GlyphPackCache::load_from_pack_dir(id, &dir).await {
            Ok(c) if !c.is_empty() => Some(c),
            Ok(_) => None,
            Err(e) => {
                tracing::warn!("ignoring invalid glyph pack: {e:#}");
                None
            }
        }
    } else {
        None
    };
    Ok(LoadedBpAssets {
        installed,
        bp_pack,
        glyph_cache,
        sound_source,
        ambient_track,
    })
}

/// Resolve a [`ResolvedBpPack`] from a [`LoadedDesktopPack`], logging any error.
pub fn resolve_bp_pack_from_loaded(
    loaded: &LoadedDesktopPack,
    base_colors: Colors,
    app: &AppSettings,
    overrides: &BpUserOverrides,
    system_dark: bool,
    game_art_accent: Option<Rgb>,
) -> Option<ResolvedBpPack> {
    match ResolvedBpPack::from_manifest(
        &loaded.manifest,
        base_colors,
        &app.big_picture,
        overrides,
        Some(system_dark),
        game_art_accent,
    ) {
        Ok(resolved) => Some(resolved),
        Err(e) => {
            tracing::warn!(pack_id = %loaded.manifest.id, "resolving Big Picture pack failed: {e:#}");
            None
        }
    }
}

/// Persist one Big Picture pack slot change and flush sound pack caches.
pub fn apply_bp_pack_slot_change(row: BpPacksRow, next_id: Option<String>, cx: &mut App) {
    let mut slots = models(cx).settings.read(cx).app.ui.pack_slots.clone();
    match row {
        BpPacksRow::Imported => return,
        BpPacksRow::BigPictureSlot => slots.bigpicture_pack = next_id,
        BpPacksRow::GlyphSlot => slots.glyph_pack = next_id,
        BpPacksRow::SoundSlot => slots.sound_pack = next_id,
        BpPacksRow::ResetSlots => slots = PackSlotsPrefs::default(),
    }
    irori_ui::backend(cx)
        .settings
        .update_app(move |app| app.ui.pack_slots = slots);
    irori_ui::hooks::addons::pack_apply_callbacks(cx).invalidate_sounds();
    nav_sound_pack::invalidate_sound_pack_cache();
}

#[cfg(test)]
#[path = "pack_runtime_tests.rs"]
mod tests;
