pub(crate) use irori_ui_dialogs::game_model::compat_source::*;
#[cfg(test)]
use {
    crate::hooks::{CompatibilityInfo, PcFeature, SteamDeckStatus},
    irori_extras::anticheat::{AntiCheatInfo, AntiCheatStatus},
    irori_extras::known_fixes::KnownFix,
    irori_extras::wiki::pcgamingwiki::PcFacts,
    irori_extras::wiki::{GameScore, ProtonDbTier, SteamDeckCompat, WikiInfo},
};

#[cfg(test)]
#[path = "compat_source_tests.rs"]
mod tests;
