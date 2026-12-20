//! Automatic promotion of unstarted games to [`PlayStatus::Playing`] as soon
//! as a session starts, with clean rollback if the game crashes on startup.

use irori_core::GameId;
use irori_core::util;

use super::{PlayStatus, PlayStatusRecord, UserData, UserDataService, apply_play_status};

/// Snapshot needed to roll back an automatic promotion to [`PlayStatus::Playing`]
/// when the game crashes on startup without clobbering any manual status change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AutoPlayRevert {
    previous: Option<PlayStatusRecord>,
    promoted_at: String,
}

fn auto_promote_playing(
    d: &mut UserData,
    primary_key: &str,
    keys: &[String],
    now: &str,
) -> Option<AutoPlayRevert> {
    let eligible = matches!(
        d.play_status(primary_key),
        None | Some(PlayStatus::NotPlayed | PlayStatus::PlanToPlay)
    );
    if !eligible {
        return None;
    }
    let previous = d.play_status.get(primary_key).cloned();
    apply_play_status(d, keys, Some(PlayStatus::Playing), now);
    Some(AutoPlayRevert {
        previous,
        promoted_at: now.to_string(),
    })
}

fn revert_auto_playing_in(
    d: &mut UserData,
    primary_key: &str,
    keys: &[String],
    revert: &AutoPlayRevert,
) -> bool {
    let unchanged = d
        .play_status
        .get(primary_key)
        .is_some_and(|r| r.status == PlayStatus::Playing && r.since == revert.promoted_at);
    if !unchanged {
        return false;
    }
    for key in keys {
        match &revert.previous {
            Some(prev) => {
                d.play_status.insert(key.clone(), prev.clone());
            }
            None => {
                d.play_status.remove(key);
            }
        }
        if let Some(history) = d.status_history.get_mut(key) {
            history
                .retain(|c| !(c.at == revert.promoted_at && c.status == Some(PlayStatus::Playing)));
            if history.is_empty() {
                d.status_history.remove(key);
            }
        }
    }
    true
}

impl UserDataService {
    /// Promote a game to [`PlayStatus::Playing`] when it has no status yet, or
    /// is marked `NotPlayed` / `PlanToPlay`. Preserves `Playing`, `Beaten`,
    /// `OnHold`, and `Abandoned` without writing to disk. Returns a rollback
    /// token when promoted so a startup crash can restore the previous status.
    pub(crate) fn auto_mark_playing(&self, id: &GameId) -> Option<AutoPlayRevert> {
        let now = util::now_rfc3339();
        let primary = id.key();
        let keys = self.keys_with_copies(std::slice::from_ref(id));
        let mut token = None;
        self.update_if(Some(id), |d| {
            token = auto_promote_playing(d, &primary, &keys, &now);
            token.is_some()
        });
        token
    }

    /// Roll back an automatic promotion to [`PlayStatus::Playing`] (e.g., when
    /// the game crashes on startup), unless the user changed the status manually
    /// while it was running.
    pub(crate) fn revert_auto_playing(&self, id: &GameId, revert: &AutoPlayRevert) {
        let primary = id.key();
        let keys = self.keys_with_copies(std::slice::from_ref(id));
        self.update_if(Some(id), |d| {
            revert_auto_playing_in(d, &primary, &keys, revert)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_promote_playing_only_promotes_unstarted_statuses() {
        let mut data = UserData::default();
        let k = vec!["steam:1".to_string()];
        let token = auto_promote_playing(&mut data, "steam:1", &k, "t1");
        assert!(token.is_some());
        assert_eq!(data.play_status("steam:1"), Some(PlayStatus::Playing));
        // Already Playing -> no-op.
        assert!(auto_promote_playing(&mut data, "steam:1", &k, "t2").is_none());

        for start in [PlayStatus::NotPlayed, PlayStatus::PlanToPlay] {
            apply_play_status(&mut data, &k, Some(start), "t3");
            let token = auto_promote_playing(&mut data, "steam:1", &k, "t4");
            assert!(token.is_some());
            assert_eq!(data.play_status("steam:1"), Some(PlayStatus::Playing));
        }

        for protected in [
            PlayStatus::Beaten,
            PlayStatus::OnHold,
            PlayStatus::Abandoned,
        ] {
            apply_play_status(&mut data, &k, Some(protected), "t5");
            assert!(auto_promote_playing(&mut data, "steam:1", &k, "t6").is_none());
            assert_eq!(data.play_status("steam:1"), Some(protected));
        }
    }

    #[test]
    fn revert_restores_previous_status_and_cleans_synthetic_history() {
        let mut data = UserData::default();
        let k = vec!["steam:1".to_string()];

        // Unset -> promoted -> crashed -> restored to None with empty history.
        let token = auto_promote_playing(&mut data, "steam:1", &k, "2026-12-20T10:00:00Z")
            .expect("promoted from None");
        assert!(revert_auto_playing_in(&mut data, "steam:1", &k, &token));
        assert_eq!(data.play_status("steam:1"), None);
        assert!(!data.status_history.contains_key("steam:1"));

        // PlanToPlay -> promoted -> crashed -> restored to PlanToPlay with original timestamp.
        apply_play_status(
            &mut data,
            &k,
            Some(PlayStatus::PlanToPlay),
            "2026-12-01T00:00:00Z",
        );
        let token = auto_promote_playing(&mut data, "steam:1", &k, "2026-12-20T10:05:00Z")
            .expect("promoted from PlanToPlay");
        assert!(revert_auto_playing_in(&mut data, "steam:1", &k, &token));
        let restored = data.play_status.get("steam:1").expect("restored record");
        assert_eq!(restored.status, PlayStatus::PlanToPlay);
        assert_eq!(restored.since, "2026-12-01T00:00:00Z");
        assert_eq!(data.status_history["steam:1"].len(), 1);
    }

    #[test]
    fn revert_does_not_overwrite_manual_status_change_during_session() {
        let mut data = UserData::default();
        let k = vec!["steam:1".to_string()];
        let token = auto_promote_playing(&mut data, "steam:1", &k, "2026-12-20T10:00:00Z")
            .expect("promoted");

        // User manually marks the game as Beaten while it's running.
        apply_play_status(
            &mut data,
            &k,
            Some(PlayStatus::Beaten),
            "2026-12-20T10:00:05Z",
        );
        assert!(!revert_auto_playing_in(&mut data, "steam:1", &k, &token));
        assert_eq!(data.play_status("steam:1"), Some(PlayStatus::Beaten));
    }
}
