//! In-window navigation with back/forward history. Features request
//! navigation through [`navigate`]; the shell renders the current route.

use gpui_kit::{App, AppContext as _, Context, Entity, Global, SharedString};
use irori_core::GameId;

/// A destination in the main window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// The library, optionally scoped to a named view (e.g. a category).
    Library,
    Game(GameId),
    /// Active downloads, queue, game and component updates, and history.
    Downloads,
    /// Settings, opened on a section id (e.g. "general", "wine").
    Settings(SharedString),
    /// Settings of one game, opened on a section id.
    GameSettings(GameId, SharedString),
    WineManager,
    /// Detail page for a single managed or discovered Wine/Proton prefix.
    WinePrefix(std::path::PathBuf),
    /// Emulators, their versions and cores, and each system's default.
    Emulators,
    /// Unified stores, accounts, external launchers, deals, and recompilations.
    Stores,
    /// Play time per week, store and game, and streaks.
    Stats,
    /// A year's play told as full-window stories; `None` opens the year
    /// the review picks (see the stats page).
    YearInReview(Option<i32>),
    /// Gamepad-first fullscreen mode.
    BigPicture,
    /// First-run welcome and setup.
    Onboarding,
}

crate::theme_destinations! {
    Route {
        Self::Library => "desktop.library": Editable(Library);
        Self::Game(..) => "desktop.game": Editable(Game);
        Self::Downloads => "desktop.downloads": Editable(Dashboard);
        Self::Settings(..) => "desktop.settings": Editable(Settings);
        Self::GameSettings(..) => "desktop.game-settings": Inherit;
        Self::WineManager => "desktop.wine-manager": Inherit;
        Self::WinePrefix(..) => "desktop.wine-prefix": Editable(Dashboard);
        Self::Emulators => "desktop.emulators": Editable(Dashboard);
        Self::Stores => "desktop.stores": Inherit;
        Self::Stats => "desktop.stats": Editable(Dashboard);
        Self::YearInReview(..) => "desktop.year-in-review": Inherit;
        Self::BigPicture => "desktop.big-picture": Inherit;
        Self::Onboarding => "desktop.onboarding": Protected(Permission);
    }
}

impl Route {
    /// Top-level section this route belongs to, for sidebar highlighting.
    pub fn section(&self) -> &'static str {
        match self {
            Route::Library | Route::Game(_) | Route::GameSettings(..) => "library",
            Route::Downloads => "downloads",
            Route::Settings(_) | Route::WineManager | Route::WinePrefix(_) | Route::Emulators => {
                "settings"
            }
            Route::Stores => "stores",
            Route::Stats | Route::YearInReview(_) => "stats",
            Route::BigPicture => "big-picture",
            Route::Onboarding => "onboarding",
        }
    }
}

/// Back/forward history around the current route, kept apart from the
/// entity so its rules can be tested without a window.
#[derive(Debug)]
struct History {
    current: Route,
    back: Vec<Route>,
    forward: Vec<Route>,
}

/// How many routes "Back" remembers.
const HISTORY_LIMIT: usize = 64;

impl History {
    fn new(current: Route) -> Self {
        Self {
            current,
            back: Vec::new(),
            forward: Vec::new(),
        }
    }

    /// Moves to `route`; false when nothing changed.
    fn go(&mut self, route: Route) -> bool {
        if route == self.current {
            return false;
        }
        // Switching sections inside the same game's settings replaces in place
        // so Back does not step through each settings tab.
        if let (Route::GameSettings(cur, _), Route::GameSettings(next, _)) = (&self.current, &route)
            && cur == next
        {
            self.current = route;
            self.forward.clear();
            return true;
        }
        // Returning from a game's settings to that same game never leaves
        // `GameSettings` behind `Game` on the Back stack, even when settings
        // were opened straight from the library (Focus layout or context menu).
        if let (Route::GameSettings(cur, _), Route::Game(target)) = (&self.current, &route)
            && cur == target
        {
            if self.back.last() == Some(&route) {
                return self.back();
            }
            while matches!(self.back.last(), Some(Route::GameSettings(id, _)) if id == target) {
                self.back.pop();
            }
            if self.back.last() == Some(&route) {
                self.back.pop();
            }
            self.current = route;
            self.forward.clear();
            return true;
        }
        // Going to the route just left is going back: a page's own "Back"
        // button must not stack the two pages, or the next Back lands on the
        // page just left again.
        if self.back.last() == Some(&route) {
            return self.back();
        }
        let prev = std::mem::replace(&mut self.current, route);
        self.back.push(prev);
        if self.back.len() > HISTORY_LIMIT {
            self.back.remove(0);
        }
        self.forward.clear();
        true
    }

    fn back(&mut self) -> bool {
        let Some(prev) = self.back.pop() else {
            return false;
        };
        let cur = std::mem::replace(&mut self.current, prev);
        self.forward.push(cur);
        true
    }

    fn forward(&mut self) -> bool {
        let Some(next) = self.forward.pop() else {
            return false;
        };
        let cur = std::mem::replace(&mut self.current, next);
        self.back.push(cur);
        true
    }
}

pub struct Navigator {
    history: History,
}

impl Global for NavigatorHandle {}

#[derive(Clone)]
pub struct NavigatorHandle(pub Entity<Navigator>);

impl Navigator {
    pub fn current(&self) -> &Route {
        &self.history.current
    }

    pub fn can_go_back(&self) -> bool {
        !self.history.back.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.history.forward.is_empty()
    }

    /// The route `back` returns to.
    pub fn previous(&self) -> Option<&Route> {
        self.history.back.last()
    }

    /// Goes to `route`. Going to the route "Back" would return to is the
    /// same as going back, so pages that return with a button of their own
    /// keep the history the user expects.
    pub fn go(&mut self, route: Route, cx: &mut Context<Self>) {
        if self.history.go(route) {
            cx.notify();
        }
    }

    /// Replace the current route without adding history.
    pub fn replace(&mut self, route: Route, cx: &mut Context<Self>) {
        self.history.current = route;
        cx.notify();
    }

    pub fn back(&mut self, cx: &mut Context<Self>) {
        if self.history.back() {
            cx.notify();
        }
    }

    pub fn forward(&mut self, cx: &mut Context<Self>) {
        if self.history.forward() {
            cx.notify();
        }
    }
}

pub(crate) fn install(cx: &mut App) {
    let nav = cx.new(|_| Navigator {
        history: History::new(Route::Library),
    });
    cx.set_global(NavigatorHandle(nav));
}

/// The navigator entity.
pub fn navigator(cx: &App) -> Entity<Navigator> {
    cx.global::<NavigatorHandle>().0.clone()
}

/// Navigate to a route.
pub fn navigate(route: Route, cx: &mut App) {
    navigator(cx).update(cx, |n, cx| n.go(route, cx));
}

pub fn go_back(cx: &mut App) {
    navigator(cx).update(cx, |n, cx| n.back(cx));
}

pub fn go_forward(cx: &mut App) {
    navigator(cx).update(cx, |n, cx| n.forward(cx));
}

#[cfg(test)]
#[path = "nav_tests.rs"]
mod tests;
