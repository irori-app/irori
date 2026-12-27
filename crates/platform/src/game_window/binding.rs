//! Only the launch owning the original foreground can lend the drawer focus.
//! Resolve this before touching a window, then recheck before every focus change.

use std::collections::HashSet;
use std::time::Instant;

use irori_core::GameId;

use crate::audio::{GameProcess, session_pids};
use crate::follow::Proc;

/// Watched launches expose live game PIDs, never a shared client tree. For a
/// direct launch, a reused or missing parent must not authorize its new children.
pub(super) fn drawer_pids(process: &GameProcess, table: &[Proc]) -> HashSet<u32> {
    let root = process.pid;
    let tracked = || {
        process
            .extra_pids
            .iter()
            .copied()
            .filter(|&pid| pid != 0)
            .collect()
    };
    if root == 0 {
        return tracked();
    }
    let Some(parent) = table.iter().find(|p| p.pid == root) else {
        // The launcher exited. Only trust the live handoff snapshot.
        return tracked();
    };
    // since is the second before launch. A process created after that launch
    // cannot be its original root, even if Windows recycled the PID.
    if parent.start < process.since || parent.start > process.since.saturating_add(1) {
        return HashSet::new();
    }
    session_pids(table, root, parent.start)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForegroundWindow {
    pub(super) hwnd: usize,
    pub(super) thread: u32,
    pub(super) pid: u32,
    pub(super) created: u64,
}

#[derive(Debug, Clone)]
pub struct DrawerTarget {
    pub(super) window: ForegroundWindow,
    pub(super) game: GameId,
    pub(super) started: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawerFocus {
    /// Can open, or fall back if the opening failed.
    Game,
    /// Can handle input and hand focus back on explicit close.
    Drawer,
    /// Stale session, dead window or user switched away. Do nothing.
    Lost,
}

impl ForegroundWindow {
    pub(super) fn owner(
        self,
        launches: impl IntoIterator<Item = (GameId, Instant, HashSet<u32>)>,
    ) -> Option<DrawerTarget> {
        let mut candidates = launches
            .into_iter()
            .filter(|(_, _, pids)| pids.contains(&self.pid));
        let (game, started, _) = candidates.next()?;
        // A shared launcher might be in two process trees. Never guess.
        candidates.next().is_none().then_some(DrawerTarget {
            window: self,
            game,
            started,
        })
    }
}

impl DrawerTarget {
    pub(super) fn classify(
        &self,
        live: Option<ForegroundWindow>,
        session: Option<Instant>,
        foreground: usize,
        drawer: Option<usize>,
    ) -> DrawerFocus {
        if session != Some(self.started) || live != Some(self.window) || foreground == 0 {
            DrawerFocus::Lost
        } else if foreground == self.window.hwnd {
            DrawerFocus::Game
        } else if Some(foreground) == drawer {
            DrawerFocus::Drawer
        } else {
            DrawerFocus::Lost
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::Runner;
    use std::time::Duration;

    const WINDOW: ForegroundWindow = ForegroundWindow {
        hwnd: 2,
        thread: 9,
        pid: 10,
        created: 21,
    };
    const PANEL: usize = 4;

    #[test]
    fn rejects_zero_or_recycled_launcher_roots_but_honors_live_handoffs() {
        let mut game = GameProcess {
            pid: 10,
            since: 10,
            extra_pids: vec![42],
            #[cfg(windows)]
            handoff: None,
        };
        let table = [
            Proc {
                pid: 10,
                parent: Some(0),
                start: 11,
            },
            Proc {
                pid: 20,
                parent: Some(10),
                start: 12,
            },
            Proc {
                pid: 30,
                parent: Some(0),
                start: 15,
            },
        ];
        assert_eq!(drawer_pids(&game, &table), HashSet::from([10, 20]));
        for start in [1, 12] {
            let mut reused = table;
            reused[0].start = start;
            assert!(drawer_pids(&game, &reused).is_empty());
        }
        assert_eq!(drawer_pids(&game, &[]), HashSet::from([42]));
        game.pid = 0;
        assert_eq!(drawer_pids(&game, &table), HashSet::from([42]));
        game.extra_pids.clear();
        assert!(drawer_pids(&game, &table).is_empty());
    }

    #[test]
    fn selects_the_foreground_descendant_not_the_newest_game_or_a_shared_launcher() {
        let started = Instant::now();
        let a = (
            GameId::new(Runner::Gog, "a"),
            started,
            HashSet::from([1, 10]),
        );
        let b = (
            GameId::new(Runner::Gog, "b"),
            started + Duration::from_secs(1),
            HashSet::from([1, 20]),
        );
        let launches = [b, a.clone()];
        let target = WINDOW.owner(launches.clone()).unwrap();
        assert_eq!((target.game, target.started), (a.0, a.1));
        for pid in [1, 99] {
            assert!(
                ForegroundWindow { pid, ..WINDOW }
                    .owner(launches.clone())
                    .is_none()
            );
        }
    }

    #[test]
    fn only_a_verified_drawer_can_restore_and_only_the_original_game_can_fall_back() {
        let start = Instant::now();
        let target = WINDOW
            .owner([(GameId::new(Runner::Gog, "a"), start, HashSet::from([10]))])
            .unwrap();
        let classify = |front| target.classify(Some(WINDOW), Some(start), front, Some(PANEL));
        assert_eq!(classify(WINDOW.hwnd), DrawerFocus::Game); // refusal
        assert_eq!(classify(PANEL), DrawerFocus::Drawer);
        assert_eq!(classify(9), DrawerFocus::Lost); // Alt+Tab
        assert_eq!(classify(0), DrawerFocus::Lost);
        assert_eq!(
            target.classify(Some(WINDOW), Some(start), PANEL, None),
            DrawerFocus::Lost
        );
        for front in [WINDOW.hwnd, PANEL] {
            for live in [
                None,
                Some(ForegroundWindow { hwnd: 92, ..WINDOW }),
                Some(ForegroundWindow {
                    thread: 86,
                    ..WINDOW
                }),
                Some(ForegroundWindow { pid: 81, ..WINDOW }),
                Some(ForegroundWindow {
                    created: 22,
                    ..WINDOW
                }),
            ] {
                assert_eq!(
                    target.classify(live, Some(start), front, Some(PANEL)),
                    DrawerFocus::Lost
                );
            }
            for session in [None, Some(start + Duration::from_millis(1))] {
                assert_eq!(
                    target.classify(Some(WINDOW), session, front, Some(PANEL)),
                    DrawerFocus::Lost
                );
            }
        }
    }
}
