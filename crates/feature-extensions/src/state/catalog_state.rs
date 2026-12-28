//! Headless state for the signed community catalog, Quick Peek, `TrialBar`,
//! and advisory/critical revocation banners.

use std::collections::BTreeSet;

use irori_packs::{
    AddonKind, CatalogEntryWithMetrics, CatalogError, CatalogPackEntry, InstalledAddonRef,
    MetricsSnapshot, PackTarget, PreviewMode, RevocationEntry, RevocationMatch, RevocationSeverity,
    TrialCompareView, VerifiedCatalog, evaluate_revocations, merge_catalog_metrics,
};

/// Target filter chip in the community catalog browser.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum CatalogTargetFilter {
    #[default]
    All,
    Desktop,
    BigPicture,
    Icons,
    Glyphs,
    Sounds,
    Extension,
}

impl CatalogTargetFilter {
    /// Ordered tabs rendered in the catalog `CapsuleTabs` filter rail.
    pub const ALL: [Self; 7] = [
        Self::All,
        Self::Desktop,
        Self::BigPicture,
        Self::Icons,
        Self::Glyphs,
        Self::Sounds,
        Self::Extension,
    ];

    pub fn index(self) -> usize {
        match self {
            Self::All => 0,
            Self::Desktop => 1,
            Self::BigPicture => 2,
            Self::Icons => 3,
            Self::Glyphs => 4,
            Self::Sounds => 5,
            Self::Extension => 6,
        }
    }

    pub fn from_index(idx: usize) -> Self {
        Self::ALL.get(idx).copied().unwrap_or(Self::All)
    }

    pub fn selector(self) -> &'static str {
        match self {
            Self::All => "catalog-filter-all",
            Self::Desktop => "catalog-filter-desktop",
            Self::BigPicture => "catalog-filter-bigpicture",
            Self::Icons => "catalog-filter-icons",
            Self::Glyphs => "catalog-filter-glyphs",
            Self::Sounds => "catalog-filter-sounds",
            Self::Extension => "catalog-filter-extension",
        }
    }

    /// Return whether `entry` matches this target filter.
    pub fn matches_entry(self, entry: &CatalogPackEntry) -> bool {
        match self {
            Self::All => true,
            Self::Extension => entry.kind == AddonKind::Extension,
            Self::Desktop => {
                entry.kind == AddonKind::Pack && entry.targets.contains(&PackTarget::Desktop)
            }
            Self::BigPicture => {
                entry.kind == AddonKind::Pack && entry.targets.contains(&PackTarget::Bigpicture)
            }
            Self::Icons => entry.kind == AddonKind::Pack && has_icon_tag(&entry.tags),
            Self::Glyphs => entry.kind == AddonKind::Pack && has_glyph_tag(&entry.tags),
            Self::Sounds => entry.kind == AddonKind::Pack && has_sound_tag(&entry.tags),
        }
    }
}

/// Compact target badge kinds displayed on community catalog cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CatalogBadgeKind {
    Desktop,
    BigPicture,
    Icons,
    Glyphs,
    Sounds,
    Extension,
}

/// Derive ordered target badges for a catalog entry.
pub fn entry_target_badges(entry: &CatalogPackEntry) -> Vec<CatalogBadgeKind> {
    if entry.kind == AddonKind::Extension {
        return vec![CatalogBadgeKind::Extension];
    }
    let mut badges = Vec::new();
    if entry.targets.contains(&PackTarget::Desktop) {
        badges.push(CatalogBadgeKind::Desktop);
    }
    if entry.targets.contains(&PackTarget::Bigpicture) {
        badges.push(CatalogBadgeKind::BigPicture);
    }
    if has_icon_tag(&entry.tags) {
        badges.push(CatalogBadgeKind::Icons);
    }
    if has_glyph_tag(&entry.tags) {
        badges.push(CatalogBadgeKind::Glyphs);
    }
    if has_sound_tag(&entry.tags) {
        badges.push(CatalogBadgeKind::Sounds);
    }
    badges
}

fn has_tag_any(tags: &[String], needles: &[&str]) -> bool {
    tags.iter()
        .any(|tag| needles.iter().any(|n| tag.trim().eq_ignore_ascii_case(n)))
}

fn has_icon_tag(tags: &[String]) -> bool {
    has_tag_any(tags, &["icons", "icon", "icon-pack", "icon_pack"])
}

fn has_glyph_tag(tags: &[String]) -> bool {
    has_tag_any(
        tags,
        &[
            "glyphs",
            "glyph",
            "glyph-pack",
            "glyph_pack",
            "controller-glyphs",
        ],
    )
}

fn has_sound_tag(tags: &[String]) -> bool {
    has_tag_any(
        tags,
        &[
            "sounds",
            "sound",
            "sound-pack",
            "sound_pack",
            "audio",
            "sfx",
        ],
    )
}

/// Sort order for community catalog results.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum CatalogSort {
    #[default]
    Featured,
    Downloads,
    Upvotes,
    Name,
}

impl CatalogSort {
    pub const ALL: [Self; 4] = [Self::Featured, Self::Downloads, Self::Upvotes, Self::Name];

    pub fn index(self) -> usize {
        match self {
            Self::Featured => 0,
            Self::Downloads => 1,
            Self::Upvotes => 2,
            Self::Name => 3,
        }
    }

    pub fn from_index(idx: usize) -> Self {
        Self::ALL.get(idx).copied().unwrap_or(Self::Featured)
    }

    pub fn selector(self) -> &'static str {
        match self {
            Self::Featured => "catalog-sort-featured",
            Self::Downloads => "catalog-sort-downloads",
            Self::Upvotes => "catalog-sort-upvotes",
            Self::Name => "catalog-sort-name",
        }
    }
}

/// Network and cryptographic verification status of the community catalog.
///
/// Distinguishes [`CatalogStatus::ClockSkew`] from
/// [`CatalogStatus::ExpiredSnapshot`] while guaranteeing installed packs stay
/// usable in every offline or error state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum CatalogStatus {
    #[default]
    Idle,
    Loading,
    Ready,
    Offline {
        installed_usable: bool,
    },
    ClockSkew {
        skew_secs: i64,
    },
    ExpiredSnapshot {
        expired_for_secs: i64,
    },
    MissingTrustRoot,
    VerificationError(String),
    FetchError(String),
}

impl CatalogStatus {
    /// Map a [`CatalogError`] into the corresponding UI status, preserving the
    /// distinction between clock skew and an expired catalog snapshot.
    pub fn from_catalog_error(err: &CatalogError) -> Self {
        match err {
            CatalogError::MissingTrustRoot => Self::MissingTrustRoot,
            CatalogError::ClockSkew { skew_secs, .. } => Self::ClockSkew {
                skew_secs: *skew_secs,
            },
            CatalogError::ExpiredSnapshot {
                expired_for_secs, ..
            } => Self::ExpiredSnapshot {
                expired_for_secs: *expired_for_secs,
            },
            other => Self::VerificationError(other.to_string()),
        }
    }

    /// Already-installed packs always remain usable regardless of catalog
    /// connectivity, clock skew, or snapshot expiry.
    pub fn installed_packs_usable(&self) -> bool {
        match self {
            Self::Offline { installed_usable } => *installed_usable,
            _ => true,
        }
    }

    pub fn is_loading(&self) -> bool {
        matches!(self, Self::Loading)
    }

    pub fn is_offline(&self) -> bool {
        matches!(self, Self::Offline { .. })
    }
}

/// Active preview stage mirrored by [`TrialBarState`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TrialBarMode {
    #[default]
    None,
    SeedPeek,
    ActiveTrial,
}

/// In-flight async mutation running from [`crate::trial_bar::TrialBarView`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TrialBarAction {
    #[default]
    Idle,
    StartingTrial,
    Promoting,
    Discarding,
}

/// Lightweight UI snapshot for [`crate::trial_bar::TrialBarView`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrialBarSnapshot {
    pub pack_id: String,
    pub pack_name: String,
    pub is_quick_peek: bool,
    pub showing_original: bool,
}

impl TrialBarSnapshot {
    pub fn from_compare_view(pack_id: String, pack_name: String, view: TrialCompareView) -> Self {
        Self {
            pack_id,
            pack_name,
            is_quick_peek: false,
            showing_original: matches!(view, TrialCompareView::Original),
        }
    }
}

/// Live pure state machine for the persistent shell `TrialBar`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrialBarState {
    pub mode: TrialBarMode,
    pub pack_id: String,
    pub pack_name: String,
    pub version: String,
    pub compare_view: TrialCompareView,
    pub action: TrialBarAction,
    pub error: Option<String>,
}

impl Default for TrialBarState {
    fn default() -> Self {
        Self {
            mode: TrialBarMode::None,
            pack_id: String::new(),
            pack_name: String::new(),
            version: String::new(),
            compare_view: TrialCompareView::Trial,
            action: TrialBarAction::Idle,
            error: None,
        }
    }
}

impl TrialBarState {
    /// Construct live bar state directly from [`irori_packs::PreviewMode`].
    pub fn from_preview_mode(mode: &PreviewMode) -> Self {
        match mode {
            PreviewMode::SeedPeek(peek) => Self {
                mode: TrialBarMode::SeedPeek,
                pack_id: peek.pack_id.clone(),
                pack_name: peek.pack_name.clone(),
                version: peek.version.clone(),
                compare_view: TrialCompareView::Trial,
                action: TrialBarAction::Idle,
                error: None,
            },
            PreviewMode::ActiveTrial(trial) => Self {
                mode: TrialBarMode::ActiveTrial,
                pack_id: trial.pack_id.clone(),
                pack_name: trial.manifest.name.clone(),
                version: trial.version.clone(),
                compare_view: trial.compare_view,
                action: TrialBarAction::Idle,
                error: None,
            },
            PreviewMode::None | PreviewMode::DevWatch(_) => Self::default(),
        }
    }

    /// Construct from a legacy [`TrialBarSnapshot`].
    pub fn from_snapshot(snapshot: &TrialBarSnapshot) -> Self {
        if snapshot.pack_id.trim().is_empty() && snapshot.pack_name.trim().is_empty() {
            return Self::default();
        }
        Self {
            mode: if snapshot.is_quick_peek {
                TrialBarMode::SeedPeek
            } else {
                TrialBarMode::ActiveTrial
            },
            pack_id: snapshot.pack_id.clone(),
            pack_name: snapshot.pack_name.clone(),
            version: String::new(),
            compare_view: if snapshot.showing_original {
                TrialCompareView::Original
            } else {
                TrialCompareView::Trial
            },
            action: TrialBarAction::Idle,
            error: None,
        }
    }

    /// Whether the shell should mount the floating `TrialBar`.
    pub fn is_visible(&self) -> bool {
        matches!(
            self.mode,
            TrialBarMode::SeedPeek | TrialBarMode::ActiveTrial
        )
    }

    pub fn is_busy(&self) -> bool {
        self.action != TrialBarAction::Idle
    }

    pub fn is_promoting(&self) -> bool {
        self.action == TrialBarAction::Promoting
    }

    pub fn is_discarding(&self) -> bool {
        self.action == TrialBarAction::Discarding
    }

    pub fn is_showing_original(&self) -> bool {
        self.mode == TrialBarMode::ActiveTrial && self.compare_view == TrialCompareView::Original
    }

    pub fn can_compare(&self) -> bool {
        self.mode == TrialBarMode::ActiveTrial && !self.is_busy()
    }

    pub fn can_keep(&self) -> bool {
        self.mode == TrialBarMode::ActiveTrial && !self.is_busy()
    }

    pub fn can_discard(&self) -> bool {
        self.is_visible() && !self.is_busy()
    }

    /// Transition into Stage 0 Quick Peek (`SeedPeek`).
    pub fn enter_seed_peek(&mut self, pack_id: String, pack_name: String, version: String) {
        self.mode = TrialBarMode::SeedPeek;
        self.pack_id = pack_id;
        self.pack_name = pack_name;
        self.version = version;
        self.compare_view = TrialCompareView::Trial;
        self.action = TrialBarAction::Idle;
        self.error = None;
    }

    /// Mark that a Stage 1 trial download/verification has started.
    pub fn begin_starting_trial(&mut self, pack_id: String, pack_name: String, version: String) {
        if self.mode == TrialBarMode::None {
            self.pack_id = pack_id;
            self.pack_name = pack_name;
            self.version = version;
        }
        self.action = TrialBarAction::StartingTrial;
        self.error = None;
    }

    /// Transition into Stage 1 `ActiveTrial`.
    pub fn enter_active_trial(&mut self, pack_id: String, pack_name: String, version: String) {
        self.mode = TrialBarMode::ActiveTrial;
        self.pack_id = pack_id;
        self.pack_name = pack_name;
        self.version = version;
        self.compare_view = TrialCompareView::Trial;
        self.action = TrialBarAction::Idle;
        self.error = None;
    }

    /// Zero-I/O A/B compare toggle between `Trial` and `Original`.
    pub fn toggle_compare(&mut self) -> Option<TrialCompareView> {
        if !self.can_compare() {
            return None;
        }
        self.compare_view = match self.compare_view {
            TrialCompareView::Trial => TrialCompareView::Original,
            TrialCompareView::Original => TrialCompareView::Trial,
        };
        Some(self.compare_view)
    }

    /// Begin atomic promotion (`Keep`). Returns `false` if not eligible.
    pub fn begin_promoting(&mut self) -> bool {
        if !self.can_keep() {
            return false;
        }
        self.action = TrialBarAction::Promoting;
        self.error = None;
        true
    }

    /// Complete promotion and hide the `TrialBar`.
    pub fn finish_promoted(&mut self) {
        *self = Self::default();
    }

    /// Begin immediate teardown + rollback (`Discard`).
    pub fn begin_discarding(&mut self) -> bool {
        if !self.can_discard() {
            return false;
        }
        self.action = TrialBarAction::Discarding;
        self.error = None;
        true
    }

    /// Complete discard and hide the `TrialBar`.
    pub fn finish_discarded(&mut self) {
        *self = Self::default();
    }

    /// Recover from a failed async trial action while keeping the current mode.
    pub fn fail_action(&mut self, message: String) {
        self.action = TrialBarAction::Idle;
        self.error = Some(message);
    }

    /// Convert to [`TrialBarSnapshot`] when visible, or `None` when idle.
    pub fn to_snapshot(&self) -> Option<TrialBarSnapshot> {
        if !self.is_visible() {
            return None;
        }
        Some(TrialBarSnapshot {
            pack_id: self.pack_id.clone(),
            pack_name: self.pack_name.clone(),
            is_quick_peek: self.mode == TrialBarMode::SeedPeek,
            showing_original: self.is_showing_original(),
        })
    }
}

/// Headless state backing the community catalog browser and revocation banners.
#[derive(Debug, Clone, Default)]
pub struct CatalogState {
    pub target: CatalogTargetFilter,
    pub sort: CatalogSort,
    pub query: String,
    pub offline: bool,
    pub status: CatalogStatus,
    pub entries: Vec<CatalogEntryWithMetrics>,
    pub catalog_revocations: Vec<RevocationEntry>,
    pub revocations: Vec<RevocationMatch>,
    pub dismissed_advisories: BTreeSet<String>,
    pub catalog_seq: Option<u64>,
    pub last_verified_at: Option<i64>,
    pub active_trial_bar: Option<TrialBarSnapshot>,
    pub trial_bar: TrialBarState,
    pub(crate) data_revision: u64,
}

impl CatalogState {
    /// Merge a verified `catalog.json` snapshot with optional unsigned
    /// `metrics.json` and evaluate revocations against `installed` addons.
    pub fn apply_verified_catalog(
        &mut self,
        verified: &VerifiedCatalog,
        metrics: Option<&MetricsSnapshot>,
        installed: &[InstalledAddonRef],
    ) {
        self.entries = merge_catalog_metrics(verified, metrics);
        self.catalog_revocations = verified.payload.revoked.clone();
        self.revocations = evaluate_revocations(installed, &verified.payload.revoked).matches;
        self.catalog_seq = Some(verified.payload.seq);
        self.last_verified_at = Some(verified.verified_at);
        self.offline = false;
        self.status = CatalogStatus::Ready;
        self.data_revision = self.data_revision.wrapping_add(1);
    }

    /// Update anonymous download and upvote counts from an unsigned
    /// `metrics.json` snapshot without mutating signed catalog metadata.
    pub fn merge_metrics(&mut self, metrics: &MetricsSnapshot) {
        for item in &mut self.entries {
            if let Some(counts) = metrics.packs.get(&item.entry.id).copied() {
                item.metrics = counts;
            }
        }
        self.data_revision = self.data_revision.wrapping_add(1);
    }

    /// Mark the catalog offline while preserving already-installed packs.
    pub fn set_offline(&mut self) {
        self.offline = true;
        self.status = CatalogStatus::Offline {
            installed_usable: true,
        };
    }

    /// Record a catalog verification error (`ClockSkew`, `ExpiredSnapshot`, etc.)
    /// without clearing installed pack usability.
    pub fn record_catalog_error(&mut self, err: &CatalogError) {
        self.offline = false;
        self.status = CatalogStatus::from_catalog_error(err);
    }

    /// Record a generic transport/fetch error while keeping installed packs usable.
    pub fn record_fetch_error(&mut self, detail: impl Into<String>) {
        self.offline = false;
        self.status = CatalogStatus::FetchError(detail.into());
    }

    /// Synchronize both `trial_bar` and legacy `active_trial_bar` from `state`.
    pub fn sync_trial_bar(&mut self, state: TrialBarState) {
        self.active_trial_bar = state.to_snapshot();
        self.trial_bar = state;
    }

    /// Return entries matching the active target filter and search query,
    /// sorted according to `self.sort`.
    pub fn visible_entries(&self) -> Vec<&CatalogEntryWithMetrics> {
        self.visible_entries_for_locale("en")
    }

    /// Return entry indices matching the active target filter and search query
    /// for `locale`, sorted according to `self.sort`.
    pub fn visible_indices_for_locale(&self, locale: &str) -> Vec<usize> {
        let query = self.query.trim().to_ascii_lowercase();
        let need_lower = !matches!(self.sort, CatalogSort::Featured);
        let mut filtered: Vec<(usize, &CatalogEntryWithMetrics, String)> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, item)| self.target.matches_entry(&item.entry))
            .filter(|(_, item)| matches_query(&item.entry, &query, locale))
            .map(|(i, item)| {
                let lower = if need_lower {
                    item.entry.name.to_ascii_lowercase()
                } else {
                    String::new()
                };
                (i, item, lower)
            })
            .collect();

        match self.sort {
            CatalogSort::Featured => {}
            CatalogSort::Downloads => {
                filtered.sort_by(|(ia, a, la), (ib, b, lb)| {
                    b.metrics
                        .downloads
                        .cmp(&a.metrics.downloads)
                        .then_with(|| b.metrics.upvotes.cmp(&a.metrics.upvotes))
                        .then_with(|| la.cmp(lb))
                        .then_with(|| ia.cmp(ib))
                });
            }
            CatalogSort::Upvotes => {
                filtered.sort_by(|(ia, a, la), (ib, b, lb)| {
                    b.metrics
                        .upvotes
                        .cmp(&a.metrics.upvotes)
                        .then_with(|| b.metrics.downloads.cmp(&a.metrics.downloads))
                        .then_with(|| la.cmp(lb))
                        .then_with(|| ia.cmp(ib))
                });
            }
            CatalogSort::Name => {
                filtered.sort_by(|(ia, a, la), (ib, b, lb)| {
                    la.cmp(lb)
                        .then_with(|| a.entry.id.cmp(&b.entry.id))
                        .then_with(|| ia.cmp(ib))
                });
            }
        }

        filtered.into_iter().map(|(i, _, _)| i).collect()
    }

    /// Like [`Self::visible_entries`], also matching localized `l10n` names and
    /// descriptions for `locale`.
    pub fn visible_entries_for_locale(&self, locale: &str) -> Vec<&CatalogEntryWithMetrics> {
        self.visible_indices_for_locale(locale)
            .into_iter()
            .filter_map(|i| self.entries.get(i))
            .collect()
    }

    /// Count catalog entries for every [`CatalogTargetFilter`] in a single pass
    /// (ignoring the search query).
    pub fn count_all_filters(&self) -> [usize; CatalogTargetFilter::ALL.len()] {
        let mut counts = [0usize; CatalogTargetFilter::ALL.len()];
        for item in &self.entries {
            for (slot, filter) in counts.iter_mut().zip(CatalogTargetFilter::ALL) {
                if filter.matches_entry(&item.entry) {
                    *slot += 1;
                }
            }
        }
        counts
    }

    /// Count catalog entries matching `filter` (ignoring the search query).
    pub fn count_for_filter(&self, filter: CatalogTargetFilter) -> usize {
        self.entries
            .iter()
            .filter(|item| filter.matches_entry(&item.entry))
            .count()
    }

    /// Active non-dismissed `advisory` revocation notices for installed addons.
    pub fn advisory_revocations(&self) -> Vec<&RevocationMatch> {
        self.revocations
            .iter()
            .filter(|m| {
                m.entry.severity == RevocationSeverity::Advisory
                    && !self.dismissed_advisories.contains(&m.addon.id)
            })
            .collect()
    }

    /// Active `critical` revocation notices for installed addons (never dismissed).
    pub fn critical_revocations(&self) -> Vec<&RevocationMatch> {
        self.revocations
            .iter()
            .filter(|m| m.entry.severity == RevocationSeverity::Critical)
            .collect()
    }

    /// Dismiss a non-intrusive advisory revocation banner for `addon_id` in this session.
    pub fn dismiss_advisory(&mut self, addon_id: &str) {
        self.dismissed_advisories.insert(addon_id.to_owned());
    }

    /// Return the highest-severity revocation matching a catalog entry, if any.
    pub fn entry_revocation(&self, entry: &CatalogPackEntry) -> Option<&RevocationEntry> {
        self.catalog_revocations
            .iter()
            .filter(|r| r.matches(&entry.id, &entry.version))
            .max_by_key(|r| match r.severity {
                RevocationSeverity::Advisory => 0u8,
                RevocationSeverity::Critical => 1u8,
            })
    }

    /// True when `entry` is blocked by a `critical` revocation.
    pub fn is_entry_critically_revoked(&self, entry: &CatalogPackEntry) -> bool {
        self.entry_revocation(entry)
            .is_some_and(|r| r.severity == RevocationSeverity::Critical)
    }

    /// Look up an entry by addon ID.
    pub fn find_entry(&self, addon_id: &str) -> Option<&CatalogEntryWithMetrics> {
        self.entries.iter().find(|item| item.entry.id == addon_id)
    }
}

fn contains_ascii_ci(haystack: &str, needle_lower: &str) -> bool {
    let needle = needle_lower.as_bytes();
    if needle.is_empty() {
        return true;
    }
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
}

fn matches_query(entry: &CatalogPackEntry, query_lower: &str, locale: &str) -> bool {
    if query_lower.is_empty() {
        return true;
    }
    if contains_ascii_ci(&entry.id, query_lower)
        || contains_ascii_ci(&entry.name, query_lower)
        || contains_ascii_ci(&entry.description, query_lower)
        || contains_ascii_ci(&entry.author, query_lower)
        || entry
            .tags
            .iter()
            .any(|tag| contains_ascii_ci(tag, query_lower))
    {
        return true;
    }
    let localized_name =
        irori_packs::resolve_localized(&entry.name, &entry.l10n, locale, |e| e.name.as_deref());
    if contains_ascii_ci(localized_name, query_lower) {
        return true;
    }
    let localized_desc =
        irori_packs::resolve_localized(&entry.description, &entry.l10n, locale, |e| {
            e.description.as_deref()
        });
    contains_ascii_ci(localized_desc, query_lower)
}

/// Responsive catalog grid column count across narrow, `16:10`, `16:9`, `21:9`,
/// and `32:9` viewports.
pub fn catalog_grid_columns(width_rems: f32) -> usize {
    if width_rems < 38.0 {
        1
    } else if width_rems < 72.0 {
        2
    } else if width_rems < 108.0 {
        3
    } else if width_rems < 145.0 {
        4
    } else {
        5
    }
}

/// Compact display formatting for download/upvote counters, returning `None`
/// for `0` so cards hide zero badges.
pub fn compact_count(count: u64) -> Option<String> {
    if count == 0 {
        return None;
    }
    if count < 1_000 {
        return Some(count.to_string());
    }
    if count < 1_000_000 {
        let whole = count / 1_000;
        let tenth = (count % 1_000) / 100;
        if whole >= 100 || tenth == 0 {
            return Some(format!("{whole}k"));
        }
        return Some(format!("{whole}.{tenth}k"));
    }
    let whole = count / 1_000_000;
    let tenth = (count % 1_000_000) / 100_000;
    if whole >= 100 || tenth == 0 {
        Some(format!("{whole}M"))
    } else {
        Some(format!("{whole}.{tenth}M"))
    }
}

#[cfg(test)]
#[path = "catalog_state_tests.rs"]
mod tests;
