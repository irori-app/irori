//! Pure compatibility and anti-cheat badge models shared between the Game Page
//! Hero and the Install Modal header.

use gpui_kit::assets::IconName;
use gpui_kit::{App, Hsla, SharedString};
use irori_ui::components::{
    protondb_tier_accent as ui_protondb_accent, protondb_tier_fg as ui_protondb_fg,
    protondb_tier_label,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use crate::hooks::{AnticheatReport, AnticheatStatus};

/// Short label of a ProtonDB tier ("gold" -> "Gold").
pub(crate) fn tier_label(tier: &str) -> String {
    protondb_tier_label(tier)
}

/// Accent colour for a ProtonDB tier string (official ProtonDB palette).
pub(in crate::page) fn protondb_tier_accent(tier: &str, cx: &App) -> Hsla {
    ui_protondb_accent(tier, cx)
}

/// Legible foreground colour for a ProtonDB tier over `surface`.
pub(in crate::page) fn protondb_tier_fg(tier: &str, surface: Hsla, cx: &App) -> Hsla {
    ui_protondb_fg(tier, &[surface], cx)
}

/// Semantic visual tone shared by compatibility and anti-cheat badges on the
/// Game Page Hero and the Install Modal header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CompatBadgeTone {
    Success,
    Warning,
    Danger,
    Neutral,
}

impl CompatBadgeTone {
    pub(crate) fn accent(self, cx: &App) -> Hsla {
        let c = UiColors::of(cx);
        match self {
            Self::Success => c.success,
            Self::Warning => c.warning,
            Self::Danger => c.danger,
            Self::Neutral => c.muted,
        }
    }
}

/// Compact AreWeAntiCheatYet / anti-cheat badge shared between the Game Page
/// Hero and the Install Modal header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AnticheatBadge {
    pub(crate) label: SharedString,
    pub(crate) tooltip: SharedString,
    pub(crate) tone: CompatBadgeTone,
    pub(crate) icon: IconName,
}

fn short_anticheat_name(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("easy anti-cheat") {
        "EAC"
    } else if trimmed.eq_ignore_ascii_case("valve anti-cheat") {
        "VAC"
    } else {
        trimmed
    }
}

/// Build the compact anti-cheat badge for `report`, returning `None` when
/// there is no known status or anti-cheat product to report.
pub(crate) fn anticheat_badge_for(
    report: &AnticheatReport,
    is_windows: bool,
) -> Option<AnticheatBadge> {
    if report.status == AnticheatStatus::Unknown && report.anticheats.is_empty() {
        return None;
    }
    let short_product: SharedString = report
        .anticheats
        .first()
        .map(|s| short_anticheat_name(s))
        .filter(|s| !s.is_empty())
        .map(|s| SharedString::from(s.to_owned()))
        .unwrap_or_else(|| t("game.compat.anticheat"));
    let status_label = report.status.label();
    let story_only = !is_windows
        && report.online_only.is_some()
        && matches!(
            report.status,
            AnticheatStatus::Broken | AnticheatStatus::Denied
        );
    let (label, tone, icon) = if story_only {
        (
            format!(
                "{short_product} · {}",
                t("game.compat.anticheat_story_only")
            )
            .into(),
            CompatBadgeTone::Warning,
            IconName::ShieldAlert,
        )
    } else {
        let (tone, icon) = match report.status {
            AnticheatStatus::Supported | AnticheatStatus::Running => {
                (CompatBadgeTone::Success, IconName::ShieldCheck)
            }
            AnticheatStatus::Planned => (CompatBadgeTone::Warning, IconName::ShieldAlert),
            AnticheatStatus::Broken | AnticheatStatus::Denied => {
                (CompatBadgeTone::Danger, IconName::ShieldBan)
            }
            AnticheatStatus::Unknown => (CompatBadgeTone::Neutral, IconName::ShieldAlert),
        };
        (
            format!("{short_product} · {status_label}").into(),
            tone,
            icon,
        )
    };
    let full_products = report.anticheats.join(", ");
    let base_tip = if full_products.is_empty() {
        t_args(
            "game.header.anticheat_tip_unnamed",
            &[("status", &status_label)],
        )
    } else {
        t_args(
            "game.header.anticheat_tip",
            &[("products", &full_products), ("status", &status_label)],
        )
    };
    let tooltip = match (!is_windows).then(|| report.online_only_note()).flatten() {
        Some(note) => format!("{base_tip}\n{note}").into(),
        None => base_tip,
    };
    Some(AnticheatBadge {
        label,
        tooltip,
        tone,
        icon,
    })
}

pub(crate) fn anticheat_badge(report: &AnticheatReport) -> Option<AnticheatBadge> {
    anticheat_badge_for(report, cfg!(windows))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anticheat_badge_covers_all_statuses_and_omits_empty_unknown() {
        crate::i18n::register();

        let empty_unknown = AnticheatReport::new(AnticheatStatus::Unknown);
        assert!(anticheat_badge_for(&empty_unknown, false).is_none());

        let mut eac = AnticheatReport::new(AnticheatStatus::Supported);
        eac.anticheats = vec!["Easy Anti-Cheat".into()];
        let badge = anticheat_badge_for(&eac, false).expect("supported EAC badge");
        assert_eq!(badge.label.as_ref(), "EAC · Supported");
        assert_eq!(badge.tone, CompatBadgeTone::Success);
        assert!(badge.tooltip.contains("Easy Anti-Cheat"));
        assert!(badge.tooltip.contains("AreWeAntiCheatYet"));

        let mut story = AnticheatReport::new(AnticheatStatus::Broken);
        story.anticheats = vec!["BattlEye".into()];
        story.online_only = Some("Frontier Online".into());
        let badge = anticheat_badge_for(&story, false).expect("story-only badge");
        assert_eq!(badge.label.as_ref(), "BattlEye · Story only");
        assert_eq!(badge.tone, CompatBadgeTone::Warning);

        let mut denied = AnticheatReport::new(AnticheatStatus::Denied);
        denied.anticheats = vec!["Vanguard".into()];
        let badge = anticheat_badge_for(&denied, false).expect("denied badge");
        assert_eq!(badge.label.as_ref(), "Vanguard · Denied");
        assert_eq!(badge.tone, CompatBadgeTone::Danger);
    }
}
