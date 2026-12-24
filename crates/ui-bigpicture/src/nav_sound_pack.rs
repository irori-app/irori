//! Custom UI sound pack cue name mapping for Big Picture
//! (`iroriBigPicture.customSoundPack`), delegating cached filesystem lookup to
//! `irori_services::media::resolve_sound_pack_cue`.

use std::path::{Path, PathBuf};

use crate::nav_sound::Cue;

/// Ordered candidate filenames for each [`Cue`]: Irori native names first,
/// then Steam Deck AudioLoader pack names.
pub fn candidate_names(cue: Cue) -> &'static [&'static str] {
    match cue {
        Cue::Move => &["move.wav", "deck_ui_navigation.wav", "nav.wav"],
        Cue::Bump => &[
            "bump.wav",
            "deck_ui_bumper_end_02.wav",
            "deck_ui_bumper_end_01.wav",
        ],
        Cue::Confirm => &[
            "confirm.wav",
            "deck_ui_misc_01.wav",
            "deck_ui_default_activation.wav",
        ],
        Cue::Back => &[
            "back.wav",
            "deck_ui_misc_08.wav",
            "deck_ui_side_menu_fly_out.wav",
        ],
        Cue::Tab => &["tab.wav", "deck_ui_tab_transition_01.wav"],
        Cue::MenuOpen => &[
            "open.wav",
            "menu-open.wav",
            "deck_ui_show_modal.wav",
            "deck_ui_side_menu_fly_in.wav",
        ],
        Cue::MenuClose => &[
            "close.wav",
            "menu-close.wav",
            "deck_ui_hide_modal.wav",
            "deck_ui_side_menu_fly_out.wav",
        ],
        Cue::KeyboardOpen => &["kb-open.wav", "open.wav", "deck_ui_show_modal.wav"],
        Cue::KeyboardKey => &["kb-key.wav", "deck_ui_typing.wav", "move.wav"],
        Cue::KeyboardBackspace => &["kb-back.wav", "deck_ui_bumper_end_02.wav", "back.wav"],
        Cue::Toggle => &[
            "toggle.wav",
            "deck_ui_switch_toggle_on.wav",
            "deck_ui_misc_01.wav",
        ],
        Cue::Launch => &["launch.wav", "deck_ui_launch_game.wav", "confirm.wav"],
    }
}

pub fn resolve_custom_cue(dir: &Path, cue: Cue) -> Option<PathBuf> {
    irori_services_media_tuning::resolve_sound_pack_cue(dir, candidate_names(cue))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cue_has_irori_and_audioloader_candidates() {
        for cue in Cue::ALL {
            assert!(candidate_names(cue).len() >= 2, "{cue:?}");
        }
    }
}
