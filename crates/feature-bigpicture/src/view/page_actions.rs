//! Game page opening, row activation, value cycling and hero backdrop tracking.

use std::sync::Arc;

use gpui_kit::{Context, Window};
use irori_core::{GameId, GameInfo};
use irori_ui::models;

use super::{
    AchievementFilter, AchievementSort, BigPictureView, GamePage, HERO_DELAY, OverviewFocus,
    PageFocus, page,
};
use crate::model::{
    GameAction, PagePaneTab, PageRow, cover_action, disabled_reason, install_platforms,
};
use crate::view::perf_studio::PerfTab;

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
                    let extra_genres: &[String] =
                        g.extra.as_ref().map(|e| e.genres.as_slice()).unwrap_or(&[]);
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
            compat: None,
            achievements: None,
            achievement_list: None,
            hltb,
            related: related.clone(),
            mods: Default::default(),
            needs_prepare: false,
            matched_bundled: Vec::new(),
        };
        let load_task = Self::load_page_extras(id.clone(), game.clone(), related, cx);
        self.page = Some(GamePage {
            id,
            ix: 0,
            focus: PageFocus::Dock,
            overview_focus: OverviewFocus::Screenshots,
            screenshot_ix: 0,
            screenshot_lightbox: None,
            related_ix: 0,
            ach_filter: AchievementFilter::All,
            ach_sort: AchievementSort::Suggested,
            ach_list_rev: 0,
            ach_cache: page::AchCache::default(),
            ach_ix: 0,
            ach_scroll: gpui_kit::component::VirtualListScrollHandle::new(),
            ach_revealed: std::collections::HashSet::new(),
            platform: None,
            mods_vanilla: false,
            mods_expanded: false,
            pane_tab: PagePaneTab::Overview,
            extras: initial_extras,
            _load_task: Some(load_task),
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

    pub(super) fn set_pane_tab(
        &mut self,
        tab: PagePaneTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(page) = &mut self.page {
            page.pane_tab = tab;
            page.ach_ix = 0;
            page.sync_ach_cache();
            page.ach_scroll
                .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
            page.screenshot_lightbox = None;
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Alt on a cover: the focused game's main command without opening its
    /// page (see [`Self::cover_command`]).
    pub(super) fn quick_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(game) = self.tab_game().cloned() {
            self.cover_command(game, window, cx);
        }
    }

    pub(super) fn page_mods_state(&self) -> (usize, bool) {
        self.page
            .as_ref()
            .map(|p| {
                let count = p.extras.mods.items.len();
                (count, p.mods_expanded && count > 1)
            })
            .unwrap_or((0, false))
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

    /// Activate a row of the game page (Enter or a click).
    pub(super) fn activate_row(
        &mut self,
        row: PageRow,
        game: Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match row {
            PageRow::Action(action) => self.activate_action(action, game, window, cx),
            PageRow::Mods => {
                let expandable = self
                    .page
                    .as_ref()
                    .is_some_and(|p| p.extras.mods.items.len() > 1);
                if expandable {
                    if let Some(page) = &mut self.page {
                        page.mods_expanded = !page.mods_expanded;
                    }
                    cx.notify();
                } else {
                    self.change_value(PageRow::Mods, &game, true, cx);
                }
            }
            PageRow::Platform
            | PageRow::PlayStatus
            | PageRow::ModItem(_)
            | PageRow::Favourite
            | PageRow::Log
            | PageRow::LogErrors
            | PageRow::Hidden => self.change_value(row, &game, true, cx),
            PageRow::Performance => {
                self.open_perf_studio_for_game(game.id(), game.title.clone(), PerfTab::Hud, cx);
            }
            PageRow::LogFilter => self.open_log_filter(window, cx),
            PageRow::Manage => self.open_manage_sheet(game.id(), cx),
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

    /// Left/Right (or Enter) on a row with a value.
    pub(super) fn change_value(
        &mut self,
        row: PageRow,
        game: &Arc<GameInfo>,
        forward: bool,
        cx: &mut Context<Self>,
    ) {
        let state = Self::game_state(game, cx);
        match row {
            PageRow::PlayStatus => {
                let step = if forward { 1 } else { -1 };
                let id = game.id();
                let next =
                    super::manage_sheet::step_play_status(irori_ui::play_status::of(&id, cx), step);
                irori_ui::play_status::set(&id, next, cx);
            }
            PageRow::Favourite => self.set_favourite(game.id(), !state.favourite, cx),
            PageRow::Hidden => self.set_hidden(game.id(), !state.hidden, cx),
            PageRow::Log => self.show_log = !self.show_log,
            PageRow::LogErrors => self.log_filter.errors_only = !self.log_filter.errors_only,
            PageRow::ModItem(mod_ix) => {
                let toggle_req: Option<(GameId, String, bool)> = {
                    let Some(page) = &mut self.page else {
                        return;
                    };
                    let Some(item) = page.extras.mods.items.get_mut(mod_ix) else {
                        return;
                    };
                    item.enabled = !item.enabled;
                    let next_enabled = item.enabled;
                    let mod_id = item.id.clone();
                    page.extras.mods.enabled_mods =
                        page.extras.mods.items.iter().filter(|m| m.enabled).count();
                    if next_enabled {
                        page.mods_vanilla = false;
                    }
                    Some((page.id.clone(), mod_id, next_enabled))
                };
                if let Some((id, mod_id, next_enabled)) = toggle_req {
                    let b = irori_ui::backend(cx);
                    let target_id = id.clone();
                    let task = irori_ui::run(cx, async move {
                        let res = b.set_mod_enabled(&target_id, &mod_id, next_enabled).await;
                        let b_mods = b.clone();
                        let summary_id = target_id.clone();
                        let summary = b
                            .spawn_blocking(move || b_mods.game_mods_summary(&summary_id))
                            .await
                            .unwrap_or_default();
                        res.map(|()| summary)
                    });
                    cx.spawn(async move |this, cx| {
                        let res = task.await;
                        if let Ok(summary) = res {
                            let _ = this.update(cx, |this, cx| {
                                if let Some(page) = &mut this.page
                                    && page.id == id
                                {
                                    page.extras.mods = summary;
                                    cx.notify();
                                }
                            });
                        }
                    })
                    .detach();
                }
            }
            PageRow::Mods => {
                let switch_to: Option<(GameId, String)> = {
                    let Some(page) = &mut self.page else {
                        return;
                    };
                    let profiles = &page.extras.mods.profiles;
                    if profiles.len() <= 1 {
                        page.mods_vanilla = !page.mods_vanilla;
                        None
                    } else {
                        // Cycle through [profile_0, ..., profile_n-1, Vanilla].
                        let slots = profiles.len() + 1;
                        let current = if page.mods_vanilla {
                            profiles.len()
                        } else {
                            profiles
                                .iter()
                                .position(|(id, _)| id == &page.extras.mods.active_profile_id)
                                .unwrap_or(0)
                        };
                        let next = if forward {
                            (current + 1) % slots
                        } else {
                            (current + slots - 1) % slots
                        };
                        if next == profiles.len() {
                            page.mods_vanilla = true;
                            None
                        } else {
                            let target_id = profiles[next].0.clone();
                            page.mods_vanilla = false;
                            page.extras.mods.active_profile_id = target_id.clone();
                            Some((page.id.clone(), target_id))
                        }
                    }
                };
                if let Some((id, profile_id)) = switch_to {
                    let b = irori_ui::backend(cx);
                    let switch_id = id.clone();
                    let task = irori_ui::run(cx, async move {
                        b.switch_mod_profile(&switch_id, profile_id).await?;
                        let b_mods = b.clone();
                        let summary_id = switch_id.clone();
                        Ok(
                            b.spawn_blocking(move || b_mods.game_mods_summary(&summary_id))
                                .await
                                .unwrap_or_default(),
                        )
                    });
                    cx.spawn(async move |this, cx| {
                        if let Ok(summary) = task.await {
                            let _ = this.update(cx, |this, cx| {
                                if let Some(page) = &mut this.page
                                    && page.id == id
                                {
                                    page.extras.mods = summary;
                                    cx.notify();
                                }
                            });
                        }
                    })
                    .detach();
                }
            }
            PageRow::Platform => {
                let platforms = install_platforms(game);
                let Some(page) = &mut self.page else {
                    return;
                };
                let current = page
                    .platform
                    .unwrap_or_else(|| crate::model::default_platform(game));
                let ix = platforms.iter().position(|p| *p == current).unwrap_or(0);
                let len = platforms.len().max(1);
                let next = if forward {
                    (ix + 1) % len
                } else {
                    (ix + len - 1) % len
                };
                page.platform = platforms.get(next).copied();
            }
            _ => {}
        }
        cx.notify();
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
                this.hero_prev = this.hero.take();
                this.hero = next;
                this.hero_gen += 1;
                cx.notify();
            });
        }));
    }

    pub(super) fn enter_page_pane(&mut self, game: &Arc<GameInfo>, cx: &mut Context<Self>) {
        let shots = page::overview_screenshots(game).len();
        let Some(page) = &mut self.page else {
            return;
        };
        let related_len = page.extras.related.len();
        let can_enter = match page.pane_tab {
            PagePaneTab::Overview => shots > 0 || related_len > 0,
            PagePaneTab::Achievements => {
                page.extras
                    .achievement_list
                    .as_ref()
                    .is_some_and(|l| !l.is_empty())
                    || page
                        .extras
                        .achievements
                        .as_ref()
                        .is_some_and(|a| a.total > 0)
            }
            PagePaneTab::Compatibility | PagePaneTab::Details => true,
        };
        if !can_enter {
            return;
        }
        page.focus = PageFocus::Pane;
        if page.pane_tab == PagePaneTab::Achievements {
            page.sync_ach_cache();
        }
        if page.pane_tab == PagePaneTab::Overview {
            page.overview_focus = if shots > 0 {
                OverviewFocus::Screenshots
            } else {
                OverviewFocus::Related
            };
        }
        cx.notify();
    }

    pub(super) fn page_pane_input(
        &mut self,
        input: crate::gamepad::GamepadInput,
        game: &Arc<GameInfo>,
        cx: &mut Context<Self>,
    ) {
        use crate::gamepad::GamepadInput;
        let Some(tab) = self.page.as_ref().map(|p| p.pane_tab) else {
            return;
        };
        if input == GamepadInput::Back {
            if let Some(page) = &mut self.page {
                page.focus = PageFocus::Dock;
            }
            cx.notify();
            return;
        }
        match tab {
            PagePaneTab::Overview => {
                let shots = page::overview_screenshots(game).len();
                let mut open_related: Option<GameId> = None;
                if let Some(page) = &mut self.page {
                    let rel_len = page.extras.related.len();
                    match page.overview_focus {
                        OverviewFocus::Screenshots => match input {
                            GamepadInput::Left => {
                                if page.screenshot_ix == 0 {
                                    page.focus = PageFocus::Dock;
                                } else {
                                    page.screenshot_ix -= 1;
                                }
                            }
                            GamepadInput::Right if shots > 0 => {
                                page.screenshot_ix = (page.screenshot_ix + 1).min(shots - 1);
                            }
                            GamepadInput::Down if rel_len > 0 => {
                                page.overview_focus = OverviewFocus::Related;
                                page.related_ix = page.related_ix.min(rel_len - 1);
                            }
                            GamepadInput::Confirm if shots > 0 => {
                                page.screenshot_lightbox = Some(page.screenshot_ix.min(shots - 1));
                            }
                            _ => {}
                        },
                        OverviewFocus::Related => match input {
                            GamepadInput::Left => {
                                if page.related_ix == 0 {
                                    page.focus = PageFocus::Dock;
                                } else {
                                    page.related_ix -= 1;
                                }
                            }
                            GamepadInput::Right if rel_len > 0 => {
                                page.related_ix = (page.related_ix + 1).min(rel_len - 1);
                            }
                            GamepadInput::Up if shots > 0 => {
                                page.overview_focus = OverviewFocus::Screenshots;
                                page.screenshot_ix = page.screenshot_ix.min(shots - 1);
                            }
                            GamepadInput::Search => {
                                page.cycle_ach_sort();
                            }
                            GamepadInput::Confirm => {
                                if let Some(rel) = page.extras.related.get(page.related_ix) {
                                    open_related = Some(rel.game.id());
                                }
                            }
                            _ => {}
                        },
                    }
                }
                if let Some(target_id) = open_related {
                    self.open_page(target_id, cx);
                    return;
                }
            }
            PagePaneTab::Achievements => {
                if let Some(page) = &mut self.page {
                    page.sync_ach_cache();
                    let len = page.ach_cache.item_len();
                    match input {
                        GamepadInput::Left => match page.ach_filter.step(-1) {
                            Some(prev) => page.set_ach_filter(prev),
                            None => page.focus = PageFocus::Dock,
                        },
                        GamepadInput::Right => {
                            if let Some(next) = page.ach_filter.step(1) {
                                page.set_ach_filter(next);
                            }
                        }
                        GamepadInput::Up if len > 0 => {
                            page.ach_ix = page.ach_ix.saturating_sub(1);
                            page.scroll_to_ach();
                        }
                        GamepadInput::Down if len > 0 => {
                            page.ach_ix = (page.ach_ix + 1).min(len - 1);
                            page.scroll_to_ach();
                        }
                        GamepadInput::Search => {
                            page.cycle_ach_sort();
                        }
                        GamepadInput::Confirm => {
                            if let Some(ach) = page.ach_cache.achievement_at(
                                page.ach_ix,
                                page.extras.achievement_list.as_deref().map(Vec::as_slice),
                            ) && !ach.visible
                                && !ach.is_unlocked()
                            {
                                let key = ach.id.clone();
                                if !page.ach_revealed.remove(&key) {
                                    page.ach_revealed.insert(key);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            PagePaneTab::Compatibility | PagePaneTab::Details => {
                if input == GamepadInput::Left
                    && let Some(page) = &mut self.page
                {
                    page.focus = PageFocus::Dock;
                }
            }
        }
        cx.notify();
    }
}
