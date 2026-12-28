//! Shared Big Picture declarative pack runtime (`ResolvedBpPack`,
//! `GlyphPackCache`, `nav_sound_pack`, `PackAmbientController`),
//! `bigpicture_shelf` extension slot composition, and 10-foot Packs pane UI
//! primitives consumed by `irori-bigpicture`.

mod choices;
mod cover;
pub use cover::CoverFrame;
mod ui;

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{AnyView, App, SharedString, Window};
use irori_core::settings::PackSlotsPrefs;
use irori_core::{AppSettings, GameInfo};
use irori_packs::composition::{PackComposition, PackSlotKind};
use irori_packs::{TrialCompareView, composition::PreviewStamp};
use irori_services::{Backend, CategoryIndex, LibrarySnapshot, UserData};
use irori_ui::ambient_media;
use irori_ui::gamepad::GamepadInput;
use irori_ui::hooks::AddonBpShelf;
use irori_ui::i18n::t;
use irori_ui::models;
type VisualAssets = (
    Option<irori_ui::pack_theme::media::Wallpaper>,
    irori_packs::typeface::Request,
);
use irori_ui::pack_theme::{LoadedDesktopPack, PreparedPack};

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

mod regions;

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
    pub loaded: PreparedPack,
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
    pub configurable: bool,
    pub id: String,
    pub name: String,
    pub dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PackSyncKey {
    slots: PackSlotsPrefs,
    preview: PreviewStamp,
    language: String,
    inventory_rev: u64,
    suppressed: bool,
}

// Desktop and icon assignments have no effect on the controller surface.
fn bp_slots(slots: &PackSlotsPrefs) -> PackSlotsPrefs {
    PackSlotsPrefs {
        primary_pack: slots.primary_pack.clone(),
        bigpicture_pack: slots.bigpicture_pack.clone(),
        glyph_pack: slots.glyph_pack.clone(),
        sound_pack: slots.sound_pack.clone(),
        ..Default::default()
    }
}

/// Controller-navigable row inside Big Picture's 10-foot Packs pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BpPacksRow {
    BigPictureSlot,
    GlyphSlot,
    SoundSlot,
    ResetSlots,
    Customize,
}

/// High-level action produced by [`BpPacksRuntime::handle_pane_input`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacksPaneAction {
    Moved,
    Activated,
    SwitchToSettings,
    Close,
    Ignored,
}

/// Decoded Big Picture pack assets returned from the off-thread loader.
#[derive(Clone)]
pub struct LoadedBpAssets {
    pub installed: Vec<InstalledPackSummary>,
    pub bp_pack: Option<PreparedPack>,
    pub glyph_cache: Option<Arc<GlyphPackCache>>,
    pub sound_source: Option<PackSoundSource>,
    pub ambient_track: Option<PackAmbientTrack>,
    pub is_trial: bool,
}

/// Per-view runtime state coordinating Big Picture packs, glyphs, sound packs,
/// pack ambient BGM, embedded `bp_packs_panel`, `trial_bar`, and extension
/// shelves.
#[derive(Default)]
pub struct BpPacksRuntime {
    pub pack_ambient: PackAmbientController,
    choices: choices::PaneChoices,
    sync_key: Option<PackSyncKey>,
    pub load_gen: u64,
    pub installed: Vec<InstalledPackSummary>,
    pub bp_packs_panel: Option<AnyView>,
    pub bp_trial_bar: Option<AnyView>,
    trial_bar_rev: Option<(PreviewStamp, bool)>,
    comparison: Option<Comparison>,
    active_glyphs: Option<Arc<GlyphPackCache>>,
    active_visuals: Option<VisualAssets>,
    pub ext_shelves: Vec<ExtensionShelfData>,
}

/// Decision returned by [`BpPacksRuntime::prepare_sync`].
pub enum PackSyncAction {
    Unchanged,
    Suppressed,
    Compare(Box<LoadedBpAssets>),
    Load {
        generation: u64,
        glyphs: Option<Arc<GlyphPackCache>>,
        visuals: Option<VisualAssets>,
    },
}

impl BpPacksRuntime {
    /// Whether Big Picture should show the Packs pane tab in Appearance.
    pub fn show_packs_tab(&self, cx: &App) -> bool {
        irori_ui::hooks::addons::has_addons(cx)
            || !self.installed.is_empty()
            || self.bp_trial_bar.is_some()
            || !models(cx).settings.read(cx).app.ui.pack_slots.is_empty()
    }

    /// Force the next sync pass to reload pack assets.
    pub fn invalidate_sync(&mut self) {
        self.sync_key = None;
    }

    /// Update `bp_trial_bar` and decide whether pack assets need reloading.
    pub fn prepare_sync(&mut self, window: &mut Window, cx: &mut App) -> PackSyncAction {
        pack_ambient::ensure_ambient_media_stop_hook_registered();
        let suppressed = is_addons_suppressed(cx);
        let packs = &irori_ui::backend(cx).packs;
        let preview = packs.preview_stamp();
        if self.trial_bar_rev != Some((preview, suppressed)) {
            self.trial_bar_rev = Some((preview, suppressed));
            self.bp_trial_bar = (!suppressed)
                .then(|| irori_ui::hooks::addons::trial_bar_view(window, cx))
                .flatten();
        }
        let slots = bp_slots(&models(cx).settings.read(cx).app.ui.pack_slots);
        let key = PackSyncKey {
            slots,
            preview,
            language: irori_ui::i18n::language(),
            inventory_rev: packs.composition_revision(),
            suppressed,
        };
        self.next_action(key)
    }

    fn next_action(&mut self, key: PackSyncKey) -> PackSyncAction {
        if self.sync_key.as_ref() == Some(&key) {
            return PackSyncAction::Unchanged;
        }
        let suppressed = key.suppressed;
        let cached = self.sync_key.as_ref().and_then(|old| {
            if suppressed
                || old.suppressed
                || key.inventory_rev != old.inventory_rev
                || key.slots != old.slots
                || key.language != old.language
            {
                return None;
            }
            match (old.preview, key.preview) {
                (PreviewStamp::Trial(a, _), PreviewStamp::Trial(b, side)) if a == b => {
                    Some(self.comparison.as_ref()?.side(side).clone())
                }
                _ => None,
            }
        });
        let reusable = self.sync_key.as_ref().filter(|old| {
            !old.suppressed
                && !suppressed
                && old.preview == key.preview
                && old.inventory_rev == key.inventory_rev
        });
        if reusable
            .is_none_or(|old| old.slots.effective_glyph_pack() != key.slots.effective_glyph_pack())
        {
            self.active_glyphs = None;
        }
        if reusable.is_none_or(|old| {
            old.slots.effective_bigpicture_pack() != key.slots.effective_bigpicture_pack()
        }) {
            self.active_visuals = None;
        }
        self.sync_key = Some(key);
        self.load_gen = self.load_gen.wrapping_add(1);
        if let Some(cached) = cached {
            return PackSyncAction::Compare(Box::new(cached));
        }
        self.comparison = None;
        if suppressed {
            PackSyncAction::Suppressed
        } else {
            PackSyncAction::Load {
                generation: self.load_gen,
                glyphs: self.active_glyphs.clone(),
                visuals: self.active_visuals.clone(),
            }
        }
    }

    /// Resolve a completed worker response against the latest epoch, even
    /// when an input event arrived before the next GPUI paint.
    pub fn accept(
        &mut self,
        generation: u64,
        prepared: PreparedPacks,
        cx: &App,
    ) -> Option<LoadedBpAssets> {
        let key = self.sync_key.as_ref()?;
        let packs = &irori_ui::backend(cx).packs;
        if generation != self.load_gen
            || is_addons_suppressed(cx)
            || packs.composition_revision() != key.inventory_rev
            || packs.preview_stamp() != key.preview
            || key.slots != bp_slots(&irori_ui::backend(cx).settings.app().ui.pack_slots)
        {
            return None;
        }
        match prepared {
            PreparedPacks::Single(assets) => Some(*assets),
            PreparedPacks::Trial(pair) => {
                let PreviewStamp::Trial(_, side) = key.preview else {
                    return None;
                };
                let loaded = pair.side(side).clone();
                self.comparison = Some(*pair);
                Some(loaded)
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
        self.active_visuals = assets
            .bp_pack
            .as_ref()
            .map(|p| (p.media.clone(), p.font.clone()));
        self.active_glyphs = assets.glyph_cache.clone();
        glyphs::set_active_glyph_pack(assets.glyph_cache);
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
        irori_ui::pack_theme::fonts::apply(assets.bp_pack.as_ref(), true, cx);
        let loaded = assets.bp_pack?;
        let base = Colors::base(cx);
        let is_dark = cx.theme().is_dark();
        let app = models(cx).settings.read(cx).app.clone();
        let resolved = resolve_bp_pack_from_loaded(&loaded, base, &app, overrides, is_dark, None)?;
        Some(ActiveBpPack {
            loaded,
            is_trial: assets.is_trial,
            resolved,
        })
    }

    /// Zero-fade teardown of pack ambient, nav sound caches, and glyph caches.
    pub fn teardown(&mut self, cx: &mut App) {
        irori_ui::pack_theme::fonts::apply(None, true, cx);
        self.active_visuals = None;
        self.active_glyphs = None;
        self.comparison = None;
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

    fn pane_rows(&self, slots: &PackSlotsPrefs) -> Vec<BpPacksRow> {
        let can_reset = slots.bigpicture_pack.is_some()
            || slots.glyph_pack.is_some()
            || slots.sound_pack.is_some();
        let mut rows = packs_pane_rows(can_reset);
        if let Some(id) = slots.effective_bigpicture_pack()
            && self.installed.iter().any(|p| p.id == id && p.configurable)
        {
            rows.push(BpPacksRow::Customize);
        }
        rows
    }

    /// Opening the editor never cycles or resets a slot.
    pub fn customize_row(&self, ix: usize, window: &mut Window, cx: &mut App) -> bool {
        if is_addons_suppressed(cx) {
            return false;
        }
        let slots = &models(cx).settings.read(cx).app.ui.pack_slots;
        if self.pane_rows(slots).get(ix) != Some(&BpPacksRow::Customize) {
            return false;
        }
        let Some(id) = slots.effective_bigpicture_pack().map(str::to_owned) else {
            return false;
        };
        if let Some(open) = cx
            .try_global::<irori_ui::hooks::Hooks>()
            .and_then(|h| h.addons.customize_pack)
        {
            open(id, Some(ui::customization_hints), window, cx);
        }
        true
    }

    /// Cycle or reset one controller row in the 10-foot Packs pane.
    pub fn activate_row(&mut self, ix: usize, delta: isize, cx: &mut App) -> bool {
        let slots = bp_slots(&models(cx).settings.read(cx).app.ui.pack_slots);
        let rows = self.pane_rows(&slots);
        let Some(&row) = rows.get(ix) else {
            return false;
        };
        let slot = match row {
            BpPacksRow::BigPictureSlot => Some(PackSlotKind::BigPicture),
            BpPacksRow::GlyphSlot => Some(PackSlotKind::Glyph),
            BpPacksRow::SoundSlot => Some(PackSlotKind::Sound),
            BpPacksRow::ResetSlots => None,
            BpPacksRow::Customize => return false,
        };
        if is_addons_suppressed(cx) {
            return false;
        }
        let next = if let Some(slot) = slot {
            self.choices.request(cx);
            let Some(choices) = self.choices.get() else {
                return false;
            };
            cycle_pack_slot(&choices.ids(slot), slot.explicit(&slots), delta)
        } else {
            None
        };
        apply_bp_pack_slot_change(row, next, cx);
        self.invalidate_sync();
        true
    }

    /// Process one controller input inside the 10-foot Packs pane.
    pub fn handle_pane_input(
        &mut self,
        ix: &mut usize,
        input: GamepadInput,
        cx: &mut App,
    ) -> PacksPaneAction {
        let len = self
            .pane_rows(&models(cx).settings.read(cx).app.ui.pack_slots)
            .len();
        if *ix >= len {
            *ix = len.saturating_sub(1);
            return PacksPaneAction::Moved;
        }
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
            GamepadInput::Left if self.activate_row(*ix, -1, cx) => PacksPaneAction::Activated,
            GamepadInput::Right | GamepadInput::Confirm | GamepadInput::Alt
                if self.activate_row(*ix, 1, cx) =>
            {
                PacksPaneAction::Activated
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

pub struct Comparison {
    trial: LoadedBpAssets,
    original: LoadedBpAssets,
}

impl Comparison {
    fn side(&self, side: TrialCompareView) -> &LoadedBpAssets {
        match side {
            TrialCompareView::Trial => &self.trial,
            TrialCompareView::Original => &self.original,
        }
    }
}

pub enum PreparedPacks {
    Single(Box<LoadedBpAssets>),
    Trial(Box<Comparison>),
}

mod load;
#[cfg(test)]
use load::load_bp_pack_assets;
pub use load::prepare_bp_packs;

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
        Ok(mut resolved) => {
            regions::apply(&mut resolved, &loaded.manifest, &app.ui, overrides);
            Some(resolved)
        }
        Err(e) => {
            tracing::warn!(pack_id = %loaded.manifest.id, "resolving Big Picture pack failed: {e:#}");
            None
        }
    }
}

/// Persist one Big Picture pack slot change and flush sound pack caches.
pub fn apply_bp_pack_slot_change(row: BpPacksRow, next_id: Option<String>, cx: &mut App) {
    irori_ui::backend(cx).settings.update_app(move |app| {
        let slots = &mut app.ui.pack_slots;
        match row {
            BpPacksRow::BigPictureSlot => slots.bigpicture_pack = next_id,
            BpPacksRow::GlyphSlot => slots.glyph_pack = next_id,
            BpPacksRow::SoundSlot => slots.sound_pack = next_id,
            BpPacksRow::Customize => (),
            BpPacksRow::ResetSlots => {
                slots.bigpicture_pack = None;
                slots.glyph_pack = None;
                slots.sound_pack = None;
            }
        }
    });
    // apply_loaded swaps the audio cache only after resolving a new source.
}

#[cfg(test)]
#[path = "pack_runtime_tests.rs"]
mod tests;
