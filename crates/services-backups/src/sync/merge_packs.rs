//! Additive v1 Library Sync for declarative pack-slot selections
//! (`primaryPack`, `desktopPack`, `bigpicturePack`, `iconPack`, `glyphPack`,
//! `soundPack`).
//!
//! Guarantees:
//! - Strictly additive on sync `VERSION = 1` (`#[serde(default)]` fields).
//! - Completely ignored when [`Scope::PlaytimeOnly`] is active.
//! - Filters out purely local packs (`local.*`) so draft packs never leave
//!   this machine or overwrite remote Hub selections.
//! - Preserves a device's local fallback pack until a remote Hub pack is
//!   downloaded and verified online.
//! - Strictly excludes extension JS bundles, `grants.json`, and `secrets.json`
//!   from sync payloads and merges.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{Conflict, ConflictField, Dating, Lww, Millis, Scope, set, take};

/// The 6 portable declarative pack-slot keys matching `PackSlotsPrefs`
/// (`camelCase` JSON keys).
pub const PACK_SLOT_KEYS: [&str; 6] = [
    "primaryPack",
    "desktopPack",
    "bigpicturePack",
    "iconPack",
    "glyphPack",
    "soundPack",
];

/// Strongly typed declarative pack slot key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PackSlotKey {
    PrimaryPack,
    DesktopPack,
    BigpicturePack,
    IconPack,
    GlyphPack,
    SoundPack,
}

impl PackSlotKey {
    /// All 6 pack slots in canonical order.
    pub const ALL: [Self; 6] = [
        Self::PrimaryPack,
        Self::DesktopPack,
        Self::BigpicturePack,
        Self::IconPack,
        Self::GlyphPack,
        Self::SoundPack,
    ];

    /// Canonical `camelCase` JSON key matching `PackSlotsPrefs`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PrimaryPack => "primaryPack",
            Self::DesktopPack => "desktopPack",
            Self::BigpicturePack => "bigpicturePack",
            Self::IconPack => "iconPack",
            Self::GlyphPack => "glyphPack",
            Self::SoundPack => "soundPack",
        }
    }

    /// Parse a canonical `camelCase` slot key.
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "primaryPack" => Some(Self::PrimaryPack),
            "desktopPack" => Some(Self::DesktopPack),
            "bigpicturePack" => Some(Self::BigpicturePack),
            "iconPack" => Some(Self::IconPack),
            "glyphPack" => Some(Self::GlyphPack),
            "soundPack" => Some(Self::SoundPack),
            _ => None,
        }
    }
}

/// Additive v1 declarative pack-slot preferences synced across devices.
///
/// Field names match `PackSlotsPrefs` (`camelCase`): `primaryPack`,
/// `desktopPack`, `bigpicturePack`, `iconPack`, `glyphPack`, `soundPack`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncedPackSlots {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_pack: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_pack: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bigpicture_pack: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_pack: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glyph_pack: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound_pack: Option<String>,
}

impl SyncedPackSlots {
    /// Read one slot by [`PackSlotKey`].
    pub fn get(&self, slot: PackSlotKey) -> Option<&str> {
        match slot {
            PackSlotKey::PrimaryPack => self.primary_pack.as_deref(),
            PackSlotKey::DesktopPack => self.desktop_pack.as_deref(),
            PackSlotKey::BigpicturePack => self.bigpicture_pack.as_deref(),
            PackSlotKey::IconPack => self.icon_pack.as_deref(),
            PackSlotKey::GlyphPack => self.glyph_pack.as_deref(),
            PackSlotKey::SoundPack => self.sound_pack.as_deref(),
        }
    }

    /// Assign one slot by [`PackSlotKey`].
    pub fn set(&mut self, slot: PackSlotKey, value: Option<String>) {
        match slot {
            PackSlotKey::PrimaryPack => self.primary_pack = value,
            PackSlotKey::DesktopPack => self.desktop_pack = value,
            PackSlotKey::BigpicturePack => self.bigpicture_pack = value,
            PackSlotKey::IconPack => self.icon_pack = value,
            PackSlotKey::GlyphPack => self.glyph_pack = value,
            PackSlotKey::SoundPack => self.sound_pack = value,
        }
    }

    /// Return a copy containing only portable, non-local, non-extension Hub pack IDs.
    pub fn sanitized(&self) -> Self {
        let mut out = Self::default();
        for slot in PackSlotKey::ALL {
            if let Some(id) = self.get(slot)
                && is_syncable_pack_id(id)
            {
                out.set(slot, Some(id.to_string()));
            }
        }
        out
    }

    /// Reconstruct desired synced pack slots from CRDT LWW registers, filtering
    /// out any invalid, local-only, or excluded-artifact entries.
    pub fn from_registers(regs: &Lww<String, Option<String>>) -> Self {
        let mut out = Self::default();
        for slot in PackSlotKey::ALL {
            if let Some(reg) = regs.get(slot.as_str())
                && let Some(id) = reg.value.as_deref()
                && is_syncable_pack_id(id)
            {
                out.set(slot, Some(id.to_string()));
            }
        }
        out
    }
}

/// Return `true` when `key` is one of the 6 allowed `camelCase` pack slot keys.
pub fn is_syncable_pack_slot_key(key: &str) -> bool {
    PackSlotKey::from_key(key).is_some()
}

/// Return `true` when a path, filename, or identifier refers to an extension
/// artifact that MUST NEVER be synced across devices: JS bundles (`.js`, `.mjs`,
/// `.cjs`), `grants.json`, `secrets.json`, or `ext.*` / `extensions/` paths.
pub fn is_excluded_sync_artifact(candidate: &str) -> bool {
    let trimmed = candidate.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    let normalized = lower.replace('\\', "/");
    let file_name = normalized.rsplit('/').next().unwrap_or(normalized.as_str());
    normalized.contains("..")
        || normalized.contains('/')
        || normalized.starts_with("extensions/")
        || normalized.contains("/extensions/")
        || lower.starts_with("ext.")
        || file_name == "grants.json"
        || file_name == "secrets.json"
        || file_name.ends_with(".js")
        || file_name.ends_with(".mjs")
        || file_name.ends_with(".cjs")
        || lower.ends_with(".grants.json")
        || lower.ends_with(".secrets.json")
}

/// Return `true` when `pack_id` is allowed to enter Library Sync:
/// must be a valid Hub reverse-DNS pack ID (never `local.*`, never an extension
/// JS bundle, `grants.json`, or `secrets.json`).
pub fn is_syncable_pack_id(pack_id: &str) -> bool {
    let trimmed = pack_id.trim();
    !is_excluded_sync_artifact(trimmed) && irori_packs::is_valid_hub_pack_id(trimmed)
}

/// Return `true` when `pack_id` belongs to the purely local `local.*` namespace.
pub fn is_local_only_pack_id(pack_id: &str) -> bool {
    pack_id.trim().starts_with("local.")
}

/// Filter a remote device's `pack_slots` register map, dropping any unknown
/// slot key, `local.*` ID, or excluded extension artifact (`*.js`, `grants.json`,
/// `secrets.json`).
pub(super) fn sanitize_remote_pack_registers(
    remote: &Lww<String, Option<String>>,
) -> Lww<String, Option<String>> {
    let mut clean = Lww::new();
    for (slot_key, reg) in remote {
        if !is_syncable_pack_slot_key(slot_key) {
            continue;
        }
        let valid_value = match &reg.value {
            None => true,
            Some(id) => is_syncable_pack_id(id),
        };
        if valid_value {
            clean.insert(slot_key.clone(), reg.clone());
        }
    }
    clean
}

/// Record local pack-slot selections into `regs`.
///
/// - Under [`Scope::PlaytimeOnly`], does nothing and returns `0`.
/// - Purely local packs (`local.*`) and excluded extension artifacts are
///   skipped (never published, and never overwriting an existing synced Hub
///   pack register with `None` while the device waits on a local fallback).
pub fn record_pack_slots(
    regs: &mut Lww<String, Option<String>>,
    local: &SyncedPackSlots,
    me: &str,
    dating: Dating,
    scope: Scope,
) -> usize {
    if scope == Scope::PlaytimeOnly {
        return 0;
    }
    let plain = match dating {
        Dating::BeforeSync => 0,
        Dating::At(t) => t,
    };
    let mut changed = 0;
    for slot in PackSlotKey::ALL {
        let key = slot.as_str().to_string();
        let next_value = match local.get(slot) {
            None => None,
            Some(raw) if is_local_only_pack_id(raw) => {
                // Keep purely local packs off the wire without clobbering a
                // synced Hub register that this device has not downloaded yet.
                continue;
            }
            Some(raw) if is_syncable_pack_id(raw) => Some(raw.trim().to_string()),
            Some(_) => {
                // Reject invalid IDs and extension artifacts (JS/grants/secrets).
                continue;
            }
        };
        let prev = regs.get(&key).map(|r| &r.value);
        let differs = match prev {
            Some(existing) => *existing != next_value,
            None => next_value.is_some(),
        };
        if differs {
            set(regs, &key, next_value, plain, me);
            changed += 1;
        }
    }
    changed
}

/// Merge sanitized remote `pack_slots` registers into `ours`.
pub(super) fn merge_remote_pack_registers(
    ours: &mut Lww<String, Option<String>>,
    theirs: &Lww<String, Option<String>>,
    me: &str,
    conflicts: &mut Vec<Conflict>,
) {
    let clean = sanitize_remote_pack_registers(theirs);
    take(ours, &clean, |slot_key, mine, remote_reg| {
        if mine.by == me && remote_reg.by != me && remote_reg.over < mine.at {
            conflicts.push(Conflict {
                field: ConflictField::Custom,
                subject: format!("pack_slot:{slot_key}"),
                category: None,
                kept_from: remote_reg.by.clone(),
                kept_at: remote_reg.at,
            });
        }
    });
}

/// Result of merging local and remote pack-slot CRDT registers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MergedPackSlots {
    pub registers: Lww<String, Option<String>>,
    pub desired: SyncedPackSlots,
    pub conflicts: Vec<Conflict>,
    pub clock: Millis,
}

/// This device's side of a pack-slot merge.
pub struct LocalPackSlots<'a> {
    pub device: &'a str,
    pub slots: &'a SyncedPackSlots,
    pub registers: &'a Lww<String, Option<String>>,
    pub now: Millis,
    pub clock: Millis,
    pub synced: Option<Millis>,
    pub scope: Scope,
}

/// Merge local and remote pack-slot registers respecting [`Scope`].
pub fn merge_pack_slots(
    local: LocalPackSlots<'_>,
    remotes: &[&Lww<String, Option<String>>],
) -> MergedPackSlots {
    if local.scope == Scope::PlaytimeOnly {
        return MergedPackSlots {
            registers: BTreeMap::new(),
            desired: SyncedPackSlots::default(),
            conflicts: Vec::new(),
            clock: local.clock,
        };
    }
    let dating = Dating::for_now(local.synced, local.now, local.clock);
    let mut regs = sanitize_remote_pack_registers(local.registers);
    record_pack_slots(&mut regs, local.slots, local.device, dating, local.scope);

    let mut conflicts = Vec::new();
    for remote in remotes {
        merge_remote_pack_registers(&mut regs, remote, local.device, &mut conflicts);
    }

    let newest = regs.values().map(|r| r.at).max().unwrap_or(0);
    let desired = SyncedPackSlots::from_registers(&regs);
    MergedPackSlots {
        registers: regs,
        desired,
        conflicts,
        clock: local.clock.max(newest),
    }
}

/// A remote synced Hub pack that is not yet installed locally and must be
/// downloaded and Ed25519/SHA-256 verified before activating.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingPackDownload {
    pub slot: PackSlotKey,
    pub pack_id: String,
}

/// Result of applying merged pack slots on a target machine (e.g. PC 2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppliedPackSlots {
    /// Effective local pack slots after applying installed remote packs and
    /// preserving local fallbacks for packs not yet downloaded.
    pub effective: SyncedPackSlots,
    /// Remote Hub packs queued for verified download once online.
    pub pending_downloads: Vec<PendingPackDownload>,
    /// Number of slots whose effective local assignment changed.
    pub changed: usize,
}

/// Apply merged `desired` pack slots onto `current_local`, given the set of
/// locally installed and verified pack IDs (`installed_packs`).
///
/// - Under [`Scope::PlaytimeOnly`], returns `current_local` completely
///   unchanged with zero pending downloads.
/// - When a remote Hub pack is NOT yet present in `installed_packs`, PC 2
///   preserves its existing local fallback in that slot and records a
///   [`PendingPackDownload`] until the pack is downloaded and verified online.
/// - When a remote Hub pack IS installed, it activates immediately.
pub fn resolve_applied_pack_slots(
    merged_regs: &Lww<String, Option<String>>,
    current_local: &SyncedPackSlots,
    installed_packs: &BTreeSet<String>,
    scope: Scope,
) -> AppliedPackSlots {
    if scope == Scope::PlaytimeOnly {
        return AppliedPackSlots {
            effective: current_local.clone(),
            pending_downloads: Vec::new(),
            changed: 0,
        };
    }

    let mut effective = current_local.clone();
    let mut pending_downloads = Vec::new();
    let mut changed = 0;

    for slot in PackSlotKey::ALL {
        let Some(reg) = merged_regs.get(slot.as_str()) else {
            continue;
        };
        let current_val = current_local.get(slot);
        match reg.value.as_deref() {
            Some(remote_id) if is_syncable_pack_id(remote_id) => {
                if installed_packs.contains(remote_id) {
                    if current_val != Some(remote_id) {
                        effective.set(slot, Some(remote_id.to_string()));
                        changed += 1;
                    }
                } else {
                    // Preserve local fallback on PC 2 until verified download completes.
                    pending_downloads.push(PendingPackDownload {
                        slot,
                        pack_id: remote_id.to_string(),
                    });
                }
            }
            None => {
                // Explicit remote reset clears synced Hub packs, while keeping
                // a purely local draft pack untouched if one is active locally.
                if let Some(cur) = current_val
                    && !is_local_only_pack_id(cur)
                {
                    effective.set(slot, None);
                    changed += 1;
                }
            }
            Some(_) => {
                // Ignore non-syncable values (local.* or excluded extension artifacts).
            }
        }
    }

    AppliedPackSlots {
        effective,
        pending_downloads,
        changed,
    }
}
