//! Pure helpers shared by passive in-game notices (achievement unlock toasts)
//! and Big Picture's audio output switcher.

use std::collections::{HashSet, VecDeque};

use irori_core::{Achievement, AchievementToastPrefs};

/// The sound output `step` places from the current one, wrapping around;
/// `None` with fewer than two.
pub fn next_output(
    outputs: &[irori_services::audio::AudioOutput],
    step: i32,
) -> Option<&irori_services::audio::AudioOutput> {
    if outputs.len() < 2 {
        return None;
    }
    let len = outputs.len() as i32;
    let now = outputs.iter().position(|o| o.current).unwrap_or(0) as i32;
    outputs.get((now + step).rem_euclid(len) as usize)
}

/// A line under an unlocked achievement's name, as the user chose them
/// (`iroriAchievementToast`).
#[derive(Debug, Clone, PartialEq)]
pub enum ToastLine {
    /// The game's title.
    Game(String),
    Description(String),
    /// The share of players who have it, in percent, with the store's
    /// word for it ("Rare"; may be empty).
    Rarity {
        percent: f32,
        label: String,
    },
    /// The game's achievements unlocked now, of how many.
    Progress {
        unlocked: usize,
        total: usize,
    },
    Points(u32),
}

/// One passive unlock notice shown over a running game.
#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub name: String,
    /// The achievement's picture; empty for none.
    pub image: String,
    pub lines: Vec<ToastLine>,
}

impl Toast {
    /// The notice for `a`, unlocked in `game`, whose achievements stand at
    /// `progress` (unlocked, total), with the lines `prefs` asks for that
    /// say something.
    pub fn new(
        a: &Achievement,
        game: &str,
        progress: Option<(usize, usize)>,
        prefs: &AchievementToastPrefs,
    ) -> Toast {
        let mut lines = Vec::new();
        if prefs.show_game && !game.is_empty() {
            lines.push(ToastLine::Game(game.to_string()));
        }
        if prefs.show_description && !a.description.trim().is_empty() {
            lines.push(ToastLine::Description(a.description.clone()));
        }
        if prefs.show_rarity && (a.rarity > 0.0 || !a.rarity_label.is_empty()) {
            lines.push(ToastLine::Rarity {
                percent: a.rarity,
                label: a.rarity_label.clone(),
            });
        }
        if prefs.show_progress
            && let Some((unlocked, total)) = progress.filter(|(_, total)| *total > 0)
        {
            lines.push(ToastLine::Progress { unlocked, total });
        }
        if prefs.show_points && a.points > 0 {
            lines.push(ToastLine::Points(a.points));
        }
        Toast {
            name: a.name.clone(),
            image: a.image_unlocked.clone(),
            lines,
        }
    }
}

/// Unlock notices waiting to be shown one after another over a running game.
/// Each unlock is shown once per run of Irori.
#[derive(Debug, Default)]
pub struct Toasts {
    queue: VecDeque<Toast>,
    seen: HashSet<(String, String)>,
}

impl Toasts {
    /// Queue `unlocks` of `game` (its key) not shown yet, in that order.
    /// Returns how many were queued.
    pub fn offer_unlocks<'a>(
        &mut self,
        game: &str,
        unlocks: impl IntoIterator<Item = &'a Achievement>,
        make: impl Fn(&Achievement) -> Toast,
    ) -> usize {
        let mut added = 0;
        for a in unlocks {
            if self.seen.insert((game.to_string(), a.id.clone())) {
                self.queue.push_back(make(a));
                added += 1;
            }
        }
        added
    }

    /// The notice shown now.
    pub fn current(&self) -> Option<&Toast> {
        self.queue.front()
    }

    /// How many wait behind the one shown.
    pub fn waiting(&self) -> usize {
        self.queue.len().saturating_sub(1)
    }

    /// Done with the notice shown; returns whether another follows.
    pub fn advance(&mut self) -> bool {
        self.queue.pop_front();
        !self.queue.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toasts_queue_each_unlock_once_and_advance() {
        let a1 = Achievement {
            id: "a1".into(),
            name: "First Blood".into(),
            description: "Defeat an enemy".into(),
            ..Default::default()
        };
        let a2 = Achievement {
            id: "a2".into(),
            name: "Boss Down".into(),
            ..Default::default()
        };
        let prefs = AchievementToastPrefs::default();
        let mut toasts = Toasts::default();
        assert_eq!(
            toasts.offer_unlocks("steam:1", [&a1, &a2], |a| Toast::new(
                a,
                "Game",
                Some((1, 10)),
                &prefs
            )),
            2
        );
        assert_eq!(
            toasts.offer_unlocks("steam:1", [&a1], |a| Toast::new(
                a,
                "Game",
                Some((1, 10)),
                &prefs
            )),
            0,
            "duplicate unlock ignored"
        );
        assert_eq!(toasts.current().unwrap().name, "First Blood");
        assert_eq!(toasts.waiting(), 1);
        assert!(toasts.advance());
        assert_eq!(toasts.current().unwrap().name, "Boss Down");
        assert!(!toasts.advance());
        assert!(toasts.current().is_none());
    }
}
