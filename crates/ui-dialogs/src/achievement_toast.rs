//! Shared V2 achievement unlock toast model, burst queue, rarity
//! classification, logical-pixel sizing math, and deterministic sample
//! builders.
//!
//! Used identically by the live in-game overlay (`irori-bp-overlay`) and the
//! Settings live preview (`irori-settings`) so preview and runtime stay 1:1.

use std::collections::{HashSet, VecDeque};

use irori_core::{
    Achievement, AchievementGroup, AchievementKind, AchievementSource, GameId, Runner,
};
use irori_settings_schema::{AchievementToastMode, AchievementToastPrefs};

pub use crate::achievement_toast_card::{ToastRenderOpts, render_achievement_toast_card};
pub use crate::achievement_toast_pose as pose;

/// Reserved `app_name` used by Settings "Test" buttons to preview a real
/// in-game toast over the Settings window without growing `irori-ui` Hub API.
pub const PREVIEW_GAME_APP_NAME: &str = "__irori_achievement_toast_preview__";

/// Maximum individual cards queued before excess unlocks coalesce into a
/// single "+N more achievements" summary card.
pub(crate) const QUEUE_MAX: usize = 4;

/// Maximum logical width of the V2 Detailed card (`medidas.json`).
pub(crate) const DETAILED_WIDTH_PX: f32 = 436.0;
/// Maximum logical width of the V2 Compact card (`medidas.json`).
pub(crate) const COMPACT_WIDTH_PX: f32 = 354.0;
/// Transparent horizontal outer margin around the card inside the frameless
/// overlay window so `36 px` drop shadow and side embers never clip.
pub const WINDOW_PAD_X_PX: f32 = 38.0;
/// Transparent vertical outer margin around the card inside the frameless
/// overlay window so `0 16px 36px` drop shadow and upward rare embers (`-96 px`)
/// never clip.
pub const WINDOW_PAD_Y_PX: f32 = 52.0;

/// Construct the reserved preview [`GameId`] recognized by `overlay::notice`.
pub(crate) fn preview_game_id() -> GameId {
    GameId::new(Runner::Sideload, PREVIEW_GAME_APP_NAME)
}

/// Whether `id` is a Settings test-toast preview request.
pub fn is_preview_game(id: &GameId) -> bool {
    id.runner == Runner::Sideload && id.app_name.as_ref() == PREVIEW_GAME_APP_NAME
}

/// Visual rarity tier driving surface tint, halo, SVG icon, glint, embers, and
/// rare chime audio (`< 10%` triggers the rare presentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RarityTier {
    Common,
    Rare,
    VeryRare,
    UltraRare,
}

impl RarityTier {
    /// Classify an achievement by its global unlock percentage (or store label
    /// when percentage is absent).
    pub fn from_achievement(a: &Achievement) -> Self {
        if a.rarity > 0.0 {
            if a.rarity < 1.0 {
                return Self::UltraRare;
            }
            if a.rarity < 5.0 {
                return Self::VeryRare;
            }
            if a.rarity < 10.0 {
                return Self::Rare;
            }
            return Self::Common;
        }
        let label = a.rarity_label.trim().to_ascii_lowercase();
        if label.contains("ultra") || label.contains("platinum") {
            Self::UltraRare
        } else if label.contains("very rare") {
            Self::VeryRare
        } else if label.contains("rare") {
            Self::Rare
        } else {
            Self::Common
        }
    }

    /// True for any tier rarer than 10% (`Rare`, `VeryRare`, `UltraRare`).
    pub fn is_rare(self) -> bool {
        !matches!(self, Self::Common)
    }
}

/// Optional extra metadata item appended when the user explicitly opts in via
/// Settings (`show_points`, `show_kind`, `show_group`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ToastExtra {
    Points { value: u32, is_xp: bool },
    Kind(AchievementKind),
    Hardcore,
    Group(String),
}

/// One passive V2 unlock notice rendered over a game or in Settings preview.
#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub name: String,
    /// Achievement artwork URL or local path; empty renders the tinted V2 trophy fallback.
    pub image: String,
    /// Layout density (`Detailed` or `Compact`).
    pub mode: AchievementToastMode,
    /// Optional game title shown when `prefs.show_game` is enabled.
    pub game: String,
    /// Description shown in Detailed mode when `prefs.show_description` is enabled.
    pub description: String,
    /// Global unlock percentage (`> 0.0`), shown in `.stat` when `prefs.show_rarity` is on.
    pub rarity_percent: Option<f32>,
    /// Store rarity label when percentage is unavailable.
    pub rarity_label: String,
    /// Game progress `(unlocked, total)` shown as `12 / 40` and bottom `.track` when `total > 0`.
    pub progress: Option<(usize, usize)>,
    pub rarity_tier: RarityTier,
    pub is_rare: bool,
    /// Optional extra metadata items (off by default to keep V2 crisp).
    pub(crate) extras: Vec<ToastExtra>,
    /// When `Some(n)`, this card summarizes `n` coalesced burst unlocks.
    pub summary_count: Option<usize>,
}

impl Toast {
    /// Build a V2 toast card for `a` unlocked in `game` according to `prefs`.
    pub fn new(
        a: &Achievement,
        game: &str,
        progress: Option<(usize, usize)>,
        prefs: &AchievementToastPrefs,
    ) -> Self {
        let rarity_tier = RarityTier::from_achievement(a);
        let mut extras = Vec::new();
        if prefs.show_points && a.points > 0 {
            extras.push(ToastExtra::Points {
                value: a.points,
                is_xp: a.source == Some(AchievementSource::Epic),
            });
        }
        if prefs.show_kind {
            if a.hardcore_unlocked_at.is_some() {
                extras.push(ToastExtra::Hardcore);
            }
            if let Some(kind) = a.kind {
                extras.push(ToastExtra::Kind(kind));
            }
        }
        if prefs.show_group
            && let Some(group) = a.group.as_ref()
            && !group.name.trim().is_empty()
        {
            extras.push(ToastExtra::Group(group.name.trim().to_string()));
        }

        let shown_progress = prefs
            .show_progress
            .then_some(progress)
            .flatten()
            .filter(|(_, total)| *total > 0);
        let rarity_percent = (prefs.show_rarity && a.rarity > 0.0).then_some(a.rarity);
        let rarity_label = if prefs.show_rarity {
            a.rarity_label.trim().to_string()
        } else {
            String::new()
        };
        // Respect secret-achievement spoiler protection if an entry arrives locked and hidden.
        let description = if prefs.show_description && (a.visible || a.is_unlocked()) {
            a.description.trim().to_string()
        } else {
            String::new()
        };

        Self {
            name: a.name.clone(),
            image: a.image_unlocked.clone(),
            mode: prefs.mode,
            game: if prefs.show_game {
                game.trim().to_string()
            } else {
                String::new()
            },
            description,
            rarity_percent,
            rarity_label,
            progress: shown_progress,
            rarity_tier,
            is_rare: rarity_tier.is_rare(),
            extras,
            summary_count: None,
        }
    }

    /// Build a burst-overflow summary card for `extra` additional unlocks.
    pub fn summary(
        extra: usize,
        game: &str,
        progress: Option<(usize, usize)>,
        prefs: &AchievementToastPrefs,
    ) -> Self {
        Self {
            name: String::new(),
            image: String::new(),
            mode: prefs.mode,
            game: if prefs.show_game {
                game.trim().to_string()
            } else {
                String::new()
            },
            description: String::new(),
            rarity_percent: None,
            rarity_label: String::new(),
            progress: prefs
                .show_progress
                .then_some(progress)
                .flatten()
                .filter(|(_, total)| *total > 0),
            rarity_tier: RarityTier::Common,
            is_rare: false,
            extras: Vec::new(),
            summary_count: Some(extra.max(1)),
        }
    }

    /// Current game completion fraction in `0.0..=1.0`, or `None` when total is unknown/zero.
    pub fn progress_fraction(&self) -> Option<f32> {
        let (unlocked, total) = self.progress?;
        if total == 0 {
            return None;
        }
        Some((unlocked as f32 / total as f32).clamp(0.0, 1.0))
    }

    /// Previous game completion fraction before this unlock, for the `480..1030 ms`
    /// V2 progress track sweep.
    pub fn prev_progress_fraction(&self) -> Option<f32> {
        let (unlocked, total) = self.progress?;
        if total == 0 {
            return None;
        }
        Some((unlocked.saturating_sub(1) as f32 / total as f32).clamp(0.0, 1.0))
    }

    /// Whether the `.stat` row has anything to display in Detailed mode.
    pub fn has_stat_row(&self) -> bool {
        self.mode == AchievementToastMode::Detailed
            && (self.rarity_percent.is_some()
                || !self.rarity_label.is_empty()
                || !self.extras.is_empty())
    }
}

/// Logical card width in pixels (`436 px` Detailed, `354 px` Compact, clamped
/// to `viewport_width - 28 px` on narrow displays).
pub(crate) fn card_width_px(mode: AchievementToastMode, viewport_width_px: Option<f32>) -> f32 {
    let base = match mode {
        AchievementToastMode::Detailed => DETAILED_WIDTH_PX,
        AchievementToastMode::Compact => COMPACT_WIDTH_PX,
    };
    match viewport_width_px {
        Some(vw) if vw > 0.0 => base.min((vw - 28.0).max(240.0)),
        _ => base,
    }
}

/// Estimate wrapped text lines for a string given an approximate characters-per-line
/// capacity, capped at `max_lines`.
pub(crate) fn estimate_lines(text: &str, chars_per_line: usize, max_lines: usize) -> usize {
    let count = text.trim().chars().count();
    if count == 0 {
        return 0;
    }
    count.div_ceil(chars_per_line.max(1)).clamp(1, max_lines)
}

/// Estimated logical card height in pixels matching `medidas.json`:
/// - Compact: `80 px` (grows by `21 px` if a long title wraps onto 2 lines)
/// - Detailed: `119 px` (1-line desc), `138 px` (2-line desc), `157 px` (3-line desc)
pub(crate) fn card_height_px(toast: &Toast) -> f32 {
    if toast.mode == AchievementToastMode::Compact {
        let title_lines = estimate_lines(&toast.name, 26, 2).max(1);
        return 80.0 + (title_lines.saturating_sub(1) as f32) * 21.0;
    }
    let title_lines = estimate_lines(&toast.name, 27, 2).max(1);
    let desc_lines = estimate_lines(&toast.description, 43, 3);
    let mut h = 32.0 + 15.0 + 7.0 + (title_lines as f32 * 24.0);
    if desc_lines > 0 {
        h += desc_lines as f32 * 19.0;
    }
    if toast.has_stat_row() {
        h += 22.0;
    }
    h.max(106.0)
}

/// Total frameless overlay window dimensions `(width_px, height_px)` in logical
/// pixels including transparent padding for drop shadow and 19 rare embers.
pub fn window_size_px(toast: &Toast, viewport_width_px: Option<f32>) -> (f32, f32) {
    let w = card_width_px(toast.mode, viewport_width_px) + WINDOW_PAD_X_PX * 2.0;
    let h = card_height_px(toast) + WINDOW_PAD_Y_PX * 2.0;
    (w, h)
}

/// Ordered FIFO queue of achievement toasts supporting session deduplication,
/// burst coalescing past [`QUEUE_MAX`], non-blocking delivery, and zero-loss
/// draining on fallback.
#[derive(Debug, Default)]
pub struct ToastQueue {
    ready: VecDeque<Toast>,
    seen: HashSet<(String, String)>,
    overflow: usize,
    overflow_game: String,
    overflow_progress: Option<(usize, usize)>,
    overflow_prefs: Option<AchievementToastPrefs>,
}

impl ToastQueue {
    /// Mark `(game, achievement_id)` as seen; returns `true` if not shown yet
    /// during this session.
    pub fn mark_seen(&mut self, game: &str, achievement_id: &str) -> bool {
        self.seen
            .insert((game.to_string(), achievement_id.to_string()))
    }

    /// Push a ready toast directly without waiting on network artwork.
    pub fn push(
        &mut self,
        toast: Toast,
        game: &str,
        progress: Option<(usize, usize)>,
        prefs: &AchievementToastPrefs,
    ) {
        if self.ready.len() < QUEUE_MAX {
            self.ready.push_back(toast);
        } else {
            self.overflow = self.overflow.saturating_add(1);
            if !game.is_empty() {
                self.overflow_game = game.to_string();
            }
            if progress.is_some() {
                self.overflow_progress = progress;
            }
            self.overflow_prefs = Some(prefs.clone());
        }
    }

    /// Enqueue `unlocks` for `game` in FIFO order, skipping already-seen IDs
    /// unless `allow_duplicates` is `true` (used by Settings test previews).
    /// Returns how many unlocks were accepted.
    pub fn offer_unlocks<'a>(
        &mut self,
        game: &str,
        unlocks: impl IntoIterator<Item = &'a Achievement>,
        allow_duplicates: bool,
        prefs: &AchievementToastPrefs,
        progress: Option<(usize, usize)>,
        make: impl Fn(&Achievement) -> Toast,
    ) -> usize {
        let mut added = 0;
        for a in unlocks {
            if allow_duplicates || self.mark_seen(game, &a.id) {
                self.push(make(a), game, progress, prefs);
                added += 1;
            }
        }
        added
    }

    /// Currently active toast card, if any.
    pub fn current(&self) -> Option<&Toast> {
        self.ready.front()
    }

    /// Number of queued/coalesced unlocks waiting behind the current card.
    pub fn waiting(&self) -> usize {
        self.ready
            .len()
            .saturating_sub(1)
            .saturating_add(self.overflow)
    }

    /// Finish the currently displayed card and advance to the next one
    /// (materializing the overflow summary card if needed).
    pub fn advance(&mut self) -> bool {
        self.ready.pop_front();
        if self.ready.is_empty() && self.overflow > 0 {
            let count = std::mem::take(&mut self.overflow);
            let prefs = self.overflow_prefs.take().unwrap_or_default();
            let game = std::mem::take(&mut self.overflow_game);
            let progress = self.overflow_progress.take();
            self.ready
                .push_back(Toast::summary(count, &game, progress, &prefs));
        }
        !self.ready.is_empty()
    }

    /// Drain all queued and coalesced cards for zero-loss fallback to desktop
    /// notifications when an overlay window cannot be created.
    pub fn drain_all(&mut self) -> Vec<Toast> {
        let mut out: Vec<Toast> = self.ready.drain(..).collect();
        if self.overflow > 0 {
            let count = std::mem::take(&mut self.overflow);
            let prefs = self.overflow_prefs.take().unwrap_or_default();
            let game = std::mem::take(&mut self.overflow_game);
            let progress = self.overflow_progress.take();
            out.push(Toast::summary(count, &game, progress, &prefs));
        }
        out
    }
}

fn sample_ach(name: &str, description: &str, group: &str, rare: bool) -> Achievement {
    let ts = Some("2026-07-01T12:00:00Z".into());
    let id = if rare {
        "preview-rare"
    } else {
        "preview-common"
    };
    Achievement {
        id: id.into(),
        key: id.into(),
        visible: true,
        name: name.into(),
        description: description.into(),
        rarity: if rare { 2.4 } else { 34.8 },
        points: if rare { 100 } else { 25 },
        kind: Some(if rare {
            AchievementKind::WinCondition
        } else {
            AchievementKind::Progression
        }),
        hardcore_unlocked_at: rare.then(|| "2026-07-01T12:00:00Z".into()),
        group: Some(AchievementGroup {
            id: if rare { "dlc" } else { "base" }.into(),
            name: group.into(),
            ..Default::default()
        }),
        source: Some(if rare {
            AchievementSource::Epic
        } else {
            AchievementSource::RetroAchievements
        }),
        unlocked_at: ts,
        ..Default::default()
    }
}

/// Sample common unlock matching V2 reference (`Explorer`, `34.8%`).
pub(crate) fn sample_common_achievement(name: &str, description: &str, group: &str) -> Achievement {
    sample_ach(name, description, group, false)
}

/// Sample rare unlock matching V2 reference (`Untouchable`, `2.4%`).
pub(crate) fn sample_rare_achievement(name: &str, description: &str, group: &str) -> Achievement {
    sample_ach(name, description, group, true)
}

/// Sample 6-unlock burst to exercise `QUEUE_MAX = 4` + overflow summary card.
pub(crate) fn sample_burst_achievements(
    common_name: &str,
    common_desc: &str,
    rare_name: &str,
    rare_desc: &str,
    group: &str,
) -> Vec<Achievement> {
    let mut out = vec![
        sample_common_achievement(common_name, common_desc, group),
        sample_rare_achievement(rare_name, rare_desc, group),
    ];
    for idx in 3..=6 {
        let mut a = sample_common_achievement(&format!("{common_name} #{idx}"), common_desc, group);
        a.id = format!("preview-burst-{idx}");
        a.key = a.id.clone();
        a.rarity = if idx == 4 { 0.6 } else { 22.0 + idx as f32 };
        out.push(a);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rarity_tier_classifies_thresholds_and_labels() {
        let mut a = Achievement::default();
        assert_eq!(RarityTier::from_achievement(&a), RarityTier::Common);
        a.rarity = 12.0;
        assert_eq!(RarityTier::from_achievement(&a), RarityTier::Common);
        a.rarity = 9.9;
        assert_eq!(RarityTier::from_achievement(&a), RarityTier::Rare);
        a.rarity = 4.2;
        assert_eq!(RarityTier::from_achievement(&a), RarityTier::VeryRare);
        a.rarity = 0.7;
        assert_eq!(RarityTier::from_achievement(&a), RarityTier::UltraRare);
        assert!(RarityTier::Rare.is_rare());
        assert!(!RarityTier::Common.is_rare());
    }

    #[test]
    fn queue_preserves_fifo_order_deduplicates_and_coalesces_bursts() {
        let prefs = AchievementToastPrefs::default();
        let mut q = ToastQueue::default();
        let burst = sample_burst_achievements("Step", "Desc", "Boss", "Hard", "Base");
        let added = q.offer_unlocks("steam:1", &burst, false, &prefs, Some((6, 20)), |a| {
            Toast::new(a, "Portal 2", Some((6, 20)), &prefs)
        });
        assert_eq!(added, 6);
        assert_eq!(
            q.offer_unlocks("steam:1", &burst[..1], false, &prefs, Some((6, 20)), |a| {
                Toast::new(a, "Portal 2", Some((6, 20)), &prefs)
            }),
            0,
            "duplicate unlock ignored"
        );
        assert_eq!(q.waiting(), 5);

        let mut seen = Vec::new();
        while let Some(cur) = q.current() {
            if let Some(extra) = cur.summary_count {
                seen.push(format!("+{extra}"));
            } else {
                seen.push(cur.name.clone());
            }
            if !q.advance() {
                break;
            }
        }
        assert_eq!(seen, vec!["Step", "Boss", "Step #3", "Step #4", "+2"]);
    }

    #[test]
    fn missing_total_or_rarity_omits_counter_track_and_stat_row() {
        let prefs = AchievementToastPrefs::default();
        let mut a = sample_common_achievement("Explorer", "Cross the canyon.", "Base");
        a.rarity = 0.0;
        let t = Toast::new(&a, "Game", Some((12, 0)), &prefs);
        assert!(t.progress.is_none());
        assert!(t.progress_fraction().is_none());
        assert!(!t.has_stat_row());

        let t2 = Toast::new(&a, "Game", Some((12, 40)), &prefs);
        assert_eq!(t2.progress_fraction(), Some(0.3));
        assert_eq!(t2.prev_progress_fraction(), Some(11.0 / 40.0));
    }

    #[test]
    fn detailed_and_compact_dimensions_match_v2_medidas() {
        let mut prefs = AchievementToastPrefs::default();
        let common = sample_common_achievement("Explorer", "Cross the canyon.", "Base");
        let rare = sample_rare_achievement(
            "Untouchable",
            "Defeat the final boss on Hard mode without taking damage or using healing items.",
            "DLC",
        );
        let t_det_c = Toast::new(&common, "Game", Some((12, 40)), &prefs);
        let t_det_r = Toast::new(&rare, "Game", Some((12, 40)), &prefs);
        assert_eq!(card_width_px(t_det_c.mode, None), 436.0);
        assert!((card_height_px(&t_det_c) - 119.0).abs() <= 4.0);
        assert!((card_height_px(&t_det_r) - 138.0).abs() <= 4.0);

        prefs.mode = AchievementToastMode::Compact;
        let t_cmp = Toast::new(&rare, "Game", Some((12, 40)), &prefs);
        assert_eq!(card_width_px(t_cmp.mode, None), 354.0);
        assert_eq!(card_height_px(&t_cmp), 80.0);
        assert!(!t_cmp.has_stat_row());
    }

    #[test]
    fn drain_all_recovers_ready_and_overflow_without_loss() {
        let prefs = AchievementToastPrefs::default();
        let mut q = ToastQueue::default();
        let burst = sample_burst_achievements("Step", "Desc", "Boss", "Hard", "Base");
        q.offer_unlocks("steam:1", &burst, false, &prefs, Some((6, 20)), |a| {
            Toast::new(a, "Portal 2", Some((6, 20)), &prefs)
        });
        let drained = q.drain_all();
        assert_eq!(drained.len(), QUEUE_MAX + 1);
        assert_eq!(drained.last().unwrap().summary_count, Some(2));
        assert!(q.current().is_none());
    }

    #[test]
    fn long_portuguese_title_missing_art_secret_protection_and_3_event_burst() {
        let prefs = AchievementToastPrefs::default();
        let mut long = sample_common_achievement(
            "Conquistador Implacável das Terras Esquecidas do Norte",
            "Complete todos os santuários secretos sem perder uma única vida durante a expedição.",
            "Base",
        );
        long.image_unlocked.clear();
        let t_long = Toast::new(&long, "Hollow Knight", Some((12, 40)), &prefs);
        assert!(
            t_long.image.is_empty(),
            "empty image triggers tinted V2 trophy fallback"
        );
        assert!(
            card_height_px(&t_long) > 130.0,
            "multi-line Portuguese title and description expand logical height cleanly"
        );

        // Secret achievement still locked hides description; unlocked reveals it.
        let mut secret = sample_rare_achievement("Oculto", "Derrote o guardião secreto.", "Base");
        secret.visible = false;
        secret.unlocked_at = None;
        secret.hardcore_unlocked_at = None;
        let t_locked = Toast::new(&secret, "Game", Some((1, 40)), &prefs);
        assert!(t_locked.description.is_empty());
        secret.unlocked_at = Some("2026-07-01T12:00:00Z".into());
        let t_unlocked = Toast::new(&secret, "Game", Some((2, 40)), &prefs);
        assert_eq!(t_unlocked.description, "Derrote o guardião secreto.");

        // Rapid 3-event burst preserves exact FIFO order without coalescing (< QUEUE_MAX).
        let mut q = ToastQueue::default();
        let mut b1 = sample_common_achievement("Primeiro", "Um", "Base");
        b1.id = "b1".into();
        let mut b2 = sample_rare_achievement("Segundo", "Dois", "Base");
        b2.id = "b2".into();
        let mut b3 = sample_common_achievement("Terceiro", "Três", "Base");
        b3.id = "b3".into();
        let burst = [b1, b2, b3];
        assert_eq!(
            q.offer_unlocks("game:pt", &burst, false, &prefs, Some((12, 40)), |a| {
                Toast::new(a, "Jogo", Some((12, 40)), &prefs)
            }),
            3
        );
        let mut names = Vec::new();
        while let Some(c) = q.current() {
            names.push(c.name.clone());
            if !q.advance() {
                break;
            }
        }
        assert_eq!(names, vec!["Primeiro", "Segundo", "Terceiro"]);

        // Narrow viewport breakpoints clamp width cleanly; logical widths stay invariant across DPI scales.
        assert_eq!(
            card_width_px(AchievementToastMode::Detailed, Some(1360.0)),
            436.0
        );
        assert_eq!(
            card_width_px(AchievementToastMode::Detailed, Some(450.0)),
            422.0
        );
        assert_eq!(
            card_width_px(AchievementToastMode::Compact, Some(360.0)),
            332.0
        );
    }

    #[test]
    fn responsive_layout_metrics_and_percent_split_match_v2() {
        use crate::achievement_toast_card::{layout_metrics, split_percent_template};

        let std_det = layout_metrics(AchievementToastMode::Detailed, Some(1360.0));
        assert_eq!(
            (std_det.card_w, std_det.art, std_det.title_px),
            (436.0, 74.0, 21.0)
        );
        assert!(!std_det.hide_tag_icon && !std_det.meta_wrap);

        let narrow_det = layout_metrics(AchievementToastMode::Detailed, Some(470.0));
        assert_eq!(
            (narrow_det.card_w, narrow_det.art, narrow_det.title_px),
            (436.0, 59.0, 19.0)
        );

        let tiny_det = layout_metrics(AchievementToastMode::Detailed, Some(360.0));
        assert_eq!((tiny_det.card_w, tiny_det.art), (332.0, 47.0));
        assert!(tiny_det.hide_tag_icon && tiny_det.meta_wrap);

        let cmp = layout_metrics(AchievementToastMode::Compact, Some(1360.0));
        assert_eq!((cmp.card_w, cmp.art, cmp.title_px), (354.0, 52.0, 18.0));

        assert_eq!(
            split_percent_template("{percent}% of players"),
            ("", "of players")
        );
        assert_eq!(
            split_percent_template("Only {percent}% of players"),
            ("Only", "of players")
        );
        assert_eq!(
            split_percent_template("Apenas {percent}% dos jogadores"),
            ("Apenas", "dos jogadores")
        );
        assert_eq!(
            split_percent_template("Oyuncuların %{percent}'i"),
            ("Oyuncuların", "'i")
        );
    }
}
