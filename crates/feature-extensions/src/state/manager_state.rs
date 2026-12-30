//! Headless state for installed declarative packs, 6-slot `PackSlotsPrefs`
//! resolution, `--safe-mode`/`--pack-dev` banner indicators, safe uninstall
//! confirmation, and `ValidationReport` auto-fix plans.

use std::collections::BTreeMap;
use std::path::PathBuf;

use irori_packs::{
    DiagnosticFix, DiagnosticSeverity, DiscoveredAssets, InstalledPack, PackDiagnostic,
    PackManifest, PackTarget, PreviewMode, ValidationReport, clear_orphaned_pack_refs,
};
use irori_settings_schema::settings::PackSlotsPrefs;

/// One of the 6 configurable declarative pack slots in [`PackSlotsPrefs`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PackSlotKind {
    Primary,
    Desktop,
    BigPicture,
    Icon,
    Glyph,
    Sound,
}

impl PackSlotKind {
    pub const ALL: [Self; 6] = [
        Self::Primary,
        Self::Desktop,
        Self::BigPicture,
        Self::Icon,
        Self::Glyph,
        Self::Sound,
    ];

    pub fn id_str(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Desktop => "desktop",
            Self::BigPicture => "bigpicture",
            Self::Icon => "icon",
            Self::Glyph => "glyph",
            Self::Sound => "sound",
        }
    }

    /// Explicit pack ID configured directly on this slot (without fallback).
    pub fn explicit(self, prefs: &PackSlotsPrefs) -> Option<&str> {
        let raw = match self {
            Self::Primary => prefs.primary_pack.as_deref(),
            Self::Desktop => prefs.desktop_pack.as_deref(),
            Self::BigPicture => prefs.bigpicture_pack.as_deref(),
            Self::Icon => prefs.icon_pack.as_deref(),
            Self::Glyph => prefs.glyph_pack.as_deref(),
            Self::Sound => prefs.sound_pack.as_deref(),
        };
        raw.map(str::trim).filter(|s| !s.is_empty())
    }

    /// Effective pack ID resolved for this slot (falling back to `primary_pack`
    /// for specific slots).
    pub fn effective(self, prefs: &PackSlotsPrefs) -> Option<&str> {
        match self {
            Self::Primary => self.explicit(prefs),
            Self::Desktop => prefs.effective_desktop_pack(),
            Self::BigPicture => prefs.effective_bigpicture_pack(),
            Self::Icon => prefs.effective_icon_pack(),
            Self::Glyph => prefs.effective_glyph_pack(),
            Self::Sound => prefs.effective_sound_pack(),
        }
    }

    /// True when this slot has no explicit override and inherits `primary_pack`.
    pub fn is_inherited(self, prefs: &PackSlotsPrefs) -> bool {
        self != Self::Primary && self.explicit(prefs).is_none() && self.effective(prefs).is_some()
    }

    /// Assign or clear this slot in `prefs`.
    pub fn set(self, prefs: &mut PackSlotsPrefs, pack_id: Option<String>) {
        let cleaned = pack_id
            .map(|id| id.trim().to_string())
            .filter(|id| !id.is_empty());
        match self {
            Self::Primary => prefs.primary_pack = cleaned,
            Self::Desktop => prefs.desktop_pack = cleaned,
            Self::BigPicture => prefs.bigpicture_pack = cleaned,
            Self::Icon => prefs.icon_pack = cleaned,
            Self::Glyph => prefs.glyph_pack = cleaned,
            Self::Sound => prefs.sound_pack = cleaned,
        }
    }
}

/// Asset capabilities discovered for an installed pack off the UI thread.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackAssetFlags {
    pub has_desktop_theme: bool,
    pub has_bigpicture_theme: bool,
    pub has_icons: bool,
    pub has_glyphs: bool,
    pub has_sounds: bool,
    pub has_wallpaper: bool,
    pub has_fonts: bool,
}

impl PackAssetFlags {
    pub fn from_manifest_and_assets(
        manifest: &PackManifest,
        discovered: &DiscoveredAssets,
    ) -> Self {
        Self {
            has_desktop_theme: manifest.seed.is_some()
                || manifest.desktop.is_some()
                || manifest.targets.contains(&PackTarget::Desktop),
            has_bigpicture_theme: manifest.seed.is_some()
                || manifest.bigpicture.is_some()
                || manifest.targets.contains(&PackTarget::Bigpicture),
            has_icons: !discovered.icons.is_empty(),
            has_glyphs: discovered.has_glyphs(),
            has_sounds: discovered.sounds.has_any(),
            has_wallpaper: discovered.wallpaper.is_some(),
            has_fonts: !discovered.fonts.is_empty() || !manifest.assets.fonts.is_empty(),
        }
    }

    /// Whether a pack with these asset flags is compatible with `slot`.
    pub fn supports_slot(&self, slot: PackSlotKind) -> bool {
        match slot {
            PackSlotKind::Primary => true,
            PackSlotKind::Desktop => self.has_desktop_theme || self.has_wallpaper || self.has_fonts,
            PackSlotKind::BigPicture => {
                self.has_bigpicture_theme || self.has_wallpaper || self.has_fonts
            }
            PackSlotKind::Icon => self.has_icons,
            PackSlotKind::Glyph => self.has_glyphs,
            PackSlotKind::Sound => self.has_sounds,
        }
    }
}

/// Pure snapshot of resolved effective pack IDs per slot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EffectiveSlotsSnapshot {
    pub desktop_pack: Option<String>,
    pub bigpicture_pack: Option<String>,
    pub icon_pack: Option<String>,
    pub glyph_pack: Option<String>,
    pub sound_pack: Option<String>,
}

impl EffectiveSlotsSnapshot {
    pub fn from_prefs(prefs: &PackSlotsPrefs) -> Self {
        Self {
            desktop_pack: prefs.effective_desktop_pack().map(str::to_owned),
            bigpicture_pack: prefs.effective_bigpicture_pack().map(str::to_owned),
            icon_pack: prefs.effective_icon_pack().map(str::to_owned),
            glyph_pack: prefs.effective_glyph_pack().map(str::to_owned),
            sound_pack: prefs.effective_sound_pack().map(str::to_owned),
        }
    }
}

/// Pending destructive pack uninstall target awaiting explicit user confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingPackUninstall {
    pub id: String,
    pub name: String,
}

/// Active pack validation diagnostics opened in the packs settings panel.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveDiagnostics {
    pub pack_id: String,
    pub pack_name: String,
    pub pack_dir: PathBuf,
    pub can_apply_fixes: bool,
    pub report: ValidationReport,
}

/// Summary of a planned 1-click auto-fix batch for a pack's `ValidationReport`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AutoFixPlan {
    pub pack_id: String,
    pub fixable_count: usize,
}

/// Count diagnostics in `report` carrying a [`DiagnosticFix::ReplaceColor`] auto-fix.
pub fn fixable_diagnostic_count(report: &ValidationReport) -> usize {
    report
        .diagnostics
        .iter()
        .filter(|d| matches!(d.fix, Some(DiagnosticFix::ReplaceColor { .. })))
        .count()
}

/// Parse `--pack-dev <dir>` (or `--pack-dev=<dir>`) from CLI arguments.
pub fn parse_pack_dev_flag_from_args<I: IntoIterator<Item = String>>(args: I) -> Option<PathBuf> {
    let mut pack_dev = None;
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        if arg == "--pack-dev" {
            pack_dev = it
                .next()
                .filter(|p| !p.trim().is_empty())
                .map(PathBuf::from);
        } else if let Some(val) = arg.strip_prefix("--pack-dev=")
            && !val.trim().is_empty()
        {
            pack_dev = Some(PathBuf::from(val));
        }
    }
    pack_dev
}

/// Headless state container for the 6-slot declarative pack picker and
/// `ValidationReport` diagnostics panel.
#[derive(Debug, Clone, Default)]
pub struct ManagerState {
    pub safe_mode: bool,
    pub pack_dev_dir: Option<PathBuf>,
    pub installed_packs: Vec<InstalledPack>,
    pub pack_assets: BTreeMap<String, PackAssetFlags>,
    pub slots: PackSlotsPrefs,
    pub saved_slots: PackSlotsPrefs,
    pub preview_mode: PreviewMode,
    pub pending_uninstall: Option<PendingPackUninstall>,
    pub active_diagnostics: Option<ActiveDiagnostics>,
}

impl ManagerState {
    pub fn effective_slots(&self) -> EffectiveSlotsSnapshot {
        EffectiveSlotsSnapshot::from_prefs(&self.slots)
    }

    pub fn pack_manifest(&self, pack_id: &str) -> Option<&PackManifest> {
        self.installed_packs
            .iter()
            .find(|p| p.manifest.id == pack_id)
            .map(|p| &p.manifest)
    }

    pub fn pack_by_id(&self, pack_id: &str) -> Option<&InstalledPack> {
        self.installed_packs
            .iter()
            .find(|p| p.manifest.id == pack_id)
    }

    /// Return installed packs compatible with `slot`.
    pub fn eligible_packs_for_slot(&self, slot: PackSlotKind) -> Vec<&InstalledPack> {
        self.installed_packs
            .iter()
            .filter(|pack| match self.pack_assets.get(&pack.manifest.id) {
                Some(flags) => flags.supports_slot(slot),
                None => match slot {
                    PackSlotKind::Primary => true,
                    PackSlotKind::Desktop => {
                        pack.manifest.seed.is_some()
                            || pack.manifest.desktop.is_some()
                            || pack.manifest.targets.contains(&PackTarget::Desktop)
                    }
                    PackSlotKind::BigPicture => {
                        pack.manifest.seed.is_some()
                            || pack.manifest.bigpicture.is_some()
                            || pack.manifest.targets.contains(&PackTarget::Bigpicture)
                    }
                    PackSlotKind::Icon | PackSlotKind::Glyph | PackSlotKind::Sound => true,
                },
            })
            .collect()
    }

    /// Whether `--pack-dev` or an active `PreviewMode::DevWatch` session is active.
    pub fn has_dev_indicator(&self) -> bool {
        self.effective_pack_dev_dir().is_some()
    }

    /// Effective `--pack-dev` path (CLI flag or active `PreviewMode::DevWatch`).
    pub fn effective_pack_dev_dir(&self) -> Option<&PathBuf> {
        self.pack_dev_dir
            .as_ref()
            .or_else(|| self.preview_mode.dev_watch().map(|d| &d.dir))
    }

    /// Assign or clear a single slot in `self.slots`.
    pub fn set_slot(&mut self, slot: PackSlotKind, pack_id: Option<String>) {
        slot.set(&mut self.slots, pack_id);
    }

    /// Clear a single slot override back to default / primary inheritance.
    pub fn reset_slot(&mut self, slot: PackSlotKind) {
        slot.set(&mut self.slots, None);
    }

    /// Reset all 6 pack slots back to Irori defaults.
    pub fn reset_all_slots(&mut self) {
        self.slots.clear();
    }

    /// True when working `slots` differ from `saved_slots`.
    pub fn is_slots_dirty(&self) -> bool {
        self.slots != self.saved_slots
    }

    /// True when at least one slot in `slots` has an active pack assigned.
    pub fn has_any_slot_assigned(&self) -> bool {
        !self.slots.is_empty()
    }

    /// True when `pack_id` is actively assigned to any effective slot.
    pub fn is_pack_active(&self, pack_id: &str) -> bool {
        PackSlotKind::ALL
            .into_iter()
            .any(|slot| slot.effective(&self.slots) == Some(pack_id))
    }

    /// Sync both `slots` and `saved_slots` to persisted `prefs`.
    pub fn sync_saved_slots(&mut self, prefs: PackSlotsPrefs) {
        self.slots = prefs.clone();
        self.saved_slots = prefs;
    }

    /// Mark current `slots` as saved.
    pub fn mark_slots_saved(&mut self) {
        self.saved_slots = self.slots.clone();
    }

    /// Sync working slots from `AppSettings`; returns `true` if changed.
    pub fn sync_from_settings(&mut self, pack_slots: &PackSlotsPrefs) -> bool {
        if &self.slots != pack_slots {
            self.sync_saved_slots(pack_slots.clone());
            true
        } else {
            false
        }
    }

    /// Stage a pack for safe uninstall confirmation.
    pub fn request_uninstall_pack(&mut self, id: impl Into<String>, name: impl Into<String>) {
        self.pending_uninstall = Some(PendingPackUninstall {
            id: id.into(),
            name: name.into(),
        });
    }

    pub fn cancel_uninstall(&mut self) {
        self.pending_uninstall = None;
    }

    pub fn take_pending_uninstall(&mut self) -> Option<PendingPackUninstall> {
        self.pending_uninstall.take()
    }

    /// Update active `ValidationReport` diagnostics for a pack.
    pub fn set_active_diagnostics(
        &mut self,
        pack_id: impl Into<String>,
        pack_name: impl Into<String>,
        pack_dir: PathBuf,
        can_apply_fixes: bool,
        report: ValidationReport,
    ) {
        self.active_diagnostics = Some(ActiveDiagnostics {
            pack_id: pack_id.into(),
            pack_name: pack_name.into(),
            pack_dir,
            can_apply_fixes,
            report,
        });
    }

    pub fn clear_active_diagnostics(&mut self) {
        self.active_diagnostics = None;
    }

    /// Build an [`AutoFixPlan`] from `active_diagnostics`, counting only
    /// `DiagnosticFix::ReplaceColor` entries.
    pub fn auto_fix_plan(&self) -> Option<AutoFixPlan> {
        let active = self.active_diagnostics.as_ref()?;
        if !active.can_apply_fixes {
            return None;
        }
        Some(AutoFixPlan {
            pack_id: active.pack_id.clone(),
            fixable_count: fixable_diagnostic_count(&active.report),
        })
    }

    /// Remove a pack from in-memory state and scrub orphaned references from `slots`.
    pub fn remove_pack_from_state(&mut self, pack_id: &str) {
        self.installed_packs.retain(|p| p.manifest.id != pack_id);
        self.pack_assets.remove(pack_id);
        clear_orphaned_pack_refs(&mut self.slots, pack_id);
        clear_orphaned_pack_refs(&mut self.saved_slots, pack_id);
        if self
            .active_diagnostics
            .as_ref()
            .is_some_and(|d| d.pack_id == pack_id)
        {
            self.active_diagnostics = None;
        }
    }
}

/// Compact diagnostic summary rendered for an installed or local pack.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiagnosticsPanelState {
    pub error_count: usize,
    pub warning_count: usize,
    pub fixable_count: usize,
}

/// Diagnostics partitioned by severity alongside their summary counts.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupedDiagnostics<'a> {
    pub errors: Vec<&'a PackDiagnostic>,
    pub warnings: Vec<&'a PackDiagnostic>,
    pub summary: DiagnosticsPanelState,
}

/// Outcome of applying `DiagnosticFix::ReplaceColor` fixes off the UI thread.
#[derive(Debug, Clone, PartialEq)]
pub struct PackFixOutcome {
    pub fixed_count: usize,
    pub updated_report: ValidationReport,
}

/// Outcome of importing a local `.zip` archive or pack folder.
#[derive(Debug, Clone)]
pub enum LocalPackImportOutcome {
    Installed(Box<InstalledPack>),
    NeedsFixes {
        pack_id: String,
        pack_name: String,
        pack_dir: PathBuf,
        can_apply_fixes: bool,
        report: ValidationReport,
    },
}

/// Return `true` when `diag` carries a [`DiagnosticFix::ReplaceColor`] repair.
pub fn is_auto_fixable(diag: &PackDiagnostic) -> bool {
    matches!(diag.fix, Some(DiagnosticFix::ReplaceColor { .. }))
}

/// Count how many diagnostics carry an applicable `ReplaceColor` auto-fix.
pub fn count_auto_fixes(diagnostics: &[PackDiagnostic]) -> usize {
    diagnostics.iter().filter(|d| is_auto_fixable(d)).count()
}

/// Summarize error, warning, and auto-fixable diagnostic counts from `report`.
pub fn summarize_report(report: &ValidationReport) -> DiagnosticsPanelState {
    let mut state = DiagnosticsPanelState::default();
    for diag in &report.diagnostics {
        match diag.severity {
            DiagnosticSeverity::Error => state.error_count += 1,
            DiagnosticSeverity::Warning => state.warning_count += 1,
        }
        if is_auto_fixable(diag) {
            state.fixable_count += 1;
        }
    }
    state
}

/// Partition `diagnostics` into `Error` and `Warning` buckets.
pub fn group_diagnostics(diagnostics: &[PackDiagnostic]) -> GroupedDiagnostics<'_> {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut fixable_count = 0;
    for diag in diagnostics {
        match diag.severity {
            DiagnosticSeverity::Error => errors.push(diag),
            DiagnosticSeverity::Warning => warnings.push(diag),
        }
        if is_auto_fixable(diag) {
            fixable_count += 1;
        }
    }
    let summary = DiagnosticsPanelState {
        error_count: errors.len(),
        warning_count: warnings.len(),
        fixable_count,
    };
    GroupedDiagnostics {
        errors,
        warnings,
        summary,
    }
}

/// Format a measured vs required WCAG contrast ratio pair (`"2.10:1 / 4.5:1"`).
pub fn format_contrast_ratio(measured: f64, required: f64) -> String {
    format!("{measured:.2}:1 / {required:.1}:1")
}

/// Extract `(old_hex, new_hex)` when `diag` carries a `ReplaceColor` fix.
pub fn replace_color_preview(diag: &PackDiagnostic) -> Option<(&str, &str)> {
    match diag.fix.as_ref()? {
        DiagnosticFix::ReplaceColor {
            old_value,
            new_value,
            ..
        } => Some((old_value.as_str(), new_value.as_str())),
    }
}

pub(crate) fn needs_fixes_outcome(
    path: PathBuf,
    can_apply_fixes: bool,
    report: ValidationReport,
) -> LocalPackImportOutcome {
    let fallback_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("pack")
        .to_string();
    let pack_id = report
        .pack_id
        .clone()
        .unwrap_or_else(|| fallback_name.clone());
    LocalPackImportOutcome::NeedsFixes {
        pack_id,
        pack_name: fallback_name,
        pack_dir: path,
        can_apply_fixes,
        report,
    }
}

/// Format a non-zero badge count string (`None` when `count == 0`).
pub fn non_zero_count_badge(count: usize) -> Option<String> {
    (count > 0).then(|| count.to_string())
}

#[cfg(test)]
#[path = "manager_state_tests.rs"]
mod tests;
