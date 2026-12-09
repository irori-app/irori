//! What the in-game overlay shows and where its focus is, without drawing:
//! the tabs and their rows, the question before quitting the game, what is
//! next among a game's achievements and the queue of unlock notices with
//! the lines each shows. Pure logic, tested without a window.

use std::collections::{HashSet, VecDeque};

use irori_core::{Achievement, AchievementToastPrefs};

use crate::gamepad::GamepadInput;

/// The overlay's tabs, in the order LB/RB walk them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tab {
    Home,
    Screenshots,
    Achievements,
    Journal,
    /// The connected controllers: battery, and turning a Bluetooth one off.
    Controllers,
}

impl Tab {
    pub const ALL: [Tab; 5] = [
        Tab::Home,
        Tab::Screenshots,
        Tab::Achievements,
        Tab::Journal,
        Tab::Controllers,
    ];

    fn index(self) -> usize {
        Self::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }

    /// The tab `step` places along, wrapping around.
    pub fn step(self, step: isize) -> Tab {
        let len = Self::ALL.len() as isize;
        Self::ALL[(self.index() as isize + step).rem_euclid(len) as usize]
    }
}

/// The rows of the Home tab, in the order they can show (see
/// [`home_rows`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeRow {
    SystemVolume,
    GameVolume,
    /// The sound output: Left and Right switch to the previous and next.
    Output,
    /// The default microphone: A mutes it, Left and Right change its level.
    Microphone,
    /// The microphone in use: Left and Right switch to another.
    Input,
    /// Show or hide MangoHud (A).
    MangoHud,
    /// MangoHud's frame limit: Left and Right step through [`FRAME_LIMITS`].
    FrameLimit,
    Screenshot,
    /// A screenshot and a journal note to write later.
    MarkMoment,
    /// Save a clip of the replay buffer recording this session.
    SaveReplay,
    /// The game's play status: Left and Right (or A) step through them.
    PlayStatus,
    /// Close the overlay and bring the game's window to the front.
    BackToGame,
    BackToIrori,
    QuitGame,
}

impl HomeRow {
    /// Every row, in their order.
    pub const ALL: [HomeRow; 14] = [
        HomeRow::SystemVolume,
        HomeRow::GameVolume,
        HomeRow::Output,
        HomeRow::Microphone,
        HomeRow::Input,
        HomeRow::MangoHud,
        HomeRow::FrameLimit,
        HomeRow::Screenshot,
        HomeRow::MarkMoment,
        HomeRow::SaveReplay,
        HomeRow::PlayStatus,
        HomeRow::BackToGame,
        HomeRow::BackToIrori,
        HomeRow::QuitGame,
    ];

    /// Whether Left and Right change this row's value.
    pub fn adjusts(self) -> bool {
        matches!(
            self,
            HomeRow::SystemVolume
                | HomeRow::GameVolume
                | HomeRow::Output
                | HomeRow::Microphone
                | HomeRow::Input
                | HomeRow::PlayStatus
                | HomeRow::FrameLimit
        )
    }
}

/// What decides which Home rows show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HomeContext {
    /// The computer has a microphone (one was read).
    pub microphone: bool,
    /// The replay buffer records this session.
    pub replay: bool,
    /// MangoHud runs with the game and Irori can change it.
    pub mangohud: Option<irori_services::mangohud::MangoState>,
}

/// The Home tab's rows for `cx`: the microphone's only with one, saving a
/// clip only while the replay buffer records.
pub fn home_rows(cx: HomeContext) -> Vec<HomeRow> {
    HomeRow::ALL
        .into_iter()
        .filter(|row| match row {
            HomeRow::Microphone | HomeRow::Input => cx.microphone,
            HomeRow::SaveReplay => cx.replay,
            HomeRow::MangoHud => cx.mangohud.is_some(),
            // Another limiter limits the session: changing MangoHud's would add one.
            HomeRow::FrameLimit => cx.mangohud.is_some_and(|m| m.limits),
            _ => true,
        })
        .collect()
}

/// The frame limits the overlay steps through, after "no limit".
pub const FRAME_LIMITS: [u32; 10] = [30, 40, 45, 50, 60, 72, 90, 120, 144, 165];

/// The limit one step from `current` (`None` is "no limit", before the
/// lowest; one step down from it wraps to the highest, and up from the
/// highest back to none). A limit not in [`FRAME_LIMITS`] moves to the
/// nearest one that way.
pub fn next_limit(current: Option<u32>, step: i32) -> Option<u32> {
    match (current, step >= 0) {
        (None, true) => FRAME_LIMITS.first().copied(),
        (None, false) => FRAME_LIMITS.last().copied(),
        (Some(now), true) => FRAME_LIMITS.iter().copied().find(|l| *l > now),
        (Some(now), false) => FRAME_LIMITS.iter().rev().copied().find(|l| *l < now),
    }
}

/// The play status `step` places from `current` (none counts as before
/// the first), wrapping around.
pub fn next_status(
    current: Option<irori_services::PlayStatus>,
    step: i32,
) -> irori_services::PlayStatus {
    use irori_services::PlayStatus;
    let len = PlayStatus::ALL.len() as i32;
    let now = current
        .and_then(|s| PlayStatus::ALL.iter().position(|p| *p == s))
        .map_or(-1, |ix| ix as i32);
    let next = if now < 0 && step < 0 {
        len - 1
    } else {
        (now + step).rem_euclid(len)
    };
    PlayStatus::ALL[next as usize]
}

/// The output `step` places from the current one in `outputs` (by
/// [`AudioOutput::current`]), wrapping around; `None` with fewer than two.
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

/// How many screenshots a row of the Screenshots tab holds.
pub const SHOT_COLUMNS: usize = 3;

/// The two answers to "Quit the game?".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Cancel,
    Quit,
}

/// What an input asks the overlay to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Nothing changed.
    None,
    /// Focus, tab or question changed: draw again.
    Moved,
    /// Close the overlay.
    Close,
    /// Run the focused row of `tab`.
    Activate(Tab, usize),
    /// Move a Home tab volume by `step` units (negative is quieter).
    Adjust(HomeRow, i32),
    /// The player confirmed quitting the game.
    Quit,
}

/// The overlay's focus: the tab shown, the focused row of each tab and the
/// question before quitting, if it is asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nav {
    tab: Tab,
    focus: [usize; Tab::ALL.len()],
    confirm: Option<Choice>,
    /// The Home tab's rows now (see [`home_rows`]).
    home: Vec<HomeRow>,
}

impl Default for Nav {
    fn default() -> Self {
        Self {
            tab: Tab::Home,
            focus: [0; Tab::ALL.len()],
            confirm: None,
            home: HomeRow::ALL.to_vec(),
        }
    }
}

impl Nav {
    pub fn tab(&self) -> Tab {
        self.tab
    }

    /// The focused row of `tab`, within `rows` rows.
    pub fn focus(&self, tab: Tab, rows: usize) -> usize {
        self.focus[tab.index()].min(rows.saturating_sub(1))
    }

    /// The Home tab's rows.
    pub fn home(&self) -> &[HomeRow] {
        &self.home
    }

    /// The Home row at `ix`.
    pub fn home_row(&self, ix: usize) -> Option<HomeRow> {
        self.home.get(ix).copied()
    }

    /// Show `rows` on the Home tab, keeping the focus on the row it was on
    /// when that row stays.
    pub fn set_home(&mut self, rows: Vec<HomeRow>) {
        if rows == self.home {
            return;
        }
        let ix = Tab::Home.index();
        let focused = self.home.get(self.focus[ix]).copied();
        self.focus[ix] = focused
            .and_then(|row| rows.iter().position(|r| *r == row))
            .unwrap_or(0);
        self.home = rows;
    }

    /// The question before quitting and its focused answer, when asked.
    pub fn confirm(&self) -> Option<Choice> {
        self.confirm
    }

    /// Show `tab` (a click on it).
    pub fn show(&mut self, tab: Tab) {
        self.tab = tab;
        self.confirm = None;
    }

    /// Focus `row` of the shown tab (a click on it).
    pub fn set_focus(&mut self, row: usize) {
        self.focus[self.tab.index()] = row;
    }

    /// Ask before quitting, with Cancel focused.
    pub fn ask_quit(&mut self) {
        self.confirm = Some(Choice::Cancel);
    }

    /// Stop asking.
    pub fn cancel_quit(&mut self) {
        self.confirm = None;
    }

    /// Handle one input. `rows` is how many rows the shown tab has now.
    pub fn input(&mut self, input: GamepadInput, rows: usize) -> Action {
        use GamepadInput::*;
        if input == Guide {
            return Action::Close;
        }
        if let Some(choice) = self.confirm {
            return match input {
                Left | Right | Up | Down => {
                    self.confirm = Some(match choice {
                        Choice::Cancel => Choice::Quit,
                        Choice::Quit => Choice::Cancel,
                    });
                    Action::Moved
                }
                Confirm => {
                    self.confirm = None;
                    match choice {
                        Choice::Cancel => Action::Moved,
                        Choice::Quit => Action::Quit,
                    }
                }
                Back => {
                    self.confirm = None;
                    Action::Moved
                }
                _ => Action::None,
            };
        }
        let ix = self.tab.index();
        let focus = self.focus(self.tab, rows);
        let columns = if self.tab == Tab::Screenshots {
            SHOT_COLUMNS
        } else {
            1
        };
        let move_to = |to: usize, nav: &mut Self| {
            if to == focus || to >= rows {
                Action::None
            } else {
                nav.focus[ix] = to;
                Action::Moved
            }
        };
        match input {
            Back => Action::Close,
            PrevPage | NextPage => {
                self.tab = self.tab.step(if input == PrevPage { -1 } else { 1 });
                Action::Moved
            }
            Up => match focus.checked_sub(columns) {
                Some(to) => move_to(to, self),
                None => Action::None,
            },
            Down => move_to(focus + columns, self),
            Left | Right => {
                let step = if input == Left { -1 } else { 1 };
                if self.tab == Tab::Home {
                    match self.home.get(focus).copied() {
                        Some(row) if row.adjusts() => Action::Adjust(row, step),
                        _ => Action::None,
                    }
                } else if columns > 1 {
                    match focus.checked_add_signed(step as isize) {
                        Some(to) => move_to(to, self),
                        None => Action::None,
                    }
                } else {
                    Action::None
                }
            }
            Confirm if rows > 0 => Action::Activate(self.tab, focus),
            _ => Action::None,
        }
    }
}

/// How many achievements of `list` are unlocked, of how many.
pub fn progress(list: &[Achievement]) -> (usize, usize) {
    (list.iter().filter(|a| a.is_unlocked()).count(), list.len())
}

/// The locked achievements to aim for next, at most `count`: those with
/// progress first (furthest along first), then the ones most players have.
/// Hidden ones come last, since their names say nothing yet. Those of a set
/// the player can't earn (a DLC they don't own) aren't next.
pub fn next_up(list: &[Achievement], count: usize) -> Vec<&Achievement> {
    let mut locked: Vec<&Achievement> = list
        .iter()
        .filter(|a| !a.is_unlocked() && !a.is_unearnable())
        .collect();
    irori_core::util::sort_by(&mut locked, |a, b| {
        b.visible
            .cmp(&a.visible)
            .then_with(|| {
                let (pa, pb) = (a.progress.unwrap_or(-1.0), b.progress.unwrap_or(-1.0));
                pb.total_cmp(&pa)
            })
            .then_with(|| b.rarity.total_cmp(&a.rarity))
            .then_with(|| a.name.cmp(&b.name))
    });
    locked.truncate(count);
    locked
}

/// When an achievement was unlocked, in Unix seconds (the earlier mode's).
fn unlocked_at(a: &Achievement) -> Option<i64> {
    [&a.unlocked_at, &a.hardcore_unlocked_at]
        .into_iter()
        .flatten()
        .filter_map(|t| irori_core::util::parse_rfc3339(t))
        .min()
}

/// The achievements of `list` unlocked at `since` or later, oldest first.
pub fn unlocked_since(list: &[Achievement], since: i64) -> Vec<&Achievement> {
    let mut out: Vec<(i64, &Achievement)> = list
        .iter()
        .filter_map(|a| Some((unlocked_at(a)?, a)))
        .filter(|(at, _)| *at >= since)
        .collect();
    irori_core::util::sort_by_key(&mut out, |(at, _)| *at);
    out.into_iter().map(|(_, a)| a).collect()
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

/// One unlock notice, in the overlay's corner or over the game.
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

/// Unlock notices waiting to be shown, one after another, by the overlay
/// or over the game. Each unlock is shown once per run of Irori, however
/// often the overlay opens.
#[derive(Debug, Default)]
pub struct Toasts {
    queue: VecDeque<Toast>,
    seen: HashSet<(String, String)>,
}

impl Toasts {
    /// Queue the unlocks of `game` (its key) in `list` made at `since` or
    /// later and not shown yet, each as `make` puts it. Returns how many
    /// were queued.
    pub fn offer(
        &mut self,
        game: &str,
        list: &[Achievement],
        since: i64,
        make: impl Fn(&Achievement) -> Toast,
    ) -> usize {
        self.offer_unlocks(game, unlocked_since(list, since), make)
    }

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
    use GamepadInput::*;

    #[test]
    fn shoulders_walk_the_tabs_around() {
        let mut nav = Nav::default();
        assert_eq!(nav.tab(), Tab::Home);
        assert_eq!(nav.input(NextPage, 5), Action::Moved);
        assert_eq!(nav.tab(), Tab::Screenshots);
        nav.input(PrevPage, 0);
        nav.input(PrevPage, 5);
        assert_eq!(nav.tab(), Tab::Controllers, "wraps around");
        nav.input(NextPage, 0);
        assert_eq!(nav.tab(), Tab::Home);
    }

    #[test]
    fn home_rows_move_activate_and_adjust() {
        let mut nav = Nav::default();
        let rows = HomeRow::ALL.len();
        assert_eq!(nav.input(Up, rows), Action::None, "at the top");
        assert_eq!(
            nav.input(Right, rows),
            Action::Adjust(HomeRow::SystemVolume, 1)
        );
        assert_eq!(nav.input(Down, rows), Action::Moved);
        assert_eq!(
            nav.input(Left, rows),
            Action::Adjust(HomeRow::GameVolume, -1)
        );
        nav.input(Down, rows);
        assert_eq!(nav.input(Right, rows), Action::Adjust(HomeRow::Output, 1));
        nav.input(Down, rows);
        assert_eq!(
            nav.input(Left, rows),
            Action::Adjust(HomeRow::Microphone, -1)
        );
        nav.input(Down, rows);
        assert_eq!(nav.input(Right, rows), Action::Adjust(HomeRow::Input, 1));
        nav.input(Down, rows);
        assert_eq!(nav.input(Right, rows), Action::None, "MangoHud: a switch");
        assert_eq!(nav.input(Confirm, rows), Action::Activate(Tab::Home, 5));
        assert_eq!(nav.home_row(5), Some(HomeRow::MangoHud));
        nav.input(Down, rows);
        assert_eq!(
            nav.input(Left, rows),
            Action::Adjust(HomeRow::FrameLimit, -1)
        );
        nav.input(Down, rows);
        assert_eq!(nav.input(Right, rows), Action::None, "not a value");
        assert_eq!(nav.home_row(7), Some(HomeRow::Screenshot));
        assert_eq!(nav.home_row(8), Some(HomeRow::MarkMoment));
        for _ in 0..10 {
            nav.input(Down, rows);
        }
        assert_eq!(nav.focus(Tab::Home, rows), rows - 1, "stops at the bottom");
        assert_eq!(nav.input(Back, rows), Action::Close);
        assert_eq!(nav.input(Guide, rows), Action::Close);
    }

    #[test]
    fn the_microphone_rows_show_with_a_microphone_and_the_focus_stays_put() {
        let without = home_rows(HomeContext::default());
        assert!(!without.contains(&HomeRow::Microphone) && !without.contains(&HomeRow::Input));
        assert!(!without.contains(&HomeRow::SaveReplay), "no replay buffer");
        let with = home_rows(HomeContext {
            microphone: true,
            ..Default::default()
        });
        assert!(with.contains(&HomeRow::Microphone) && with.contains(&HomeRow::Input));
        let all = home_rows(HomeContext {
            microphone: true,
            replay: true,
            mangohud: Some(irori_services::mangohud::MangoState {
                limits: true,
                ..Default::default()
            }),
        });
        assert_eq!(all, HomeRow::ALL);
        assert!(all.contains(&HomeRow::BackToGame) && all.contains(&HomeRow::PlayStatus));

        let mut nav = Nav::default();
        nav.set_home(without.clone());
        // Focus "Back to Irori", then a microphone appears above it.
        let back = without
            .iter()
            .position(|r| *r == HomeRow::BackToIrori)
            .unwrap();
        nav.set_focus(back);
        nav.set_home(with.clone());
        let focus = nav.focus(Tab::Home, with.len());
        assert_eq!(nav.home_row(focus), Some(HomeRow::BackToIrori));
        // Focused on the microphone when it goes: back to the top.
        let mic = with.iter().position(|r| *r == HomeRow::Microphone).unwrap();
        nav.set_focus(mic);
        nav.set_home(without);
        assert_eq!(nav.focus(Tab::Home, 6), 0);
    }

    #[test]
    fn frame_limits_step_through_the_presets_and_none() {
        assert_eq!(next_limit(None, 1), Some(30));
        assert_eq!(next_limit(Some(30), 1), Some(40));
        assert_eq!(next_limit(Some(165), 1), None, "past the highest: none");
        assert_eq!(next_limit(None, -1), Some(165));
        assert_eq!(next_limit(Some(30), -1), None);
        // A limit of the user's own moves to the nearest preset.
        assert_eq!(next_limit(Some(100), 1), Some(120));
        assert_eq!(next_limit(Some(100), -1), Some(90));

        use irori_services::mangohud::MangoState;
        let shown = |limits| HomeContext {
            mangohud: Some(MangoState {
                visible: true,
                fps_limit: None,
                limits,
            }),
            ..Default::default()
        };
        let rows = home_rows(shown(true));
        assert!(rows.contains(&HomeRow::MangoHud) && rows.contains(&HomeRow::FrameLimit));
        let rows = home_rows(shown(false));
        assert!(rows.contains(&HomeRow::MangoHud) && !rows.contains(&HomeRow::FrameLimit));
        let rows = home_rows(HomeContext::default());
        assert!(!rows.contains(&HomeRow::MangoHud), "no MangoHud");
    }

    #[test]
    fn play_statuses_step_around() {
        use irori_services::PlayStatus;
        assert_eq!(next_status(None, 1), PlayStatus::ALL[0]);
        assert_eq!(next_status(None, -1), PlayStatus::Abandoned);
        assert_eq!(
            next_status(Some(PlayStatus::Playing), 1),
            PlayStatus::OnHold
        );
        assert_eq!(
            next_status(Some(PlayStatus::Abandoned), 1),
            PlayStatus::NotPlayed,
            "wraps"
        );
        assert_eq!(
            next_status(Some(PlayStatus::NotPlayed), -1),
            PlayStatus::Abandoned
        );
        let mut nav = Nav::default();
        let rows = HomeRow::ALL.to_vec();
        let at = rows.iter().position(|r| *r == HomeRow::PlayStatus).unwrap();
        nav.set_home(rows.clone());
        nav.set_focus(at);
        assert_eq!(
            nav.input(Right, rows.len()),
            Action::Adjust(HomeRow::PlayStatus, 1)
        );
    }

    #[test]
    fn controllers_have_a_tab_after_the_journal() {
        let mut nav = Nav::default();
        nav.show(Tab::Journal);
        nav.input(NextPage, 1);
        assert_eq!(nav.tab(), Tab::Controllers);
        assert_eq!(nav.input(Confirm, 2), Action::Activate(Tab::Controllers, 0));
        assert_eq!(nav.input(Confirm, 0), Action::None, "no controller");
        nav.input(NextPage, 2);
        assert_eq!(nav.tab(), Tab::Home, "wraps around");
    }

    #[test]
    fn outputs_cycle_from_the_current_one() {
        use irori_services::audio::AudioOutput;
        let out = |id: &str, current: bool| AudioOutput {
            id: id.into(),
            name: id.into(),
            current,
        };
        let outputs = [out("a", false), out("b", true), out("c", false)];
        let id = |o: Option<&AudioOutput>| o.map(|o| o.id.clone());
        assert_eq!(id(next_output(&outputs, 1)), Some("c".into()));
        assert_eq!(id(next_output(&outputs, -1)), Some("a".into()));
        assert_eq!(id(next_output(&outputs, 2)), Some("a".into()), "wraps");
        assert_eq!(next_output(&outputs[..1], 1), None, "nothing to switch to");
    }

    #[test]
    fn quitting_asks_first_with_cancel_focused() {
        let mut nav = Nav::default();
        nav.ask_quit();
        assert_eq!(nav.confirm(), Some(Choice::Cancel));
        assert_eq!(nav.input(NextPage, 5), Action::None, "tabs wait");
        assert_eq!(nav.input(Confirm, 5), Action::Moved, "Cancel");
        assert_eq!(nav.confirm(), None);
        nav.ask_quit();
        assert_eq!(nav.input(Back, 5), Action::Moved);
        assert_eq!(nav.confirm(), None);
        nav.ask_quit();
        assert_eq!(nav.input(Right, 5), Action::Moved);
        assert_eq!(nav.confirm(), Some(Choice::Quit));
        assert_eq!(nav.input(Confirm, 5), Action::Quit);
        assert_eq!(nav.confirm(), None);
        nav.ask_quit();
        assert_eq!(nav.input(Guide, 5), Action::Close, "Guide still closes");
    }

    #[test]
    fn screenshots_move_through_a_grid() {
        let mut nav = Nav::default();
        nav.show(Tab::Screenshots);
        let rows = 7;
        assert_eq!(nav.input(Left, rows), Action::None);
        nav.input(Right, rows);
        nav.input(Down, rows);
        assert_eq!(nav.focus(Tab::Screenshots, rows), 1 + SHOT_COLUMNS);
        assert_eq!(nav.input(Down, rows), Action::None, "no shot below");
        nav.input(Up, rows);
        assert_eq!(nav.focus(Tab::Screenshots, rows), 1);
        assert_eq!(
            nav.input(Confirm, rows),
            Action::Activate(Tab::Screenshots, 1)
        );
        assert_eq!(nav.input(Confirm, 0), Action::None, "nothing to open");
        assert_eq!(nav.focus(Tab::Screenshots, 1), 0, "clamped to what is left");
        assert_eq!(nav.focus(Tab::Home, 5), 0, "each tab keeps its own focus");
    }

    fn achievement(
        id: &str,
        unlocked: Option<&str>,
        progress: Option<f32>,
        rarity: f32,
    ) -> Achievement {
        Achievement {
            id: id.into(),
            name: id.to_uppercase(),
            visible: true,
            unlocked_at: unlocked.map(String::from),
            progress,
            rarity,
            ..Default::default()
        }
    }

    #[test]
    fn next_up_prefers_progress_then_common_ones() {
        let mut hidden = achievement("hidden", None, Some(0.9), 90.0);
        hidden.visible = false;
        let list = vec![
            achievement("done", Some("2026-01-01T00:00:00Z"), None, 50.0),
            achievement("rare", None, None, 2.0),
            achievement("common", None, None, 60.0),
            achievement("half", None, Some(0.5), 1.0),
            achievement("most", None, Some(0.8), 1.0),
            hidden,
        ];
        assert_eq!(progress(&list), (1, 6));
        let ids: Vec<&str> = next_up(&list, 10).iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["most", "half", "common", "rare", "hidden"]);
        assert_eq!(next_up(&list, 2).len(), 2);
    }

    #[test]
    fn unlock_notices_queue_once_per_unlock() {
        let since = irori_core::util::parse_rfc3339("2026-05-01T12:00:00Z").unwrap();
        let mut hardcore = achievement("hard", None, None, 1.0);
        hardcore.hardcore_unlocked_at = Some("2026-05-01T12:30:00Z".into());
        let list = vec![
            achievement("before", Some("2026-05-01T11:00:00Z"), None, 1.0),
            achievement("second", Some("2026-05-01T12:20:00Z"), None, 1.0),
            achievement("first", Some("2026-05-01T12:10:00Z"), None, 1.0),
            hardcore,
            achievement("locked", None, None, 1.0),
        ];
        let ids: Vec<&str> = unlocked_since(&list, since)
            .iter()
            .map(|a| a.id.as_str())
            .collect();
        assert_eq!(ids, ["first", "second", "hard"]);

        let mut toasts = Toasts::default();
        let prefs = AchievementToastPrefs::default();
        let make = |a: &Achievement| Toast::new(a, "Hades", None, &prefs);
        assert_eq!(toasts.current(), None);
        assert_eq!(toasts.offer("gog:1", &list, since, make), 3);
        assert_eq!(
            toasts.offer("gog:1", &list, since, make),
            0,
            "shown already"
        );
        assert_eq!(
            toasts.offer_unlocks("gog:1", &list[1..2], make),
            0,
            "told live already"
        );
        assert_eq!(
            toasts.offer("epic:1", &list, since, make),
            3,
            "another game"
        );
        assert_eq!(toasts.current().map(|t| t.name.as_str()), Some("FIRST"));
        assert_eq!(toasts.waiting(), 5);
        assert!(toasts.advance());
        assert_eq!(toasts.current().map(|t| t.name.as_str()), Some("SECOND"));
        for _ in 0..4 {
            toasts.advance();
        }
        assert!(!toasts.advance());
        assert_eq!(toasts.current(), None);
    }

    #[test]
    fn notices_show_the_lines_chosen_that_say_something() {
        let mut a = achievement("a", Some("2026-05-01T12:00:00Z"), None, 4.5);
        a.description = "Beat the boss".into();
        a.rarity_label = "Rare".into();
        a.points = 10;
        let mut prefs = AchievementToastPrefs::default();
        let toast = Toast::new(&a, "Hades", Some((3, 40)), &prefs);
        assert_eq!(toast.name, "A");
        assert_eq!(
            toast.lines,
            [
                ToastLine::Description("Beat the boss".into()),
                ToastLine::Rarity {
                    percent: 4.5,
                    label: "Rare".into()
                },
                ToastLine::Progress {
                    unlocked: 3,
                    total: 40
                },
            ]
        );
        prefs.show_game = true;
        prefs.show_points = true;
        prefs.show_description = false;
        prefs.show_rarity = false;
        let toast = Toast::new(&a, "Hades", None, &prefs);
        assert_eq!(
            toast.lines,
            [ToastLine::Game("Hades".into()), ToastLine::Points(10)],
            "no progress known, so none shown"
        );
        a.description.clear();
        a.rarity = 0.0;
        a.rarity_label.clear();
        let all = AchievementToastPrefs {
            show_game: true,
            show_points: true,
            ..AchievementToastPrefs::default()
        };
        let toast = Toast::new(&a, "", Some((0, 0)), &all);
        assert_eq!(toast.lines, [ToastLine::Points(10)], "nothing else to say");
    }

    #[test]
    fn a_dlc_the_player_lacks_is_never_next() {
        let mut lacking = achievement("dlc", None, Some(0.9), 90.0);
        lacking.group = Some(irori_core::AchievementGroup {
            id: "2".into(),
            achievable: Some(false),
            ..Default::default()
        });
        let list = vec![lacking, achievement("base", None, None, 10.0)];
        let ids: Vec<&str> = next_up(&list, 5).iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["base"]);
    }
}
