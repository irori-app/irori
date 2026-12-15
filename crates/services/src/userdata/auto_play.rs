//! Automatic promotion of unstarted games to [`PlayStatus::Playing`] after a
//! qualifying non-crashed play session.

use irori_core::GameId;
use irori_core::util;

use super::{PlayStatus, UserData, UserDataService, apply_play_status};

/// Minimum non-crashed play session length (in seconds) before a game with no
/// active/completed status is automatically promoted to [`PlayStatus::Playing`].
pub const AUTO_PLAYING_MIN_SECS: u64 = 600;

fn auto_promote_playing(d: &mut UserData, primary_key: &str, keys: &[String], now: &str) -> bool {
    let eligible = matches!(
        d.play_status(primary_key),
        None | Some(PlayStatus::NotPlayed | PlayStatus::PlanToPlay)
    );
    if !eligible {
        return false;
    }
    apply_play_status(d, keys, Some(PlayStatus::Playing), now);
    true
}

impl UserDataService {
    /// Promote a game to [`PlayStatus::Playing`] when it has no status yet, or
    /// is marked `NotPlayed` / `PlanToPlay`. Preserves `Playing`, `Beaten`,
    /// `OnHold`, and `Abandoned` without writing to disk.
    pub fn auto_mark_playing(&self, id: &GameId) {
        let now = util::now_rfc3339();
        let primary = id.key();
        let keys = self.keys_with_copies(std::slice::from_ref(id));
        self.update_if(Some(id), |d| auto_promote_playing(d, &primary, &keys, &now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_promote_playing_only_promotes_unstarted_statuses() {
        let mut data = UserData::default();
        let k = vec!["steam:1".to_string()];
        assert!(auto_promote_playing(&mut data, "steam:1", &k, "t1"));
        assert_eq!(data.play_status("steam:1"), Some(PlayStatus::Playing));
        // Already Playing -> no-op.
        assert!(!auto_promote_playing(&mut data, "steam:1", &k, "t2"));

        for start in [PlayStatus::NotPlayed, PlayStatus::PlanToPlay] {
            apply_play_status(&mut data, &k, Some(start), "t3");
            assert!(auto_promote_playing(&mut data, "steam:1", &k, "t4"));
            assert_eq!(data.play_status("steam:1"), Some(PlayStatus::Playing));
        }

        for protected in [
            PlayStatus::Beaten,
            PlayStatus::OnHold,
            PlayStatus::Abandoned,
        ] {
            apply_play_status(&mut data, &k, Some(protected), "t5");
            assert!(!auto_promote_playing(&mut data, "steam:1", &k, "t6"));
            assert_eq!(data.play_status("steam:1"), Some(protected));
        }
    }
}
