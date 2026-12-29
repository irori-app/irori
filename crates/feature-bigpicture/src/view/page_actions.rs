//! Game page opening, Hero action bar activation, 2D Hero zone navigation,
//! and hero backdrop tracking.

use std::sync::Arc;

use gpui_kit::{Context, ScrollHandle, Window, px};
use irori_core::{GameId, GameInfo};
use irori_ui::models;

use super::page::{
    HeroBarButton, hero_bar_buttons, hero_description, hero_tags, overview_screenshots,
};
use super::{
    AchFocus, AchievementFilter, AchievementSort, BigPictureView, GamePage, HERO_DELAY, HeroTab,
    HeroZone, NewsFocus, OptionsFocus, OptionsTab, PageView, PickerKind, page,
};
use crate::model::{GameAction, cover_action, disabled_reason, main_action};
use irori_ui::gamepad::GamepadInput;

impl BigPictureView {
    pub(super) fn open_page(&mut self, id: GameId, cx: &mut Context<Self>) {
        self.open_page_at(id, false, cx);
    }

    fn page_source(
        &self,
        id: &GameId,
        with_related: bool,
        cx: &gpui_kit::App,
    ) -> (Option<Arc<GameInfo>>, Vec<irori_services::related::Related>) {
        let lib = models(cx).library.read(cx);
        let game = lib
            .snapshot
            .enriched(id)
            .or_else(|| self.find_game(id).cloned());
        let related = match game.as_ref().filter(|_| with_related) {
            Some(g) => {
                let extra_genres: &[String] = if lib.snapshot.store_tags(g).is_empty() {
                    g.extra.as_ref().map(|e| e.genres.as_slice()).unwrap_or(&[])
                } else {
                    &[]
                };
                irori_services::related::related_games(g, extra_genres, &lib.snapshot, &lib.user, 6)
            }
            None => Vec::new(),
        };
        (game, related)
    }

    // Entering a second section is the first time a trophy needs any game extras.
    pub(super) fn resume_page_extras(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &self.page else {
            return;
        };
        if p.dock_request.is_none()
            || p._load_task.is_some()
            || (p.view == PageView::Hero && p.hero_tab == HeroTab::Achievements)
        {
            return;
        }
        let id = p.id.clone();
        let (game, related) = self.page_source(&id, true, cx);
        if let Some(p) = &mut self.page {
            p.extras.related = related.clone();
            p._load_task = Some(Self::load_page_extras(id, game, related, false, cx));
        }
    }

    pub(super) fn open_page_at(&mut self, id: GameId, dock: bool, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        let (game, related) = self.page_source(&id, !dock, cx);
        let hltb = b
            .hltb_times()
            .hours
            .get(&id.key())
            .copied()
            .filter(|&h| h > 0)
            .and_then(|h| page::HltbSummary::from_hours(h, 0, 0));
        let initial_extras = page::PageExtras {
            hltb,
            related: related.clone(),
            ..Default::default()
        };
        let load_task =
            (!dock).then(|| Self::load_page_extras(id.clone(), game.clone(), related, true, cx));
        self.page = Some(GamePage {
            achievement_revision: models(cx).library.read(cx).achievement_revision(&id),
            _achievement_interest: b.watch_achievement_progress(&id),
            id,
            logo_spot: Default::default(),
            view: PageView::Hero,
            hero_tab: HeroTab::Overview,
            dock_request: dock.then_some(super::DockRequest::Loading),
            zone: HeroZone::ActionBar,
            bar_ix: 0,
            hero_scroll: ScrollHandle::new(),
            about_expanded: false,
            screenshot_ix: 0,
            screenshot_lightbox: None,
            related_ix: 0,
            opt_tab: OptionsTab::Manage,
            opt_focus: OptionsFocus::Content,
            opt_ix: 0,
            opt_scroll: ScrollHandle::new(),
            opt_horizontal: false,
            opt_rail_scroll: ScrollHandle::new(),
            ach_filter: AchievementFilter::All,
            ach_sort: AchievementSort::Suggested,
            ach_rarity: None,
            ach_focus: AchFocus::Grid,
            ach_rail_ix: 0,
            ach_list_rev: 0,
            ach_cache: page::AchCache::default(),
            ach_ix: 0,
            ach_scroll: gpui_kit::component::VirtualListScrollHandle::new(),
            ach_revealed: std::collections::HashSet::new(),
            news_focus: NewsFocus::Reader,
            news_ix: 0,
            news_list_scroll: ScrollHandle::new(),
            news_reader_scroll: ScrollHandle::new(),
            platform: None,
            mods_vanilla: false,
            extras: initial_extras,
            _load_task: load_task,
            achievement_task: None,
            ludusavi_busy: false,
            _ludusavi_task: None,
            refreshing_details: false,
        });
        if dock && let Some(p) = &mut self.page {
            p.extras.achievements = b
                .cached_achievement_index()
                .games
                .get(p.id.key_str().as_str())
                .cloned();
            p.enter_achievements();
            self.refresh_page_achievements(cx);
        }
        if let Some(game) = game
            && self.hero.as_ref().map(|h| h.id()) != Some(game.id())
        {
            self.hero_task = None;
            self.replace_hero(Some(game));
        }
        self.after_focus_change(cx);
    }

    pub(super) fn refresh_page_achievements(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &self.page else { return };
        let id = page.id.clone();
        let revision = page.achievement_revision;
        let b = irori_ui::backend(cx);
        let lang = b.settings.app().ui_language.clone();
        let read_id = id.clone();
        let initial = page.dock_request == Some(super::DockRequest::Loading);
        let task = irori_ui::run(cx, async move {
            let list = match b.published_achievements(&read_id, &lang) {
                Some(list) => Some(list),
                None => b.achievements(&read_id, &lang).await.ok(),
            };
            let index = if initial {
                b.achievement_index().await
            } else {
                b.cached_achievement_index()
            };
            Ok((list, index.games.get(read_id.key_str().as_str()).cloned()))
        });
        let job = cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update(cx, |this, cx| {
                let Some(p) = this
                    .page
                    .as_mut()
                    .filter(|p| p.id == id && p.achievement_revision == revision)
                else {
                    return;
                };
                if let Ok((list, summary)) = result {
                    if summary.is_some() || list.is_some() {
                        p.extras.achievements = summary;
                    }
                    if list.is_some() {
                        p.ach_list_rev = p.ach_list_rev.wrapping_add(1);
                        p.extras.achievement_list = list;
                        p.sync_ach_cache();
                    }
                }
                if p.dock_request.is_some() {
                    use super::DockRequest;
                    let b = irori_ui::backend(cx);
                    let empty = b.is_online()
                        && !b.working_offline()
                        && !p.has_achievements()
                        && p.extras
                            .achievement_list
                            .as_ref()
                            .is_some_and(|l| l.is_empty())
                        && !p.extras.achievements.as_ref().is_some_and(|a| a.partial);
                    p.dock_request = Some(if empty {
                        DockRequest::Empty
                    } else {
                        DockRequest::Finished
                    });
                    if empty {
                        this.empty_achievements = Some(id);
                    } else if this.empty_achievements.as_ref() == Some(&id) {
                        this.empty_achievements = None;
                    }
                }
                cx.notify();
            }) {
                tracing::debug!("game page closed during achievement refresh: {e}");
            }
        });
        if let Some(p) = &mut self.page {
            p.achievement_task = Some(job);
        }
    }

    /// Alt on a cover: the focused game's main command without opening its
    /// page (see [`Self::cover_command`]).
    pub(super) fn quick_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(game) = self.tab_game().cloned() {
            self.cover_command(game, window, cx);
        }
    }

    /// Play, or install with defaults, as [`cover_action`] allows; anything
    /// else opens the page.
    pub(super) fn cover_command(
        &mut self,
        game: Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match cover_action(Self::game_state(&game, cx)) {
            Some(action) => self.run_game_action(action, game, None, false, window, cx),
            None => self.open_page(game.id(), cx),
        }
    }

    pub(crate) fn activate_hero_button(
        &mut self,
        btn: HeroBarButton,
        game: Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match btn {
            HeroBarButton::Primary(action) => self.activate_action(action, game, window, cx),
            HeroBarButton::Stop => self.activate_action(GameAction::Stop, game, window, cx),
            HeroBarButton::Status => {
                self.open_picker(PickerKind::PlayStatus { id: game.id() }, cx);
            }
            HeroBarButton::Options => {
                self.enter_options_view(&game, cx);
            }
            HeroBarButton::Favourite => {
                let fav = Self::game_state(&game, cx).favourite;
                self.set_favourite(game.id(), !fav, cx);
                self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
            }
        }
    }

    pub(super) fn activate_action(
        &mut self,
        action: GameAction,
        game: Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = Self::game_state(&game, cx);
        if let Some(reason) = disabled_reason(action, state) {
            use gpui_kit::component::WindowExt as _;
            use gpui_kit::component::notification::Notification;
            window.push_notification(Notification::warning(reason).title(game.title.clone()), cx);
            return;
        }
        if action == GameAction::Uninstall {
            self.open_uninstall_sheet(game.id(), cx);
            return;
        }
        let page_for_game = self.page.as_ref().filter(|p| p.id == game.id());
        let platform = page_for_game.and_then(|p| p.platform);
        let vanilla = page_for_game.is_some_and(|p| p.mods_vanilla);
        if action == GameAction::Install
            && page_for_game.is_some()
            && !crate::model::is_romm_game(&game.id())
            && irori_ui::backend(cx).store_manages_installs(game.runner_ref())
            && game.third_party_managed_app.is_none()
        {
            self.open_install_sheet(game, platform, cx);
            return;
        }
        self.run_game_action(action, game, platform, vanilla, window, cx);
    }

    fn hero_overview_zones(
        &self,
        game: &GameInfo,
        cx: &Context<Self>,
    ) -> (Vec<HeroZone>, usize, usize) {
        let Some(page) = self.page.as_ref() else {
            return (Vec::new(), 0, 0);
        };
        let extra = page.extras.extra.as_ref();
        let shot_count = overview_screenshots(game, extra).len();
        let lib = models(cx).library.read(cx);
        let store_tags = lib.snapshot.store_tags(game);
        let has_about = hero_description(game, extra).is_some()
            || !hero_tags(game, extra, store_tags).is_empty();
        let mut zones = Vec::new();
        if has_about {
            zones.push(HeroZone::About);
        }
        if page.has_achievements() {
            zones.push(HeroZone::AchievementsCard);
        }
        if shot_count > 0 {
            zones.push(HeroZone::Screenshots);
        }
        let rel_count = page.extras.related.len();
        if rel_count > 0 {
            zones.push(HeroZone::Related);
        }
        (zones, shot_count, rel_count)
    }

    fn dispatch_hero_tab_content_input(
        &mut self,
        active_tab: HeroTab,
        input: GamepadInput,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        match active_tab {
            HeroTab::Achievements => self.achievements_input(input, window, cx),
            HeroTab::News => self.news_input(input, cx),
            HeroTab::Details => {
                if let Some(p) = self.page.as_mut()
                    && input == GamepadInput::Up
                {
                    p.zone = HeroZone::TabBar;
                    sync_hero_scroll_for_zone(&p.hero_scroll, p.zone);
                    cx.notify();
                }
            }
            HeroTab::Overview => {}
        }
    }

    /// 2D controller navigation on [`PageView::Hero`] with inline horizontal
    /// tabs (`Overview`, `Achievements`, `News`, `Details`).
    pub(super) fn hero_page_input(
        &mut self,
        input: GamepadInput,
        game: &Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.page_state(game, cx);
        let news_enabled = models(cx).settings.read(cx).app.news;
        let (active_tab, zone, has_rarity) = match self.page.as_ref() {
            Some(p) => (
                p.active_hero_tab(news_enabled),
                p.zone,
                p.ach_rarity.is_some(),
            ),
            None => return,
        };

        if input == GamepadInput::Back {
            if self.show_log {
                self.show_log = false;
            } else if active_tab == HeroTab::Achievements && has_rarity {
                if let Some(p) = self.page.as_mut() {
                    p.set_ach_rarity(None);
                }
            } else {
                self.page = None;
                if let Some(t) = self.tuning.as_ref() {
                    t.clear_perf_studio(cx);
                }
            }
            self.after_focus_change(cx);
            return;
        }
        if matches!(input, GamepadInput::PrevPage | GamepadInput::NextPage) {
            if self.show_log && self.log.is_some() {
                self.scroll_log_page(input == GamepadInput::NextPage, cx);
            } else {
                self.step_hero_tab(
                    if input == GamepadInput::NextPage {
                        1
                    } else {
                        -1
                    },
                    zone != HeroZone::TabBar,
                    cx,
                );
            }
            return;
        }
        if input == GamepadInput::Search {
            if active_tab == HeroTab::Achievements && zone == HeroZone::TabContent {
                self.achievements_input(input, window, cx);
                return;
            }
            if main_action(state) == GameAction::Play {
                self.activate_action(GameAction::PlayWithLog, game.clone(), window, cx);
                return;
            }
        }
        if matches!(input, GamepadInput::PrevTrigger | GamepadInput::NextTrigger)
            && !self.show_log
            && active_tab == HeroTab::Achievements
        {
            self.dispatch_hero_tab_content_input(active_tab, input, window, cx);
            return;
        }
        if input == GamepadInput::Alt && zone != HeroZone::TabContent {
            let act = if state.playing {
                GameAction::BackToGame
            } else {
                main_action(state)
            };
            self.activate_action(act, game.clone(), window, cx);
            return;
        }
        if zone == HeroZone::TabContent {
            self.dispatch_hero_tab_content_input(active_tab, input, window, cx);
            return;
        }

        let buttons = hero_bar_buttons(state);
        let (overview_zones, shot_count, rel_count) = self.hero_overview_zones(game, cx);

        let mut open_related: Option<GameId> = None;
        let mut activate_btn: Option<HeroBarButton> = None;
        let mut tab_delta: Option<isize> = None;

        if let Some(p) = self.page.as_mut() {
            let prev_zone = p.zone;
            match (prev_zone, input) {
                (HeroZone::ActionBar, GamepadInput::Left) => p.bar_ix = p.bar_ix.saturating_sub(1),
                (HeroZone::ActionBar, GamepadInput::Right) => {
                    p.bar_ix = (p.bar_ix + 1).min(buttons.len().saturating_sub(1));
                }
                (HeroZone::ActionBar, GamepadInput::Up)
                    if !self.show_log && p.available_tabs(news_enabled).len() > 1 =>
                {
                    p.zone = HeroZone::TabBar;
                }
                (HeroZone::ActionBar, GamepadInput::Down) if !self.show_log => {
                    if let Some(&first) = overview_zones.first() {
                        p.zone = first;
                    }
                }
                (HeroZone::ActionBar, GamepadInput::Confirm) => {
                    let ix = p.bar_ix.min(buttons.len().saturating_sub(1));
                    activate_btn = buttons.get(ix).copied();
                }
                (HeroZone::TabBar, GamepadInput::Left) => tab_delta = Some(-1),
                (HeroZone::TabBar, GamepadInput::Right) => tab_delta = Some(1),
                (HeroZone::TabBar, GamepadInput::Down | GamepadInput::Confirm) => {
                    p.zone = match active_tab {
                        HeroTab::Overview => HeroZone::ActionBar,
                        HeroTab::Achievements | HeroTab::News | HeroTab::Details => {
                            HeroZone::TabContent
                        }
                    };
                }
                (HeroZone::About, GamepadInput::Confirm) => p.about_expanded = !p.about_expanded,
                (HeroZone::AchievementsCard, GamepadInput::Confirm) => p.enter_achievements(),
                (HeroZone::Screenshots, GamepadInput::Left) => {
                    p.screenshot_ix = p.screenshot_ix.saturating_sub(1);
                }
                (HeroZone::Screenshots, GamepadInput::Right) if shot_count > 0 => {
                    p.screenshot_ix = (p.screenshot_ix + 1).min(
                        shot_count
                            .min(page::overview::STRIP_SHOTS_WIDE)
                            .saturating_sub(1),
                    );
                }
                (HeroZone::Screenshots, GamepadInput::Confirm) if shot_count > 0 => {
                    p.screenshot_lightbox = Some(p.screenshot_ix.min(shot_count - 1));
                }
                (HeroZone::Related, GamepadInput::Left) => {
                    p.related_ix = p.related_ix.saturating_sub(1);
                }
                (HeroZone::Related, GamepadInput::Right) if rel_count > 0 => {
                    p.related_ix = (p.related_ix + 1).min(rel_count - 1);
                }
                (HeroZone::Related, GamepadInput::Confirm) => {
                    open_related = p.extras.related.get(p.related_ix).map(|r| r.game.id());
                }
                (
                    HeroZone::About
                    | HeroZone::AchievementsCard
                    | HeroZone::Screenshots
                    | HeroZone::Related,
                    GamepadInput::Up,
                ) => {
                    p.zone = step_in(&overview_zones, prev_zone, -1).unwrap_or(HeroZone::ActionBar);
                }
                (
                    HeroZone::About
                    | HeroZone::AchievementsCard
                    | HeroZone::Screenshots
                    | HeroZone::Related,
                    GamepadInput::Down,
                ) => {
                    if let Some(next) = step_in(&overview_zones, prev_zone, 1) {
                        p.zone = next;
                    }
                }
                _ => {}
            }
            if p.zone != prev_zone {
                sync_hero_scroll_for_zone(&p.hero_scroll, p.zone);
            }
        }

        if let Some(delta) = tab_delta {
            self.step_hero_tab(delta, false, cx);
            return;
        }
        if let Some(btn) = activate_btn {
            self.activate_hero_button(btn, game.clone(), window, cx);
        } else if let Some(target_id) = open_related {
            self.open_page(target_id, cx);
            return;
        }
        self.after_focus_change(cx);
    }

    pub(super) fn on_resume_running_game_chord(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.return_game(cx, || {
            irori_ui::backend(cx).running_games().into_iter().next()
        }) else {
            return;
        };
        self.close_all_modals(cx);
        self.bg_grab = None;
        self.resume_running_game(id, window, cx);
        cx.notify();
    }

    pub(super) fn on_library_changed(
        &mut self,
        library: &gpui_kit::Entity<irori_ui::models::LibraryModel>,
        cx: &mut Context<Self>,
    ) {
        self.refresh(cx);
        if let Some(p) = self.page.as_mut() {
            let revision = library.read(cx).achievement_revision(&p.id);
            if p.achievement_revision != revision {
                p.achievement_revision = revision;
                self.refresh_page_achievements(cx);
            }
        }
    }

    pub(super) fn after_focus_change(&mut self, cx: &mut Context<Self>) {
        self.schedule_hero(cx);
        cx.notify();
    }

    /// Follow the focus with the backdrop once it rests (see [`HERO_DELAY`]).
    fn schedule_hero(&mut self, cx: &mut Context<Self>) {
        let target = self.focused_game().map(|g| g.id());
        if self.hero.as_ref().map(|g| g.id()) == target {
            self.hero_task = None;
            return;
        }
        self.hero_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HERO_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                let next = this.focused_game().cloned();
                this.replace_hero(next);
                cx.notify();
            });
        }));
    }
}

fn step_in(zones: &[HeroZone], current: HeroZone, delta: isize) -> Option<HeroZone> {
    let pos = zones.iter().position(|z| *z == current)?;
    zones.get(pos.checked_add_signed(delta)?).copied()
}

/// Target vertical scroll fraction (`0.0` top .. `1.0` bottom) for each Hero
/// zone when navigating via controller/keyboard.
pub(crate) fn hero_scroll_fraction(zone: HeroZone) -> f32 {
    match zone {
        HeroZone::ActionBar | HeroZone::TabBar | HeroZone::About => 0.0,
        HeroZone::AchievementsCard => 0.35,
        HeroZone::Screenshots => 0.72,
        HeroZone::Related => 1.0,
        HeroZone::TabContent => 0.30,
    }
}

fn sync_hero_scroll_for_zone(scroll: &ScrollHandle, zone: HeroZone) {
    let max_y = f32::from(scroll.max_offset().y).max(0.0);
    let target_y = -(max_y * hero_scroll_fraction(zone)).clamp(0.0, max_y);
    scroll.set_offset(gpui_kit::point(px(0.0), px(target_y)));
}
