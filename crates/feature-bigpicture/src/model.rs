//! Big Picture's derived data: Home's shelves, the Library tab's filters, the
//! rows of the game page, the quick menu, and install defaults. Pure functions
//! over snapshots so they are tested without a window.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::{App, Hsla, SharedString};
use irori_core::{
    BIG_PICTURE_SCALES, GameId, GameInfo, InstallInfo, InstallPlatform, InstallRequest, Runner,
    StatusKind,
};
use irori_services::{
    AchievementIndex, CategoryIndex, CategoryRef, LibrarySnapshot, PlayStatus, PowerAction,
    UserData,
};
use irori_ui::i18n::{t, t_args};

use crate::layout::HomeLayout;
use crate::text::store_name;
use crate::theme::ShelfKind;
use irori_core::big_picture_prefs::NavSounds;

/// A shelf of games on Home.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum RowKind {
    ContinuePlaying,
    Favourites,
    Installed,
    RecentlyAdded,
    PlanToPlay,
    /// Emulated games of one system (a systems catalog id).
    System(&'static str),
    Playing,
    MostPlayed,
    Forgotten,
    PickOfTheDay,
    /// The games of one store.
    Store(Runner),
    /// Every game; only when no other shelf has any.
    All,
    /// A user collection (manual or smart category), by its id or name.
    Category(CategoryRef, SharedString),
}

impl RowKind {
    /// Whether this shelf is a user-created collection rather than a built-in shelf.
    pub(crate) fn is_collection(&self) -> bool {
        matches!(self, RowKind::Category(..))
    }

    /// Icon for the shelf or user collection (honoring custom collection icons).
    pub(crate) fn icon(&self, user: &UserData) -> IconName {
        match self {
            RowKind::ContinuePlaying => IconName::Clock,
            RowKind::Installed => IconName::HardDrive,
            RowKind::Favourites => IconName::Heart,
            RowKind::RecentlyAdded => IconName::Sparkles,
            RowKind::PlanToPlay => IconName::Bookmark,
            RowKind::All => IconName::LayoutGrid,
            RowKind::Playing => IconName::Play,
            RowKind::MostPlayed => IconName::Trophy,
            RowKind::Forgotten => IconName::Hourglass,
            RowKind::PickOfTheDay => IconName::Sparkles,
            RowKind::Store(_) => IconName::Store,
            RowKind::System(_) => IconName::Gamepad2,
            RowKind::Category(cat, _) => {
                irori_ui::categories::icon_for(cat, user.category_look(cat).icon.as_deref())
            }
        }
    }

    /// Accent tint of a user collection, resolved legibly for the active theme.
    pub(crate) fn colour(&self, user: &UserData, cx: &App) -> Option<Hsla> {
        match self {
            RowKind::Category(cat, _) => {
                irori_ui::categories::colour(user.category_look(cat).colour.as_deref(), cx)
            }
            _ => None,
        }
    }

    /// Translated shelf heading.
    pub(crate) fn title(&self) -> SharedString {
        match self {
            RowKind::ContinuePlaying => t("bigpicture.shelf.continue_playing"),
            RowKind::Installed => t("bigpicture.shelf.installed"),
            RowKind::Favourites => t("bigpicture.shelf.favourites"),
            RowKind::RecentlyAdded => t("bigpicture.shelf.recently_added"),
            RowKind::PlanToPlay => t("bigpicture.shelf.plan_to_play"),
            RowKind::All => t("bigpicture.shelf.all"),
            RowKind::Playing => t("bigpicture.shelf.playing"),
            RowKind::MostPlayed => t("bigpicture.shelf.most_played"),
            RowKind::Forgotten => t("bigpicture.shelf.forgotten"),
            RowKind::PickOfTheDay => t("bigpicture.shelf.pick_of_the_day"),
            RowKind::Store(runner) => store_name(*runner),
            RowKind::System(id) => irori_engines::systems::get(id)
                .map_or_else(|| SharedString::new_static(id), |s| s.name.clone().into()),
            RowKind::Category(_, name) => name.clone(),
        }
    }

    /// Stable element id prefix of the row.
    pub(crate) fn id(&self) -> SharedString {
        SharedString::new_static(match self {
            RowKind::ContinuePlaying => "continue",
            RowKind::Installed => "installed",
            RowKind::Favourites => "favourites",
            RowKind::RecentlyAdded => "recently-added",
            RowKind::PlanToPlay => "plan-to-play",
            RowKind::All => "all",
            RowKind::Playing => "playing",
            RowKind::MostPlayed => "most-played",
            RowKind::Forgotten => "forgotten",
            RowKind::PickOfTheDay => "pick-of-the-day",
            RowKind::Store(runner) => return format!("store-{}", runner.id()).into(),
            RowKind::System(id) => id,
            RowKind::Category(CategoryRef::Manual(name), _) => {
                return format!("category-{name}").into();
            }
            RowKind::Category(CategoryRef::Smart(id), _) => return format!("smart-{id}").into(),
        })
    }
}

/// One shelf and its games, in display order.
#[derive(Debug, Clone)]
pub(crate) struct Row {
    pub(crate) kind: RowKind,
    pub(crate) games: Vec<Arc<GameInfo>>,
}

fn parse_key(key: &str) -> Option<GameId> {
    let (runner, app) = key.split_once(':')?;
    Some(GameId::new(Runner::from_id(runner)?, app))
}

/// Games on the "Recently added" shelf, and on the others that rank games.
const RECENTLY_ADDED: usize = 24;
/// Days without play after which an installed game counts as forgotten.
const FORGOTTEN_DAYS: i64 = 90;

/// The local day a session started, from its RFC 3339 time.
fn played_on(record: Option<&irori_core::PlaytimeRecord>) -> Option<chrono::NaiveDate> {
    let at = record?.last_played.as_deref()?;
    chrono::DateTime::parse_from_rfc3339(at)
        .ok()
        .map(|t| t.with_timezone(&chrono::Local).date_naive())
}

/// Build Home's shelves of `shelves`, in that order (the systems shelf
/// becomes one per system with emulated games), then a shelf per pinned
/// category of either kind (`index` holds the smart ones' games). Hidden
/// games are left out and empty shelves dropped; "All games" stands in when
/// nothing else has a game, so a new library still shows something to play.
pub(crate) fn build_rows(
    library: &LibrarySnapshot,
    user: &UserData,
    max_recent: usize,
    shelves: &[ShelfKind],
    index: &CategoryIndex,
) -> Vec<Row> {
    let today = chrono::Local::now().date_naive();
    build_rows_on(library, user, max_recent, shelves, index, today)
}

/// [`build_rows`] as of `today`, which the forgotten games and the pick of
/// the day depend on.
pub(crate) fn build_rows_on(
    library: &LibrarySnapshot,
    user: &UserData,
    max_recent: usize,
    shelves: &[ShelfKind],
    index: &CategoryIndex,
    today: chrono::NaiveDate,
) -> Vec<Row> {
    let visible: Vec<&Arc<GameInfo>> = library
        .games
        .iter()
        .filter(|g| !user.hidden.contains(&g.id().key()))
        .collect();
    let by_key: HashMap<String, &Arc<GameInfo>> =
        visible.iter().map(|g| (g.id().key(), *g)).collect();
    let pick = |keep: &dyn Fn(&GameInfo) -> bool| -> Vec<Arc<GameInfo>> {
        visible
            .iter()
            .filter(|g| keep(g))
            .map(|g| (*g).clone())
            .collect()
    };

    let mut rows = Vec::new();
    for shelf in shelves {
        match shelf {
            ShelfKind::ContinuePlaying => rows.push(Row {
                kind: RowKind::ContinuePlaying,
                games: user
                    .recent_keys()
                    .iter()
                    .filter(|k| parse_key(k).is_some())
                    .filter_map(|k| by_key.get(k.as_str()).map(|g| (*g).clone()))
                    .take(max_recent.max(1))
                    .collect(),
            }),
            ShelfKind::Favourites => rows.push(Row {
                kind: RowKind::Favourites,
                games: pick(&|g| user.favourites.contains(&g.id().key())),
            }),
            ShelfKind::Installed => rows.push(Row {
                kind: RowKind::Installed,
                games: pick(&|g| g.is_installed),
            }),
            ShelfKind::RecentlyAdded => {
                let added = |g: &GameInfo| {
                    g.date_added
                        .clone()
                        .or_else(|| user.first_seen.get(&g.id().key()).cloned())
                };
                let mut games: Vec<Arc<GameInfo>> =
                    pick(&|g| added(g).is_some_and(|d| !d.is_empty()));
                irori_core::util::sort_by(&mut games, |a, b| {
                    added(b)
                        .cmp(&added(a))
                        .then_with(|| sort_key(a).cmp(&sort_key(b)))
                });
                games.truncate(RECENTLY_ADDED);
                rows.push(Row {
                    kind: RowKind::RecentlyAdded,
                    games,
                });
            }
            ShelfKind::PlanToPlay => rows.push(Row {
                kind: RowKind::PlanToPlay,
                games: pick(&|g| user.play_status(&g.id().key()) == Some(PlayStatus::PlanToPlay)),
            }),
            ShelfKind::Playing => rows.push(Row {
                kind: RowKind::Playing,
                games: pick(&|g| user.play_status(&g.id().key()) == Some(PlayStatus::Playing)),
            }),
            ShelfKind::MostPlayed => {
                let minutes = |g: &GameInfo| {
                    user.playtime
                        .get(&g.id().key())
                        .map_or(0, |p| p.total_minutes)
                };
                let mut games = pick(&|g| minutes(g) > 0);
                irori_core::util::sort_by(&mut games, |a, b| {
                    minutes(b)
                        .cmp(&minutes(a))
                        .then_with(|| sort_key(a).cmp(&sort_key(b)))
                });
                games.truncate(RECENTLY_ADDED);
                rows.push(Row {
                    kind: RowKind::MostPlayed,
                    games,
                });
            }
            ShelfKind::Forgotten => {
                let last = |g: &GameInfo| played_on(user.playtime.get(&g.id().key()));
                let cutoff = today - chrono::Duration::days(FORGOTTEN_DAYS);
                let mut games = pick(&|g| g.is_installed && last(g).is_none_or(|d| d < cutoff));
                // Never played first, then the longest untouched.
                irori_core::util::sort_by(&mut games, |a, b| {
                    last(a)
                        .cmp(&last(b))
                        .then_with(|| sort_key(a).cmp(&sort_key(b)))
                });
                games.truncate(RECENTLY_ADDED);
                rows.push(Row {
                    kind: RowKind::Forgotten,
                    games,
                });
            }
            ShelfKind::PickOfTheDay => {
                let mut games = pick(&|g| {
                    g.is_installed
                        && !matches!(
                            user.play_status(&g.id().key()),
                            Some(PlayStatus::Beaten | PlayStatus::Abandoned)
                        )
                });
                irori_core::util::sort_by_key(&mut games, |g| g.id().key());
                // The same game all day, another the next: a day's number
                // spread over the list.
                let day = u64::from(chrono::Datelike::num_days_from_ce(&today).unsigned_abs());
                let games = match games.len() {
                    0 => Vec::new(),
                    len => {
                        let ix = (day.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) % len as u64;
                        vec![games.swap_remove(ix as usize)]
                    }
                };
                rows.push(Row {
                    kind: RowKind::PickOfTheDay,
                    games,
                });
            }
            ShelfKind::Stores => {
                let mut runners: Vec<Runner> = visible.iter().map(|g| g.id().runner).collect();
                irori_core::util::sort_by_key(&mut runners, |r| store_name(*r));
                runners.dedup();
                for runner in runners {
                    rows.push(Row {
                        kind: RowKind::Store(runner),
                        games: pick(&|g| g.id().runner == runner),
                    });
                }
            }
            ShelfKind::Systems => {
                for system in irori_engines::systems::all() {
                    let id = system.id.as_str();
                    rows.push(Row {
                        kind: RowKind::System(id),
                        games: pick(&|g| g.system.as_deref() == Some(id)),
                    });
                }
            }
        }
    }
    // User collections (manual and smart, pinned first then alphabetical)
    // follow the theme's built-in shelves; empty ones are dropped below.
    for (category, name) in user.categories_in_order() {
        rows.push(Row {
            games: irori_ui::categories::games_in(&category, library, user, index),
            kind: RowKind::Category(category, name.into()),
        });
    }
    rows.retain(|r| !r.games.is_empty());
    if rows.is_empty() && !visible.is_empty() {
        rows.push(Row {
            kind: RowKind::All,
            games: pick(&|_| true),
        });
    }
    rows
}

// ---- Library tab --------------------------------------------------------

/// Which games the Library tab lists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) enum Show {
    #[default]
    All,
    Favourites,
    /// Games that have tracked achievements (Steam, GOG, RetroAchievements, local trophies).
    Achievements,
    Store(Runner),
    /// Games the user hid, so they can be found and shown again.
    Hidden,
}

impl Show {
    pub(crate) fn label(self) -> SharedString {
        match self {
            Show::All => t("bigpicture.show.all"),
            Show::Favourites => t("bigpicture.show.favourites"),
            Show::Achievements => t("bigpicture.show.achievements"),
            Show::Store(runner) => store_name(runner),
            Show::Hidden => t("bigpicture.show.hidden"),
        }
    }
}

/// The Library tab's order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) enum Sort {
    #[default]
    Title,
    RecentlyPlayed,
    MostPlayed,
    RecentlyAdded,
    RecentActivity,
}

impl Sort {
    pub(crate) const ALL: [Sort; 5] = [
        Sort::Title,
        Sort::RecentlyPlayed,
        Sort::MostPlayed,
        Sort::RecentlyAdded,
        Sort::RecentActivity,
    ];

    pub(crate) fn label(self) -> SharedString {
        t(match self {
            Sort::Title => "bigpicture.sort.title",
            Sort::RecentlyPlayed => "bigpicture.sort.recent",
            Sort::MostPlayed => "bigpicture.sort.most_played",
            Sort::RecentlyAdded => "bigpicture.sort.added",
            Sort::RecentActivity => "bigpicture.sort.recent_activity",
        })
    }
}

/// The Library tab's install filter. Play statuses join it once the library
/// records them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) enum StatusFilter {
    #[default]
    Any,
    Installed,
    NotInstalled,
}

impl StatusFilter {
    pub(crate) const ALL: [StatusFilter; 3] = [
        StatusFilter::Any,
        StatusFilter::Installed,
        StatusFilter::NotInstalled,
    ];

    pub(crate) fn label(self) -> SharedString {
        t(match self {
            StatusFilter::Any => "bigpicture.status_filter.any",
            StatusFilter::Installed => "bigpicture.status_filter.installed",
            StatusFilter::NotInstalled => "bigpicture.status_filter.not_installed",
        })
    }

    fn keeps(self, game: &GameInfo) -> bool {
        match self {
            StatusFilter::Any => true,
            StatusFilter::Installed => game.is_installed,
            StatusFilter::NotInstalled => !game.is_installed,
        }
    }
}

/// The Library tab's filter chips, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Chip {
    Show,
    Sort,
    Status,
    Search,
}

impl Chip {
    pub(crate) const ALL: [Chip; 4] = [Chip::Show, Chip::Sort, Chip::Status, Chip::Search];

    pub(crate) fn label(self) -> SharedString {
        t(match self {
            Chip::Show => "bigpicture.chip.show",
            Chip::Sort => "bigpicture.chip.sort",
            Chip::Status => "bigpicture.chip.install",
            Chip::Search => "bigpicture.chip.search",
        })
    }

    pub(crate) fn icon(self) -> IconName {
        match self {
            Chip::Show => IconName::ListFilter,
            Chip::Sort => IconName::ArrowDownUp,
            Chip::Status => IconName::Download,
            Chip::Search => IconName::Search,
        }
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            Chip::Show => "bp-chip-show",
            Chip::Sort => "bp-chip-sort",
            Chip::Status => "bp-chip-status",
            Chip::Search => "bp-chip-search",
        }
    }
}

/// Everything the Library tab filters and sorts by.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub(crate) struct LibraryFilter {
    pub(crate) show: Show,
    pub(crate) sort: Sort,
    pub(crate) status: StatusFilter,
    pub(crate) query: String,
}

/// What the Show chip offers for this library: every game, favourites,
/// games with tracked achievements (when any exist), each store when there
/// are several, and hidden games when there are any.
pub fn show_options(
    library: &LibrarySnapshot,
    user: &UserData,
    achievements: &AchievementIndex,
) -> Vec<Show> {
    let mut out = vec![Show::All, Show::Favourites];
    if library.games.iter().any(|g| {
        let key = g.id().key();
        !user.hidden.contains(&key)
            && achievements
                .games
                .get(&key)
                .is_some_and(|summary| summary.total > 0)
    }) {
        out.push(Show::Achievements);
    }
    let stores: Vec<Runner> = Runner::ALL
        .into_iter()
        .filter(|r| library.games.iter().any(|g| g.runner() == *r))
        .collect();
    if stores.len() > 1 {
        out.extend(stores.into_iter().map(Show::Store));
    }
    // Hidden games behind the PIN aren't offered (they unlock on the desktop).
    if !library.hidden_locked
        && library
            .games
            .iter()
            .any(|g| user.hidden.contains(&g.id().key()))
    {
        out.push(Show::Hidden);
    }
    out
}

/// The option after `current` in `options`, wrapping to the first.
pub(crate) fn cycle<T: PartialEq + Copy>(options: &[T], current: T) -> T {
    let next = options
        .iter()
        .position(|o| *o == current)
        .map_or(0, |i| (i + 1) % options.len().max(1));
    options.get(next).copied().unwrap_or(current)
}

/// Filter a single Home shelf or collection by a case-insensitive multi-word
/// query (matching the same title logic as [`library_games`]).
pub(crate) fn filter_row_games(games: &[Arc<GameInfo>], query: &str) -> Vec<Arc<GameInfo>> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return games.to_vec();
    }
    games
        .iter()
        .filter(|g| {
            let title = g.title.to_lowercase();
            words.iter().all(|w| title.contains(w.as_str()))
        })
        .cloned()
        .collect()
}

/// The Library tab's games for `filter`. Hidden games appear only under
/// [`Show::Hidden`]. The search matches every word of the query anywhere in
/// the title, ignoring case.
pub(crate) fn library_games(
    library: &LibrarySnapshot,
    user: &UserData,
    achievements: &AchievementIndex,
    filter: &LibraryFilter,
) -> Vec<Arc<GameInfo>> {
    let words: Vec<String> = filter
        .query
        .split_whitespace()
        .map(str::to_lowercase)
        .collect();
    let mut games: Vec<Arc<GameInfo>> = library
        .games
        .iter()
        .filter(|g| {
            let key = g.id().key();
            let hidden = user.hidden.contains(&key);
            let shown = match filter.show {
                Show::All => !hidden,
                Show::Favourites => !hidden && user.favourites.contains(&key),
                Show::Achievements => {
                    !hidden && achievements.games.get(&key).is_some_and(|s| s.total > 0)
                }
                Show::Store(runner) => !hidden && g.runner() == runner,
                Show::Hidden => hidden && !library.hidden_locked,
            };
            shown && filter.status.keeps(g) && {
                let title = g.title.to_lowercase();
                words.iter().all(|w| title.contains(w.as_str()))
            }
        })
        .cloned()
        .collect();
    let played = |g: &GameInfo| user.playtime.get(&g.id().key());
    let by_title = |a: &Arc<GameInfo>, b: &Arc<GameInfo>| sort_key(a).cmp(&sort_key(b));
    match filter.sort {
        Sort::Title => games.sort_by(by_title),
        Sort::RecentlyPlayed => games.sort_by(|a, b| {
            let last = |g: &GameInfo| played(g).and_then(|p| p.last_played.clone());
            last(b).cmp(&last(a)).then_with(|| by_title(a, b))
        }),
        Sort::MostPlayed => games.sort_by_key(|g| {
            (
                Reverse(played(g).map_or(0, |p| p.total_minutes)),
                sort_key(g),
            )
        }),
        Sort::RecentlyAdded => games.sort_by(|a, b| {
            let added = |g: &GameInfo| {
                g.date_added
                    .clone()
                    .or_else(|| user.first_seen.get(&g.id().key()).cloned())
            };
            added(b).cmp(&added(a)).then_with(|| by_title(a, b))
        }),
        Sort::RecentActivity => games.sort_by_cached_key(|g| {
            let activity = irori_services::recent_activity(
                g.last_activity.as_deref(),
                played(g).and_then(|p| p.last_played.as_deref()),
                g.date_added.as_deref(),
            );
            (Reverse(activity), sort_key(g))
        }),
    }
    games
}

fn sort_key(game: &GameInfo) -> String {
    if game.sort_title.is_empty() {
        game.title.to_lowercase()
    } else {
        game.sort_title.to_lowercase()
    }
}

// ---- game page ----------------------------------------------------------

/// What the game page needs to know about a game's current state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct GameState {
    pub(crate) installed: bool,
    pub(crate) installable: bool,
    pub(crate) playing: bool,
    /// Current operation, if any (installing, launching, verifying…).
    pub(crate) busy: Option<StatusKind>,
    /// Queued or downloading in the download queue.
    pub(crate) in_queue: bool,
    pub(crate) has_update: bool,
    pub(crate) favourite: bool,
    pub(crate) hidden: bool,
    /// First-launch prefix/store preparation or PE-matched bundled redists are
    /// pending for this game (pre-computed off the UI thread).
    pub(crate) needs_prepare: bool,
    /// Another launcher (Steam) installs and removes it.
    pub(crate) external: bool,
    /// Read-only source (PlayStation Network): no install, launch, or game settings.
    pub(crate) read_only: bool,
    /// RomM entry while RomM is configured: offer on-demand Sync RomM on the game page.
    pub(crate) sync_romm: bool,
}

/// A command that runs through the backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GameAction {
    Play,
    /// Prepare the prefix and store prerequisites without opening the game.
    Prepare,
    /// Play with verbose Wine/Proton logs for this session, showing the log.
    PlayWithLog,
    Stop,
    /// Bring the running game's window to the front.
    BackToGame,
    /// Stop the launch being prepared; the game doesn't start.
    CancelLaunch,
    Install,
    CancelDownload,
    Update,
    Uninstall,
    SyncRomm,
}

impl GameAction {
    /// Translated label.
    pub(crate) fn label(self) -> SharedString {
        t(match self {
            GameAction::Play => "bigpicture.action.play",
            GameAction::Prepare => "bigpicture.action.prepare",
            GameAction::PlayWithLog => "bigpicture.action.play_with_log",
            GameAction::Stop => "bigpicture.action.stop",
            GameAction::BackToGame => "bigpicture.action.back_to_game",
            GameAction::CancelLaunch => "bigpicture.action.cancel_launch",
            GameAction::Install => "bigpicture.action.install",
            GameAction::CancelDownload => "bigpicture.action.cancel_download",
            GameAction::Update => "bigpicture.action.update",
            GameAction::Uninstall => "bigpicture.action.uninstall",
            GameAction::SyncRomm => "bigpicture.action.sync_romm",
        })
    }

    pub(crate) fn icon(self) -> IconName {
        match self {
            GameAction::Play => IconName::Play,
            GameAction::Prepare => IconName::Wrench,
            GameAction::PlayWithLog => IconName::ScrollText,
            GameAction::Stop => IconName::CircleStop,
            GameAction::BackToGame => IconName::AppWindow,
            GameAction::CancelLaunch => IconName::X,
            GameAction::Install => IconName::Download,
            GameAction::CancelDownload => IconName::X,
            GameAction::Update => IconName::CircleArrowUp,
            GameAction::Uninstall => IconName::Trash,
            GameAction::SyncRomm => IconName::RefreshCw,
        }
    }
}

/// The game's main command: Stop while it runs, Cancel launch while its
/// launch is prepared, else Play, Cancel download while it downloads, else
/// Install.
pub(crate) fn main_action(state: GameState) -> GameAction {
    if state.playing {
        GameAction::Stop
    } else if state.busy == Some(StatusKind::Launching) {
        GameAction::CancelLaunch
    } else if state.installed {
        GameAction::Play
    } else if state.in_queue {
        GameAction::CancelDownload
    } else {
        GameAction::Install
    }
}

/// A row of the game page's action list.
#[cfg(test)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PageRow {
    Action(GameAction),
    /// ‹ Windows › — the platform Install picks, for games with several.
    Platform,
    /// ‹ Playing › — inline play status cycler (synced with `irori_ui::play_status`).
    PlayStatus,
    /// Opens Performance Studio directly scoped to this game.
    Performance,
    /// 1-click Mods toggle (`On`/`Off`) or profile cycler (`‹ Profile ›` / `Off`),
    /// expandable with Confirm to toggle individual mods inline.
    Mods,
    /// Individual installed mod sub-row (index into `PageExtras::mods.items`)
    /// shown directly under `Mods` when expanded.
    ModItem(usize),
    Favourite,
    /// Show the game's log beside the rows, in place of its details.
    Log,
    /// Under Show log while the log shows: only its errors and warnings.
    LogErrors,
    /// Under Show log while the log shows: keep the lines with some text.
    LogFilter,
    Hidden,
    /// Opens the 10-foot Manage Game sheet (Play status, Repair, Move, Import, Diagnostics, Mods).
    Manage,
}

#[cfg(test)]
#[allow(dead_code)]
impl PageRow {
    /// Stable element id.
    pub(crate) fn id(self) -> SharedString {
        match self {
            PageRow::Action(GameAction::Play) => SharedString::new_static("bp-row-play"),
            PageRow::Action(GameAction::Prepare) => SharedString::new_static("bp-row-prepare"),
            PageRow::Action(GameAction::PlayWithLog) => {
                SharedString::new_static("bp-row-play-with-log")
            }
            PageRow::Action(GameAction::Stop) => SharedString::new_static("bp-row-stop"),
            PageRow::Action(GameAction::BackToGame) => {
                SharedString::new_static("bp-row-back-to-game")
            }
            PageRow::Action(GameAction::CancelLaunch) => {
                SharedString::new_static("bp-row-cancel-launch")
            }
            PageRow::Action(GameAction::Install) => SharedString::new_static("bp-row-install"),
            PageRow::Action(GameAction::CancelDownload) => {
                SharedString::new_static("bp-row-cancel-download")
            }
            PageRow::Action(GameAction::Update) => SharedString::new_static("bp-row-update"),
            PageRow::Action(GameAction::Uninstall) => SharedString::new_static("bp-row-uninstall"),
            PageRow::Action(GameAction::SyncRomm) => SharedString::new_static("bp-row-sync-romm"),
            PageRow::Platform => SharedString::new_static("bp-row-platform"),
            PageRow::PlayStatus => SharedString::new_static("bp-row-play-status"),
            PageRow::Performance => SharedString::new_static("bp-row-performance"),
            PageRow::Mods => SharedString::new_static("bp-row-mods"),
            PageRow::ModItem(ix) => SharedString::from(format!("bp-row-mod-{ix}")),
            PageRow::Favourite => SharedString::new_static("bp-row-favourite"),
            PageRow::Log => SharedString::new_static("bp-row-log"),
            PageRow::LogErrors => SharedString::new_static("bp-row-log-errors"),
            PageRow::LogFilter => SharedString::new_static("bp-row-log-filter"),
            PageRow::Hidden => SharedString::new_static("bp-row-hidden"),
            PageRow::Manage => SharedString::new_static("bp-row-manage"),
        }
    }

    /// Whether the row starts the "Manage" group.
    pub(crate) fn starts_manage(self) -> bool {
        matches!(
            self,
            PageRow::Action(GameAction::Uninstall) | PageRow::Hidden
        )
    }

    /// Whether Left and Right change the row's value.
    pub(crate) fn has_value(self) -> bool {
        matches!(
            self,
            PageRow::Platform
                | PageRow::PlayStatus
                | PageRow::Mods
                | PageRow::ModItem(_)
                | PageRow::Favourite
                | PageRow::Log
                | PageRow::LogErrors
                | PageRow::Hidden
        )
    }
}

/// Info tabs shown beside the game page's action list, switched with the
/// shoulder buttons (`LB`/`RB`) when the game log isn't showing.
#[cfg(test)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) enum PagePaneTab {
    #[default]
    Overview,
    Achievements,
    Compatibility,
    Details,
}

#[cfg(test)]
#[allow(dead_code)]
impl PagePaneTab {
    pub(crate) const ALL: [PagePaneTab; 4] = [
        PagePaneTab::Overview,
        PagePaneTab::Achievements,
        PagePaneTab::Compatibility,
        PagePaneTab::Details,
    ];

    pub(crate) fn label(self) -> SharedString {
        t(match self {
            PagePaneTab::Overview => "bigpicture.page.tab.overview",
            PagePaneTab::Achievements => "bigpicture.page.tab.achievements",
            PagePaneTab::Compatibility => "bigpicture.page.tab.compatibility",
            PagePaneTab::Details => "bigpicture.page.tab.details",
        })
    }

    pub(crate) fn icon(self) -> IconName {
        match self {
            PagePaneTab::Overview => IconName::LayoutGrid,
            PagePaneTab::Achievements => IconName::Trophy,
            PagePaneTab::Compatibility => IconName::ShieldCheck,
            PagePaneTab::Details => IconName::Info,
        }
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            PagePaneTab::Overview => "bp-pane-overview",
            PagePaneTab::Achievements => "bp-pane-achievements",
            PagePaneTab::Compatibility => "bp-pane-compatibility",
            PagePaneTab::Details => "bp-pane-details",
        }
    }

    /// Move `step` tabs forward (`1`) or back (`-1`), wrapping around [`Self::ALL`].
    pub(crate) fn step(self, step: isize) -> Self {
        let len = Self::ALL.len() as isize;
        let ix = Self::ALL.iter().position(|t| *t == self).unwrap_or(0) as isize;
        let next = (ix + step).rem_euclid(len) as usize;
        Self::ALL.get(next).copied().unwrap_or(Self::Overview)
    }
}

/// The game page's rows: the main command (with Play, Play with logs),
/// Update and Cancel download when they apply, the install platform,
/// 1-click Mods toggle (when the installed game has mods, plus inline
/// per-mod sub-rows while `mods_expanded`), Favourite,
/// Show log (for installed games, which have run or can) with the log's
/// filters under it while `log_shown`, then the "Manage" group (Uninstall,
/// Hidden). `platforms` is how many platforms the game installs for.
#[cfg(test)]
pub(crate) fn page_rows(
    state: GameState,
    platforms: usize,
    log_shown: bool,
    mods_count: usize,
    mods_expanded: bool,
) -> Vec<PageRow> {
    if state.read_only {
        return vec![PageRow::Favourite, PageRow::Hidden];
    }
    let main = main_action(state);
    let mut out = vec![PageRow::Action(main)];
    if state.playing {
        out.push(PageRow::Action(GameAction::BackToGame));
    }
    if main == GameAction::Play {
        if state.needs_prepare && !state.external {
            out.push(PageRow::Action(GameAction::Prepare));
        }
        out.push(PageRow::Action(GameAction::PlayWithLog));
    }
    if state.installed && !state.playing && state.has_update && !state.in_queue {
        out.push(PageRow::Action(GameAction::Update));
    }
    if state.in_queue && main != GameAction::CancelDownload {
        out.push(PageRow::Action(GameAction::CancelDownload));
    }
    if main == GameAction::Install && platforms > 1 {
        out.push(PageRow::Platform);
    }
    if state.sync_romm {
        out.push(PageRow::Action(GameAction::SyncRomm));
    }
    out.push(PageRow::PlayStatus);
    if state.installed {
        out.push(PageRow::Performance);
    }
    if mods_count > 0 && state.installed && !state.playing {
        out.push(PageRow::Mods);
        if mods_expanded {
            out.extend((0..mods_count).map(PageRow::ModItem));
        }
    }
    out.push(PageRow::Favourite);
    if state.installed || state.playing {
        out.push(PageRow::Log);
        if log_shown {
            out.extend([PageRow::LogErrors, PageRow::LogFilter]);
        }
    }
    if state.installed && !state.playing && !state.external {
        out.push(PageRow::Action(GameAction::Uninstall));
    }
    out.push(PageRow::Hidden);
    out
}

/// Whether `action` can run now, and if not, why (translated).
pub(crate) fn disabled_reason(action: GameAction, state: GameState) -> Option<SharedString> {
    let busy = state
        .busy
        .filter(|k| *k != StatusKind::Queued && *k != StatusKind::Playing);
    match action {
        GameAction::Play
        | GameAction::Prepare
        | GameAction::PlayWithLog
        | GameAction::Update
        | GameAction::Uninstall
            if busy.is_some() =>
        {
            Some(t("bigpicture.action.busy"))
        }
        GameAction::Install if !state.installable => Some(t("bigpicture.action.not_installable")),
        _ => None,
    }
}

// ---- covers -------------------------------------------------------------

/// Whether a click acts: a click on a cover opens its game page at once,
/// so the second click of a double click lands on the page that opened and
/// must not run the row under the pointer (Play, Uninstall).
pub(crate) fn click_acts(click_count: usize) -> bool {
    click_count <= 1
}

/// The command a cover runs without opening the game's page (its button
/// under the mouse, and Alt): Resume (BackToGame) while running, or Play /
/// Install when it can run now. Stop and busy operations stay on the page.
pub(crate) fn cover_action(state: GameState) -> Option<GameAction> {
    if state.read_only {
        return None;
    }
    if state.playing {
        return Some(GameAction::BackToGame);
    }
    let main = main_action(state);
    (matches!(main, GameAction::Play | GameAction::Install)
        && disabled_reason(main, state).is_none())
    .then_some(main)
}

/// Platforms the game installs for, in the order the platform row cycles.
pub(crate) fn install_platforms(game: &GameInfo) -> Vec<InstallPlatform> {
    game.platforms
        .iter()
        .copied()
        .filter(|p| *p != InstallPlatform::Browser)
        .collect()
}

// ---- quick menu ---------------------------------------------------------

/// Entries of the quick menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuItem {
    PauseDownloads,
    ResumeDownloads,
    /// Switches the sound output (Left and Right too); its label names the
    /// output in use, which the view knows.
    SoundOutput,
    /// Cycles Big Picture's interface size; `None` = Auto, `Some(pct)` = manual percent.
    InterfaceSize(Option<u32>),
    /// Cycles Home's layout; carries the current one.
    Layout(HomeLayout),
    /// Cycles the navigation sounds; carries the current choice.
    Sounds(NavSounds),
    /// Opens the theme editor.
    Themes,
    ToggleFullscreen,
    /// Leave Big Picture and open the "Set up emulation" guide.
    SetUpEmulation,
    /// Trigger an on-demand RomM library sync without leaving Big Picture.
    SyncRomm,
    ExitBigPicture,
    QuitIrori,
    /// Powers off, restarts, sleeps or logs out, after asking.
    Power(PowerAction),
}

impl MenuItem {
    /// Translated entry label.
    pub(crate) fn label(self) -> SharedString {
        if let MenuItem::InterfaceSize(percent) = self {
            return match percent {
                Some(pct) => t_args(
                    "bigpicture.menu.interface_size",
                    &[("percent", pct.to_string().as_str())],
                ),
                None => t("bigpicture.menu.interface_size_auto"),
            };
        }
        if let MenuItem::Sounds(sounds) = self {
            return t_args(
                "bigpicture.menu.sounds",
                &[("sounds", sounds_label(sounds).as_str())],
            );
        }
        if let MenuItem::Layout(layout) = self {
            return t_args(
                "bigpicture.menu.layout",
                &[("layout", layout.label().as_str())],
            );
        }
        t(match self {
            MenuItem::InterfaceSize(_) | MenuItem::Layout(_) | MenuItem::Sounds(_) => {
                unreachable!("handled above")
            }
            MenuItem::Themes => "bigpicture.menu.themes",
            MenuItem::SoundOutput => "bigpicture.overlay.output",
            MenuItem::PauseDownloads => "bigpicture.menu.pause_downloads",
            MenuItem::ResumeDownloads => "bigpicture.menu.resume_downloads",
            MenuItem::ToggleFullscreen => "bigpicture.menu.toggle_fullscreen",
            MenuItem::SetUpEmulation => "bigpicture.menu.set_up_emulation",
            MenuItem::SyncRomm => "bigpicture.menu.sync_romm",
            MenuItem::ExitBigPicture => "bigpicture.exit",
            MenuItem::QuitIrori => "bigpicture.menu.quit",
            MenuItem::Power(action) => power_label(action),
        })
    }

    pub(crate) fn icon(self) -> IconName {
        match self {
            MenuItem::PauseDownloads => IconName::CircleStop,
            MenuItem::ResumeDownloads => IconName::Play,
            MenuItem::SoundOutput => IconName::Volume2,
            MenuItem::InterfaceSize(_) => IconName::ZoomIn,
            MenuItem::Layout(_) => IconName::LayoutDashboard,
            MenuItem::Sounds(_) => IconName::Music,
            MenuItem::Themes => IconName::Palette,
            MenuItem::ToggleFullscreen => IconName::Maximize,
            MenuItem::SetUpEmulation => IconName::Joystick,
            MenuItem::SyncRomm => IconName::RefreshCw,
            MenuItem::ExitBigPicture => IconName::LogOut,
            MenuItem::QuitIrori => IconName::Power,
            MenuItem::Power(PowerAction::PowerOff) => IconName::PowerOff,
            MenuItem::Power(PowerAction::Restart) => IconName::RotateCcw,
            MenuItem::Power(PowerAction::Sleep) => IconName::Moon,
            MenuItem::Power(PowerAction::LogOut) => IconName::DoorOpen,
        }
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            MenuItem::PauseDownloads => "bp-menu-pause",
            MenuItem::ResumeDownloads => "bp-menu-resume",
            MenuItem::SoundOutput => "bp-menu-sound-output",
            MenuItem::InterfaceSize(_) => "bp-menu-size",
            MenuItem::Layout(_) => "bp-menu-layout",
            MenuItem::Sounds(_) => "bp-menu-sounds",
            MenuItem::Themes => "bp-menu-themes",
            MenuItem::ToggleFullscreen => "bp-menu-fullscreen",
            MenuItem::SetUpEmulation => "bp-menu-emulation",
            MenuItem::SyncRomm => "bp-menu-sync-romm",
            MenuItem::ExitBigPicture => "bp-menu-exit",
            MenuItem::QuitIrori => "bp-menu-quit",
            MenuItem::Power(PowerAction::PowerOff) => "bp-menu-power-off",
            MenuItem::Power(PowerAction::Restart) => "bp-menu-restart",
            MenuItem::Power(PowerAction::Sleep) => "bp-menu-sleep",
            MenuItem::Power(PowerAction::LogOut) => "bp-menu-log-out",
        }
    }
}

/// The catalog key naming a power action, on its menu entry and its
/// confirmation's button.
pub(crate) fn power_label(action: PowerAction) -> &'static str {
    match action {
        PowerAction::PowerOff => "bigpicture.menu.power_off",
        PowerAction::Restart => "bigpicture.menu.restart",
        PowerAction::Sleep => "bigpicture.menu.sleep",
        PowerAction::LogOut => "bigpicture.menu.log_out",
    }
}

/// The name of a navigation sounds choice.
pub(crate) fn sounds_label(sounds: NavSounds) -> SharedString {
    t(match sounds {
        NavSounds::Off => "bigpicture.sounds.off",
        NavSounds::Soft => "bigpicture.sounds.soft",
        NavSounds::Classic => "bigpicture.sounds.classic",
    })
}

/// The navigation sounds after `current`: off, soft, classic, off.
#[cfg(test)]
pub(crate) fn next_sounds(current: NavSounds) -> NavSounds {
    step_sounds(current, 1)
}

/// Step navigation sounds by `step` (`-1` Left, `+1` Right), wrapping cleanly.
pub(crate) fn step_sounds(current: NavSounds, step: isize) -> NavSounds {
    const ALL: [NavSounds; 3] = [NavSounds::Off, NavSounds::Soft, NavSounds::Classic];
    let ix = ALL.iter().position(|s| *s == current).unwrap_or(0) as isize;
    ALL[(ix + step).rem_euclid(ALL.len() as isize) as usize]
}

/// Quick menu entries given the download queue state, whether RomM is
/// configured, the interface size in percent, Home's layout, the navigation
/// sounds and the power actions the system allows (last, after leaving Big
/// Picture and quitting Irori).
pub(crate) fn menu_items(
    has_downloads: bool,
    paused: bool,
    romm_configured: bool,
    scale: Option<u32>,
    layout: HomeLayout,
    sounds: NavSounds,
    power: &[PowerAction],
) -> Vec<MenuItem> {
    menu_items_in(
        has_downloads,
        paused,
        romm_configured,
        scale,
        layout,
        sounds,
        power,
        irori_core::platform::in_standalone_session(),
    )
}

/// [`menu_items`] with an explicit `standalone_session` flag (for tests).
///
/// In a standalone session, `ToggleFullscreen` is omitted (the window owns
/// the entire display) and one-click `QuitIrori` is omitted when `LogOut`
/// is offered so closing the session always passes through confirmation and
/// running-game save sync.
#[allow(clippy::too_many_arguments)] // Mirrors `menu_items` plus the explicit test flag.
pub(crate) fn menu_items_in(
    has_downloads: bool,
    paused: bool,
    romm_configured: bool,
    scale: Option<u32>,
    layout: HomeLayout,
    sounds: NavSounds,
    power: &[PowerAction],
    standalone_session: bool,
) -> Vec<MenuItem> {
    let mut out = Vec::with_capacity(11 + power.len());
    if has_downloads {
        out.push(if paused {
            MenuItem::ResumeDownloads
        } else {
            MenuItem::PauseDownloads
        });
    }
    out.extend([
        MenuItem::InterfaceSize(scale),
        MenuItem::Layout(layout),
        MenuItem::Themes,
        MenuItem::Sounds(sounds),
    ]);
    if !standalone_session {
        out.push(MenuItem::ToggleFullscreen);
    }
    out.extend([MenuItem::SoundOutput, MenuItem::SetUpEmulation]);
    if romm_configured {
        out.push(MenuItem::SyncRomm);
    }
    out.push(MenuItem::ExitBigPicture);
    if !standalone_session || !power.contains(&PowerAction::LogOut) {
        out.push(MenuItem::QuitIrori);
    }
    out.extend(power.iter().copied().map(MenuItem::Power));
    out
}

/// All offered interface sizes: `None` (Auto) followed by [`BIG_PICTURE_SCALES`].
pub(crate) fn scale_slots() -> [Option<u32>; 6] {
    [
        None,
        Some(BIG_PICTURE_SCALES[0]),
        Some(BIG_PICTURE_SCALES[1]),
        Some(BIG_PICTURE_SCALES[2]),
        Some(BIG_PICTURE_SCALES[3]),
        Some(BIG_PICTURE_SCALES[4]),
    ]
}

/// The interface size after `current` (`Auto`, `100`, …, `200`), wrapping
/// back to `Auto`.
#[cfg(test)]
pub(crate) fn next_scale(current: Option<u32>) -> Option<u32> {
    match current {
        None => Some(BIG_PICTURE_SCALES[0]),
        Some(pct) => BIG_PICTURE_SCALES.iter().copied().find(|s| *s > pct),
    }
}

/// Step the interface size (`Auto`, `100`, …, `200`) by `step` (`-1` Left to
/// decrease, `+1` Right to increase), clamping cleanly at `Auto` and `200`.
pub(crate) fn step_scale(current: Option<u32>, step: isize) -> Option<u32> {
    let slots = scale_slots();
    let ix = match current {
        None => 0,
        Some(pct) => slots
            .iter()
            .position(|s| s.is_some_and(|v| v >= pct))
            .unwrap_or(slots.len().saturating_sub(1)),
    };
    let target = (ix as isize + step).clamp(0, slots.len().saturating_sub(1) as isize);
    slots.get(target as usize).copied().flatten()
}

/// Platform to install when the user picks no options (see
/// [`GameInfo::default_platform`]).
pub(crate) fn default_platform(game: &GameInfo) -> InstallPlatform {
    game.default_platform()
}

/// Whether `id` identifies a RomM catalog entry (`Runner::Emulation` with the
/// `romm:` prefix), checked without depending on `store-emulation`.
pub(crate) fn is_romm_game(id: &GameId) -> bool {
    id.runner == Runner::Emulation && id.app_name.starts_with("romm:")
}

/// Target install folder for `id` in Big Picture: RomM entries use
/// `effective_romm_download_folder()`, while PC stores use `install_folder`.
pub(crate) fn install_dir_for(app: &irori_core::AppSettings, id: &GameId) -> std::path::PathBuf {
    if is_romm_game(id) {
        app.effective_romm_download_folder()
    } else {
        irori_core::paths::expand_home(&app.install_folder(id.runner))
    }
}

/// Install request with default options (see
/// [`InstallRequest::with_defaults`]), installing into the store's preferred
/// folder (a RomM platform's own folder) when it reports one.
pub(crate) fn default_install_request(
    info: &InstallInfo,
    install_dir: &Path,
    platform: InstallPlatform,
) -> InstallRequest {
    let dir = info.default_install_dir.as_deref().unwrap_or(install_dir);
    InstallRequest::with_defaults(info, dir, platform)
}

#[cfg(test)]
mod tests;
