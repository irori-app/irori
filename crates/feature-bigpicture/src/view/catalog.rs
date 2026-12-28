//! Only materialize the active catalog view. Both tabs share a snapshot.
use super::{BigPictureView, Colors, HeroZone, Metrics, PageView, Selection, Tab};
use crate::model::{Show, library_games, show_options};
use gpui_kit::component::v_flex;
use gpui_kit::{AnyElement, App, Context, ParentElement as _, SharedString, Styled as _, Window};
use irori_core::{GameId, GameInfo};
use irori_services::{LibrarySnapshot, UserData};
use irori_ui::models;
use std::{rc::Rc, sync::Arc};

impl BigPictureView {
    fn ensure_index(&mut self, cx: &mut Context<Self>) {
        if self.library.index_started {
            return;
        }
        self.library.index_started = true;
        let b = irori_ui::backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move { b.achievement_index().await });
        cx.spawn(async move |this, cx| {
            let loaded = task.await.is_some();
            this.update(cx, |this, cx| {
                this.library.index_ready = loaded;
                this.library.index_started = loaded;
                if loaded && this.tab == Tab::Library && !this.hidden {
                    this.refresh(cx);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Direct links must not depend on building an unfiltered Library tab.
    pub(crate) fn find_game(&self, id: &GameId) -> Option<&Arc<GameInfo>> {
        let (catalog, user) = &self.catalog;
        if catalog.hidden_locked && user.hidden.contains(&id.key()) {
            return None;
        }
        catalog.get(id)
    }

    pub(super) fn selection(&self) -> Selection {
        let home = self.home_focused().and_then(|(r, c)| {
            Some((self.rows.get(r)?.kind.id(), self.home_games(r).get(c)?.id()))
        });
        Selection {
            home: home.or_else(|| self.selected.home.clone()),
            library: self
                .library
                .games
                .get(self.library.ix)
                .map(|g| g.id())
                .or_else(|| self.selected.library.clone()),
            focus: self.library.focus,
            page: self.page.as_ref().map_or(PageView::Hero, |p| p.view),
            hero: self.page.as_ref().map_or(HeroZone::ActionBar, |p| p.zone),
        }
    }

    /// Rebuild only the visible tab. Hidden lists keep their cursor by id,
    /// releasing references to previous catalogs as soon as they go stale.
    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        // A search or an index read started before hiding can finish later.
        // The visibility handler reconciles against the latest snapshot.
        if self.hidden {
            return;
        }
        let m = models(cx);
        let (snapshot, user, categories) = {
            let lib = m.library.read(cx);
            (
                lib.snapshot.clone(),
                lib.user.clone(),
                lib.categories.clone(),
            )
        };
        if !Arc::ptr_eq(&self.catalog.0, &snapshot) || !Arc::ptr_eq(&self.catalog.1, &user) {
            self.selected = self.selection();
            self.catalog = (snapshot.clone(), user.clone());
            if self.tab != Tab::Home || self.page.is_some() {
                self.rows.clear();
                self.rows_key = None;
            }
            if self.tab != Tab::Library || self.page.is_some() {
                self.library.games.clear();
                self.library.key = None;
                self.show_options = None;
            }
        }
        self.tab_dirty = self.page.is_some();
        if self.tab_dirty {
            return;
        }
        if self.tab == Tab::Home {
            let max_recent = m.settings.read(cx).app.max_recent_games;
            self.refresh_home_rows(&snapshot, &user, &categories, max_recent, cx);
        } else {
            self.ensure_index(cx);
            self.refresh_library(snapshot, user, Arc::as_ptr(&categories) as usize, cx);
        }
        if self.hero.is_none() {
            self.hero = self.focused_game().cloned();
        }
    }

    fn refresh_library(
        &mut self,
        snapshot: Arc<LibrarySnapshot>,
        user: Arc<UserData>,
        user_ptr: usize,
        cx: &App,
    ) {
        // The category index is new whenever the user data is, and with new
        // HowLongToBeat times or a new day.
        let achievements = irori_ui::backend(cx).cached_achievement_index();
        let ach_ptr = Arc::as_ptr(&achievements) as usize;
        let options = self.show_options(&snapshot, &user, &achievements);
        let lib = &mut self.library;
        lib.filter.query = lib.search.read(cx).value().trim().to_string();
        if !options.contains(&lib.filter.show)
            && (lib.index_ready || lib.filter.show != Show::Achievements)
        {
            lib.filter.show = Default::default();
        }
        let key = (snapshot.revision, user_ptr, ach_ptr, lib.filter.clone());
        if lib.key.as_ref() != Some(&key) {
            let previous = lib
                .games
                .get(lib.ix)
                .map(|g| g.id())
                .or_else(|| self.selected.library.take());
            irori_core::activity_metrics::count(|c| &c.library);
            lib.games = library_games(&snapshot, &user, &achievements, &lib.filter);
            lib.key = Some(key);
            lib.ix = previous
                .and_then(|id| lib.games.iter().position(|g| g.id() == id))
                .unwrap_or_else(|| {
                    if lib.games.is_empty() {
                        0
                    } else {
                        lib.ix.min(lib.games.len() - 1)
                    }
                });
        }
    }

    pub(super) fn render_catalog(
        &mut self,
        c: Colors,
        metrics: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(AnyElement, AnyElement)> {
        if self.hidden {
            return None;
        }
        let empty = models(cx).library.read(cx).snapshot.games.is_empty();
        if empty || self.page.is_none() {
            self.sync_log(None, cx);
        }
        let content = if let Some(welcome) = self.render_welcome(c, metrics, cx) {
            welcome
        } else if empty {
            self.render_empty_screen(c, metrics, cx)
        } else if self.page.is_some() {
            self.render_page(c, metrics, window, cx)
        } else if let Some(context) = self.menu_context(c, metrics, window, cx) {
            context
        } else {
            let tab = match self.tab {
                Tab::Home => self.render_home_layout(c, metrics, window, cx),
                Tab::Library => self.render_library(c, metrics, window, cx),
            };
            // A tab (or the tab under a closed page) rises in as it appears,
            // and again when Home changes layout; it keeps its id while
            // showing, so this plays once.
            if irori_ui::style::reduce_motion(cx) {
                tab
            } else {
                irori_ui::motion::rise_in(
                    SharedString::from(format!(
                        "bp-tab-{:?}-{}",
                        self.tab,
                        self.look.layout().id()
                    )),
                    v_flex().flex_1().min_h_0().size_full().child(tab),
                    12.,
                )
            }
        };
        let backdrop = self.render_backdrop(c, window, cx);
        Some((backdrop, content))
    }

    /// The Library tab's Show choices for this library.
    pub(super) fn show_options(
        &mut self,
        snapshot: &LibrarySnapshot,
        user: &Arc<UserData>,
        achievements: &Arc<irori_services::AchievementIndex>,
    ) -> Rc<Vec<Show>> {
        let key = (
            snapshot.revision,
            Arc::as_ptr(user) as usize,
            Arc::as_ptr(achievements) as usize,
        );
        if let Some((k, options)) = &self.show_options
            && *k == key
        {
            return options.clone();
        }
        let options = Rc::new(show_options(snapshot, user, achievements));
        self.show_options = Some((key, options.clone()));
        self.show_option_computes += 1;
        options
    }

    /// How many times the Show choices were worked out.
    #[cfg(test)]
    pub(crate) fn show_option_computes(&self) -> usize {
        self.show_option_computes
    }
}
