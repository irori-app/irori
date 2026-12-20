//! Game page opening, Hero action bar activation, 2D Hero zone navigation,
//! and hero backdrop tracking.

use std::sync::Arc;

use gpui_kit::{App, Context, ScrollHandle, Window, px};
use irori_core::{GameId, GameInfo};
use irori_ui::models;

use super::page::{
    HeroBarButton, hero_bar_buttons, hero_description, hero_tags, overview_screenshots,
};
use super::picker::PickerKind;
use super::{
    AchFocus, AchievementFilter, AchievementSort, BigPictureView, GamePage, HERO_DELAY, HeroZone,
    NewsFilter, NewsFocus, OptionsFocus, OptionsTab, PageView, page,
};
use crate::gamepad::GamepadInput;
use crate::model::{GameAction, cover_action, disabled_reason, main_action};

impl BigPictureView {
    pub(super) fn open_page(&mut self, id: GameId, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        let (game, related) = {
            let lib = models(cx).library.read(cx);
            let game = lib
                .snapshot
                .enriched(&id)
                .or_else(|| self.find_game(&id).cloned());
            let related = match game.as_ref() {
                Some(g) => {
                    let extra_genres: &[String] = if lib.snapshot.store_tags(g).is_empty() {
                        g.extra.as_ref().map(|e| e.genres.as_slice()).unwrap_or(&[])
                    } else {
                        &[]
                    };
                    irori_services::related::related_games(
                        g,
                        extra_genres,
                        &lib.snapshot,
                        &lib.user,
                        6,
                    )
                }
                None => Vec::new(),
            };
            (game, related)
        };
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
        let load_task = Self::load_page_extras(id.clone(), game.clone(), related, cx);
        self.page = Some(GamePage {
            id,
            logo_spot: Default::default(),
            view: PageView::Hero,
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
            news_filter: NewsFilter::All,
            news_focus: NewsFocus::Reader,
            news_ix: 0,
            news_list_scroll: ScrollHandle::new(),
            news_reader_scroll: ScrollHandle::new(),
            platform: None,
            mods_vanilla: false,
            extras: initial_extras,
            _load_task: Some(load_task),
            ludusavi_busy: false,
            _ludusavi_task: None,
            refreshing_details: false,
        });
        if let Some(game) = game
            && self.hero.as_ref().map(|h| h.id()) != Some(game.id())
        {
            self.hero_task = None;
            self.hero_prev = self.hero.take();
            self.hero = Some(game);
            self.hero_gen += 1;
        }
        self.after_focus_change(cx);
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
            && irori_ui::backend(cx).store_manages_installs(game.runner())
            && game.third_party_managed_app.is_none()
        {
            self.open_install_sheet(game, platform, cx);
            return;
        }
        self.run_game_action(action, game, platform, vanilla, window, cx);
    }

    /// 2D controller navigation on [`PageView::Hero`].
    pub(super) fn hero_page_input(
        &mut self,
        input: GamepadInput,
        game: &Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.page_state(game, cx);
        if input == GamepadInput::Back {
            if self.show_log {
                self.show_log = false;
            } else {
                self.page = None;
                self.perf_studio = None;
            }
            self.after_focus_change(cx);
            return;
        }
        if matches!(input, GamepadInput::PrevPage | GamepadInput::NextPage) && self.log.is_some() {
            self.scroll_log_page(input == GamepadInput::NextPage, cx);
            return;
        }
        if input == GamepadInput::Search && main_action(state) == GameAction::Play {
            self.activate_action(GameAction::PlayWithLog, game.clone(), window, cx);
            return;
        }
        if input == GamepadInput::Alt {
            let act = if state.playing {
                GameAction::BackToGame
            } else {
                main_action(state)
            };
            self.activate_action(act, game.clone(), window, cx);
            return;
        }

        let buttons = hero_bar_buttons(state);
        let (has_shots, shot_count, has_about, has_news, rel_count, has_ach) = {
            let Some(page) = self.page.as_ref() else {
                return;
            };
            let extra = page.extras.extra.as_ref();
            let shots = overview_screenshots(game, extra).len();
            let lib = models(cx).library.read(cx);
            let store_tags = lib.snapshot.store_tags(game);
            let about = hero_description(game, extra).is_some()
                || !hero_tags(game, extra, store_tags).is_empty();
            let news = models(cx).settings.read(cx).app.news
                && page
                    .extras
                    .news
                    .as_ref()
                    .is_some_and(|r| !r.items.is_empty());
            let ach = page
                .extras
                .achievement_list
                .as_deref()
                .is_some_and(|l| !l.is_empty())
                || page
                    .extras
                    .achievements
                    .as_ref()
                    .is_some_and(|a| a.total > 0);
            (
                shots > 0,
                shots,
                about,
                news,
                page.extras.related.len(),
                ach,
            )
        };

        let mut left_zones: Vec<HeroZone> = Vec::new();
        if has_shots {
            left_zones.push(HeroZone::Screenshots);
        }
        if has_about {
            left_zones.push(HeroZone::About);
        }
        if has_news {
            left_zones.push(HeroZone::NewsCard);
        }
        if rel_count > 0 {
            left_zones.push(HeroZone::Related);
        }

        let right_top = if has_ach {
            HeroZone::AchievementsCard
        } else {
            HeroZone::Details
        };
        let mut open_related: Option<GameId> = None;
        let mut activate_btn: Option<HeroBarButton> = None;

        if let Some(p) = self.page.as_mut() {
            let zone = p.zone;
            match (zone, input) {
                (HeroZone::ActionBar, GamepadInput::Left) => p.bar_ix = p.bar_ix.saturating_sub(1),
                (HeroZone::ActionBar, GamepadInput::Right) => {
                    p.bar_ix = (p.bar_ix + 1).min(buttons.len().saturating_sub(1));
                }
                (HeroZone::ActionBar, GamepadInput::Down) if !self.show_log => {
                    p.zone = left_zones.first().copied().unwrap_or(right_top);
                }
                (HeroZone::ActionBar, GamepadInput::Confirm) => {
                    let ix = p.bar_ix.min(buttons.len().saturating_sub(1));
                    activate_btn = buttons.get(ix).copied();
                }
                (HeroZone::Screenshots, GamepadInput::Left) => {
                    p.screenshot_ix = p.screenshot_ix.saturating_sub(1);
                }
                (HeroZone::Screenshots, GamepadInput::Right) => {
                    if p.screenshot_ix < shot_count.min(4).saturating_sub(1) {
                        p.screenshot_ix += 1;
                    } else {
                        p.zone = right_top;
                    }
                }
                (HeroZone::Screenshots, GamepadInput::Confirm) if shot_count > 0 => {
                    p.screenshot_lightbox = Some(p.screenshot_ix.min(shot_count - 1));
                }
                (HeroZone::About, GamepadInput::Right) => p.zone = right_top,
                (HeroZone::About, GamepadInput::Confirm) => p.about_expanded = !p.about_expanded,
                (HeroZone::NewsCard, GamepadInput::Right) => p.zone = HeroZone::Details,
                (HeroZone::NewsCard, GamepadInput::Confirm) => p.enter_news(),
                (HeroZone::Related, GamepadInput::Left) => {
                    p.related_ix = p.related_ix.saturating_sub(1);
                }
                (HeroZone::Related, GamepadInput::Right) if rel_count > 0 => {
                    if p.related_ix + 1 < rel_count {
                        p.related_ix += 1;
                    } else {
                        p.zone = HeroZone::Details;
                    }
                }
                (HeroZone::Related, GamepadInput::Confirm) => {
                    open_related = p.extras.related.get(p.related_ix).map(|r| r.game.id());
                }
                (
                    HeroZone::Screenshots
                    | HeroZone::About
                    | HeroZone::NewsCard
                    | HeroZone::Related,
                    GamepadInput::Up,
                ) => {
                    p.zone = step_in(&left_zones, zone, -1).unwrap_or(HeroZone::ActionBar);
                }
                (
                    HeroZone::Screenshots
                    | HeroZone::About
                    | HeroZone::NewsCard
                    | HeroZone::Related,
                    GamepadInput::Down,
                ) => {
                    p.zone = step_in(&left_zones, zone, 1).unwrap_or(HeroZone::Details);
                }
                (HeroZone::AchievementsCard, GamepadInput::Up) => p.zone = HeroZone::ActionBar,
                (HeroZone::AchievementsCard, GamepadInput::Down) => p.zone = HeroZone::Details,
                (HeroZone::AchievementsCard, GamepadInput::Left) => {
                    if let Some(&target) = left_zones.first() {
                        p.zone = target;
                    }
                }
                (HeroZone::AchievementsCard, GamepadInput::Confirm) => p.enter_achievements(),
                (HeroZone::Details, GamepadInput::Up) => {
                    p.zone = if has_ach {
                        HeroZone::AchievementsCard
                    } else {
                        left_zones.last().copied().unwrap_or(HeroZone::ActionBar)
                    };
                }
                (HeroZone::Details, GamepadInput::Left) => {
                    if let Some(&target) = left_zones.last() {
                        p.zone = target;
                    }
                }
                _ => {}
            }
            if p.zone != zone {
                sync_hero_scroll_for_zone(&p.hero_scroll, p.zone);
            }
        }

        if let Some(btn) = activate_btn {
            self.activate_hero_button(btn, game.clone(), window, cx);
        } else if let Some(target_id) = open_related {
            self.open_page(target_id, cx);
            return;
        }
        self.after_focus_change(cx);
    }

    pub(super) fn after_focus_change(&mut self, cx: &mut Context<Self>) {
        self.schedule_hero(cx);
        cx.notify();
    }

    /// Follow the focus with the backdrop, and the game's music, once it
    /// rests (see [`HERO_DELAY`]).
    fn schedule_hero(&mut self, cx: &mut Context<Self>) {
        let target = self.focused_game().map(|g| g.id());
        if self.hero.as_ref().map(|g| g.id()) == target {
            self.hero_task = None;
            self.sync_music(cx);
            return;
        }
        self.hero_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HERO_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                let next = this.focused_game().cloned();
                this.hero_prev = this.hero.take();
                this.hero = next;
                this.hero_gen += 1;
                this.sync_music(cx);
                cx.notify();
            });
        }));
    }

    /// Tell the music what Big Picture shows (`crate::music`): the
    /// backdrop's game, whether the window is active and the intro plays.
    pub(super) fn sync_music(&self, cx: &mut App) {
        let scene = crate::music::Scene {
            focused: self.hero.as_ref().map(|g| g.id()),
            window_active: self.was_window_active,
            intro: self.intro.is_some(),
        };
        crate::music::sync(scene, cx);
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
        HeroZone::ActionBar | HeroZone::Screenshots | HeroZone::AchievementsCard => 0.0,
        HeroZone::About => 0.45,
        HeroZone::NewsCard => 0.78,
        HeroZone::Related | HeroZone::Details => 1.0,
    }
}

fn sync_hero_scroll_for_zone(scroll: &ScrollHandle, zone: HeroZone) {
    let max_y = f32::from(scroll.max_offset().y).max(0.0);
    let target_y = -(max_y * hero_scroll_fraction(zone)).clamp(0.0, max_y);
    scroll.set_offset(gpui_kit::point(px(0.0), px(target_y)));
}
