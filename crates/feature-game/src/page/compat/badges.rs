pub(crate) use irori_ui_dialogs::game_model::compat_badges::{
    AnticheatBadge, CompatBadgeTone, anticheat_badge, protondb_tier_accent, protondb_tier_fg,
    tier_label,
};
#[cfg(test)]
use {
    crate::hooks::{AnticheatReport, AnticheatStatus},
    irori_ui_dialogs::game_model::compat_badges::anticheat_badge_for,
};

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
