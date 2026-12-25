//! Re-export of [`irori_core::overlay_support`] plus parity verification with
//! `irori_services::audio::PER_GAME`.

pub use irori_core::overlay_support::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_volume_support_matches_audio_service() {
        assert_eq!(
            Support::current().game_volume,
            irori_services::audio::PER_GAME
        );
    }
}
