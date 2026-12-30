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
mod tests;
