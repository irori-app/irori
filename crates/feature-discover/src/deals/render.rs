//! GPUI `Render` implementation and virtualized catalog list for [`DealsSection`].

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, canvas, div, list, rems,
};
use irori_core::{GameId, GameInfo, Runner, sort_key};
use irori_extras::discounts::{CatalogProduct, DealBundle, DealsRegion, FreeGame};
use irori_ui::components::CapsuleBtnVariant;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;

use crate::common::{
    cap_btn, cap_btn_xs, cap_icon_btn, capsule_input, card_grid_columns, row_between,
    status_banner_card, tonal_pill_surface,
};

use super::sections::{render_bundles_grid, render_free_grid};
use super::{
    DealsScopeTab, DealsSection, DealsState, PAGE, SearchState, active_region,
    deal_effective_steam_id, load,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OwnedGameMatch {
    pub game_id: GameId,
    pub runners: Vec<Runner>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct OwnedGames {
    pub titles: HashSet<String>,
    pub by_title: HashMap<String, OwnedGameMatch>,
    pub by_steam_app_id: HashMap<String, OwnedGameMatch>,
}

impl OwnedGames {
    pub(super) fn match_deal(
        &self,
        p: &CatalogProduct,
        eff_steam_id: Option<&str>,
    ) -> Option<&OwnedGameMatch> {
        if let Some(m) = self.by_title.get(&sort_key(&p.title)) {
            return Some(m);
        }
        if p.is_dlc
            || p.product_type.eq_ignore_ascii_case("dlc")
            || p.product_type.eq_ignore_ascii_case("pack")
        {
            return None;
        }
        let sid = eff_steam_id.or(p.steam_app_id.as_deref())?.trim();
        self.by_steam_app_id.get(sid)
    }

    pub(super) fn effective_titles_for<'a>(
        &'a self,
        products: &[CatalogProduct],
        resolved_steam_ids: &HashMap<String, String>,
    ) -> Cow<'a, HashSet<String>> {
        if self.by_steam_app_id.is_empty() {
            return Cow::Borrowed(&self.titles);
        }
        let mut extra: Option<HashSet<String>> = None;
        for p in products {
            if p.is_dlc
                || p.product_type.eq_ignore_ascii_case("dlc")
                || p.product_type.eq_ignore_ascii_case("pack")
            {
                continue;
            }
            if let Some(sid) = deal_effective_steam_id(p, resolved_steam_ids)
                && self.by_steam_app_id.contains_key(sid.trim())
            {
                let k = sort_key(&p.title);
                if !self.titles.contains(&k) {
                    extra.get_or_insert_with(|| self.titles.clone()).insert(k);
                }
            }
        }
        match extra {
            Some(set) => Cow::Owned(set),
            None => Cow::Borrowed(&self.titles),
        }
    }
}

fn primary_copy_rank(g: &GameInfo) -> (bool, u8) {
    let tier = match g.runner_ref() {
        Runner::Sideload | Runner::Emulation => 1,
        Runner::Psn => 2,
        _ => 0,
    };
    (!g.is_installed, tier)
}

fn push_unique_runner(runners: &mut Vec<Runner>, runner: Runner) {
    if !runners.contains(&runner) {
        runners.push(runner);
    }
}

fn is_numeric_steam_app_id(raw: &str) -> bool {
    raw.parse::<u32>().is_ok_and(|id| id > 0)
}

pub(super) fn collect_owned_games<'a>(
    entries: impl IntoIterator<Item = (&'a GameInfo, &'a [GameId])>,
) -> OwnedGames {
    let mut out = OwnedGames::default();
    let mut ranks: HashMap<String, (bool, u8)> = HashMap::new();
    let mut alt_candidates: Vec<(String, String)> = Vec::new();
    let mut steam_links: Vec<(String, String)> = Vec::new();

    for (g, grouped_copies) in entries {
        if g.is_dlc {
            continue;
        }
        let key = sort_key(&g.title);
        if key.is_empty() {
            continue;
        }
        let id = g.id();
        let rank = primary_copy_rank(g);

        match out.by_title.get_mut(&key) {
            None => {
                let mut runners = Vec::with_capacity(grouped_copies.len().max(1));
                push_unique_runner(&mut runners, id.runner.clone());
                for copy in grouped_copies {
                    push_unique_runner(&mut runners, copy.runner.clone());
                }
                out.titles.insert(key.clone());
                out.by_title.insert(
                    key.clone(),
                    OwnedGameMatch {
                        game_id: id.clone(),
                        runners,
                    },
                );
                ranks.insert(key.clone(), rank);
            }
            Some(existing) => {
                let wins = ranks.get(&key).is_none_or(|&cur| rank < cur);
                if wins {
                    ranks.insert(key.clone(), rank);
                    existing.game_id = id.clone();
                    existing.runners.retain(|r| *r != id.runner);
                    existing.runners.insert(0, id.runner.clone());
                } else {
                    push_unique_runner(&mut existing.runners, id.runner.clone());
                }
                for copy in grouped_copies {
                    push_unique_runner(&mut existing.runners, copy.runner.clone());
                }
            }
        }

        for alt in &g.alt_titles {
            let alt_key = sort_key(alt);
            if !alt_key.is_empty() && alt_key != key {
                alt_candidates.push((alt_key, key.clone()));
            }
        }
        if id.runner == Runner::Steam && is_numeric_steam_app_id(&id.app_name) {
            steam_links.push((id.app_name.to_string(), key.clone()));
        }
        for copy in grouped_copies {
            if copy.runner == Runner::Steam && is_numeric_steam_app_id(&copy.app_name) {
                steam_links.push((copy.app_name.to_string(), key.clone()));
            }
        }
    }

    for (alt_key, primary_key) in alt_candidates {
        if !out.by_title.contains_key(&alt_key)
            && let Some(matched) = out.by_title.get(&primary_key).cloned()
        {
            out.titles.insert(alt_key.clone());
            out.by_title.insert(alt_key, matched);
        }
    }
    for (steam_id, primary_key) in steam_links {
        if !out.by_steam_app_id.contains_key(&steam_id)
            && let Some(matched) = out.by_title.get(&primary_key).cloned()
        {
            out.by_steam_app_id.insert(steam_id, matched);
        }
    }
    out
}

pub(super) fn owned_games(cx: &App) -> OwnedGames {
    let snap = &models(cx).library.read(cx).snapshot;
    collect_owned_games(
        snap.games
            .iter()
            .map(|g| (g.as_ref(), snap.copies_of(&g.id()))),
    )
}

pub(super) fn owned_stores_label(runners: &[Runner]) -> String {
    let mut labels: Vec<String> = Vec::with_capacity(runners.len());
    for runner in runners {
        let name = irori_ui::i18n::runner_name(runner);
        if !name.is_empty() && !labels.iter().any(|existing| existing == name.as_ref()) {
            labels.push(name.to_string());
        }
    }
    labels.join(", ")
}

pub(super) fn owned_tooltip_label(owned: &OwnedGameMatch) -> SharedString {
    let stores = owned_stores_label(&owned.runners);
    if stores.is_empty() {
        t("manage.deals.owned")
    } else {
        t_args("manage.deals.owned_on", &[("store", &stores)])
    }
}

pub(super) fn empty_state_box(
    icon: IconName,
    message: SharedString,
    action: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let muted = UiColors::of(cx).muted;
    v_flex()
        .w_full()
        .py_8()
        .items_center()
        .gap_2p5()
        .child(icon_halo(icon, muted, rems(2.5), cx))
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(muted)
                .child(message),
        )
        .children(action)
        .into_any_element()
}

pub(super) fn card_rows(cards: Vec<AnyElement>, cols: usize) -> AnyElement {
    let stride = cols.max(1);
    let mut iter = cards.into_iter().peekable();
    let mut rows = Vec::new();
    while iter.peek().is_some() {
        let mut row = h_flex().w_full().gap_3().items_stretch();
        let mut count = 0;
        for card in iter.by_ref().take(stride) {
            row = row.child(card);
            count += 1;
        }
        for _ in count..stride {
            row = row.child(div().flex_1().min_w_0());
        }
        rows.push(row.into_any_element());
    }
    v_flex().w_full().gap_3().children(rows).into_any_element()
}

fn filter_slice<'a, T: Clone>(
    items: &'a [T],
    q: &str,
    pred: impl Fn(&T, &str) -> bool,
) -> Cow<'a, [T]> {
    if q.is_empty() {
        Cow::Borrowed(items)
    } else {
        Cow::Owned(items.iter().filter(|x| pred(x, q)).cloned().collect())
    }
}

fn scroll_pane(id: &'static str, content: AnyElement) -> AnyElement {
    v_flex()
        .id(id)
        .size_full()
        .min_h_0()
        .overflow_y_scrollbar()
        .child(content)
        .into_any_element()
}

impl DealsSection {
    fn render_deals_list(
        &mut self,
        cols: usize,
        region: &'static DealsRegion,
        has_active_chips: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (total, stride) = (self.visible.len(), cols.max(1));
        let is_wishlist = self.scope_tab == DealsScopeTab::Wishlist;
        let has_header = is_wishlist || has_active_chips || !self.cached.failed.is_empty();
        let header_slots = usize::from(has_header);
        let row_count = self.cached.visible_products.len().div_ceil(stride);
        let has_more = total > self.shown;
        let remaining = total.saturating_sub(self.shown);
        let item_count = header_slots + row_count + usize::from(has_more);
        let next_key = (
            self.scope_tab,
            cols,
            has_active_chips,
            !self.cached.failed.is_empty(),
            total,
        );
        if self.list_key != next_key {
            self.list_key = next_key;
            self.list_count = item_count;
            self.list_state.reset(item_count);
        } else if self.list_count != item_count {
            let old = self.list_count;
            self.list_count = item_count;
            if item_count > old {
                let splice_at = old.saturating_sub(usize::from(has_more));
                self.list_state
                    .splice(splice_at..old, item_count - splice_at);
            } else {
                self.list_state.reset(item_count);
            }
        }

        let products = Rc::new(self.cached.visible_products.clone());
        let failed = Rc::new(self.cached.failed.clone());
        let width_tracker = self.grid_width.clone();
        let scheduled = Rc::new(Cell::new(false));
        let weak_view = cx.entity().downgrade();
        let list_view = weak_view.clone();

        let list_el = list(self.list_state.clone(), move |ix, window, cx| {
            let Some(view_entity) = list_view.upgrade() else {
                return div().into_any_element();
            };
            if has_header && ix == 0 {
                let (chips, wish_bar) = view_entity.update(cx, |this, cx| {
                    (
                        this.render_active_chips(region, cx),
                        is_wishlist.then(|| this.render_wishlist_sync_bar(cx)),
                    )
                });
                let partial = (!failed.is_empty()).then(|| {
                    status_banner_card(
                        "deals-partial",
                        IconName::TriangleAlert,
                        UiColors::of(cx).warning,
                        None,
                        t_args("manage.deals.partial", &[("stores", &failed.join(", "))]),
                        None,
                        cx,
                    )
                });
                return v_flex()
                    .w_full()
                    .gap_2p5()
                    .pb_3()
                    .children(wish_bar)
                    .children(chips)
                    .children(partial)
                    .into_any_element();
            }
            let body_ix = ix - header_slots;
            if has_more && body_ix == row_count {
                let more_btn = cap_btn(
                    "deals-more",
                    CapsuleBtnVariant::Outline,
                    None,
                    t_args("manage.deals.more", &[("count", &remaining.to_string())]),
                    move |_, w, cx| {
                        view_entity.update(cx, |this, cx| {
                            this.shown = this.shown.saturating_add(PAGE);
                            this.schedule_enrichment(w, cx);
                            cx.notify();
                        });
                    },
                );
                return h_flex()
                    .w_full()
                    .justify_center()
                    .pt_2()
                    .pb_3()
                    .child(more_btn)
                    .into_any_element();
            }
            let start = body_ix * stride;
            let end = (start + stride).min(products.len());
            let cards = products.get(start..end).unwrap_or(&[]).iter().map(|p| {
                let card_el =
                    view_entity.update(cx, |this, cx| this.render_deal_grid(p, region, window, cx));
                div().flex_1().min_w_0().child(card_el)
            });
            h_flex()
                .w_full()
                .gap_3()
                .pb_3()
                .items_stretch()
                .children(cards)
                .children((0..(stride - (end - start))).map(|_| div().flex_1().min_w_0()))
                .into_any_element()
        })
        .size_full();

        let resize_probe = canvas(
            move |bounds, window, cx| {
                if bounds.size.width != width_tracker.get() {
                    width_tracker.set(bounds.size.width);
                    if !scheduled.replace(true) {
                        let (view, scheduled) = (weak_view.clone(), scheduled.clone());
                        window.defer(cx, move |_, cx| {
                            scheduled.set(false);
                            let _ = view.update(cx, |_, cx| cx.notify());
                        });
                    }
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();

        div()
            .relative()
            .size_full()
            .min_h_0()
            .child(list_el)
            .child(resize_probe)
            .into_any_element()
    }

    fn render_command_bar(
        &self,
        counts: (usize, usize, usize),
        (search_loading, is_loading): (bool, bool),
        region: &'static DealsRegion,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_deal_tab = self.scope_tab.is_deal_tab();
        let c = UiColors::of(cx);
        let search_icon = Icon::new(IconName::Search)
            .xsmall()
            .text_color(c.muted)
            .into_any_element();
        let search_box = h_flex()
            .w(rems(13.0))
            .gap_1p5()
            .items_center()
            .child(capsule_input(
                &self.search,
                Some(search_icon),
                true,
                true,
                window,
                cx,
            ))
            .when(is_deal_tab && search_loading, |r| {
                r.child(Spinner::new().small())
            });
        let cache_for_reload = self.cache.clone();
        let mut reload_btn = cap_icon_btn(
            "deals-reload",
            Size::Medium,
            IconName::RefreshCw,
            t("manage.deals.reload"),
            move |_, _, cx| load(cache_for_reload.clone(), region, true, cx),
        );
        reload_btn.variant = CapsuleBtnVariant::Outline;
        reload_btn.disabled = is_loading;

        row_between()
            .gap_2()
            .flex_shrink_0()
            .flex_wrap()
            .pb_2p5()
            .border_b_1()
            .border_color(c.hairline)
            .child(self.render_scope_tabs(counts, cx))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .child(search_box)
                    .children(is_deal_tab.then(|| self.render_filters_popover(region, cx)))
                    .children(is_deal_tab.then(|| self.render_sort_popover(cx)))
                    .child(reload_btn),
            )
            .into_any_element()
    }

    fn render_tab_body(
        &mut self,
        free_games: &[FreeGame],
        bundles: &[DealBundle],
        region: &'static DealsRegion,
        global_active: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let q = self.search.read(cx).value().trim().to_lowercase();
        match self.scope_tab {
            DealsScopeTab::Free => {
                let items = filter_slice(free_games, &q, |g, q| {
                    g.title.to_lowercase().contains(q)
                        || g.store.display_name().to_lowercase().contains(q)
                });
                let cols = card_grid_columns(&self.grid_width, 18.5, 4, window).max(1);
                scroll_pane(
                    "deals-free-scroll",
                    render_free_grid(&items, cols, window, cx),
                )
            }
            DealsScopeTab::Bundles => {
                let items = filter_slice(bundles, &q, |b, q| {
                    b.title.to_lowercase().contains(q)
                        || b.store.to_lowercase().contains(q)
                        || b.games.iter().any(|g| g.to_lowercase().contains(q))
                });
                let cols = card_grid_columns(&self.grid_width, 22.0, 3, window).max(1);
                let grid = render_bundles_grid(
                    &items,
                    cols,
                    &self.expanded_bundles,
                    cx.entity().downgrade(),
                    cx,
                );
                scroll_pane("deals-bundles-scroll", grid)
            }
            _ => {
                let has_chips = self.filters.chip_count() > 0;
                if self.cached.visible_products.is_empty() {
                    let c = UiColors::of(cx);
                    let wishlist_bar = (self.scope_tab == DealsScopeTab::Wishlist)
                        .then(|| self.render_wishlist_sync_bar(cx));
                    let (icon, msg) = if self.scope_tab == DealsScopeTab::Wishlist {
                        (IconName::Star, t("manage.deals.wishlist.empty"))
                    } else if global_active {
                        (IconName::Tag, t("manage.deals.search_empty"))
                    } else if self.cached.empty_products {
                        (IconName::Tag, t("manage.deals.none"))
                    } else {
                        (IconName::Tag, t("manage.deals.no_match"))
                    };
                    let reset_btn = has_chips.then(|| {
                        tonal_pill_surface("deals-empty-reset", false, c.primary, cx)
                            .debug_selector(|| "deals-empty-reset".into())
                            .h(rems(1.9))
                            .child(Icon::new(IconName::RotateCcw).xsmall())
                            .child(t("manage.deals.clear_filters"))
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.clear_filters(w, cx);
                                this.show_all_stores(w, cx);
                            }))
                            .into_any_element()
                    });
                    scroll_pane(
                        "deals-empty-scroll",
                        v_flex()
                            .w_full()
                            .gap_3()
                            .children(wishlist_bar)
                            .children(self.render_active_chips(region, cx))
                            .child(empty_state_box(icon, msg, reset_btn, cx))
                            .into_any_element(),
                    )
                } else {
                    let cols = card_grid_columns(&self.grid_width, 12.0, 4, window);
                    self.render_deals_list(cols, region, has_chips, cx)
                }
            }
        }
    }
}

impl Render for DealsSection {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let language = irori_ui::i18n::language();
        if language != self.placeholder_language {
            self.placeholder_language = language;
            self.search.update(cx, |s, cx| {
                s.set_placeholder(t("manage.deals.search"), window, cx)
            });
            let setting = models(cx).settings.read(cx).app.deals_region.clone();
            self.refresh_region_select(&setting, true, window, cx);
        }

        let region = active_region(cx);
        let (state, search_state, wishlist_count) = {
            let cache = self.cache.read(cx);
            (
                cache.state.clone(),
                cache.search_state.clone(),
                cache.displayable_wishlist_counts.0,
            )
        };
        let c = UiColors::of(cx);
        let (free_games, bundles): (Arc<Vec<FreeGame>>, Arc<Vec<DealBundle>>) = match &state {
            DealsState::Loaded {
                free_games,
                bundles,
                ..
            } => (Arc::clone(free_games), Arc::clone(bundles)),
            _ => (Arc::default(), Arc::default()),
        };
        let standalone_header = (!self.embedded).then(|| {
            row_between()
                .gap_2()
                .flex_shrink_0()
                .child(div().text_base().font_bold().child(t("manage.deals.title")))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .children(self.render_hub_actions(window, cx)),
                )
        });

        let (global_active, search_loading, is_loading) = (
            self.is_global_search_active(cx),
            matches!(search_state, SearchState::Loading(_)),
            matches!(state, DealsState::Loading),
        );
        if self.cached.loaded && self.cached.shown != self.shown {
            self.rebuild_visible_products(cx);
        }

        let (pinned_toolbar, body): (Option<AnyElement>, AnyElement) =
            match (&state, self.cached.loaded) {
                (DealsState::Idle | DealsState::Loading, false) => (
                    None,
                    h_flex()
                        .gap_2()
                        .text_sm()
                        .text_color(c.muted)
                        .child(Spinner::new().small())
                        .child(t("manage.deals.loading"))
                        .into_any_element(),
                ),
                (DealsState::Failed(message), false) => (
                    None,
                    status_banner_card(
                        "deals-error",
                        IconName::CircleAlert,
                        c.danger,
                        Some(t("manage.deals.failed")),
                        message.clone(),
                        None,
                        cx,
                    ),
                ),
                (DealsState::Unavailable, false) => {
                    let retry = cap_btn_xs(
                        "deals-unavailable-retry",
                        CapsuleBtnVariant::Outline,
                        Some(IconName::RefreshCw),
                        t("manage.deals.reload"),
                        cx.listener(move |this, _, _, cx| {
                            load(this.cache.clone(), region, true, cx)
                        }),
                    )
                    .into_any_element();
                    (
                        None,
                        status_banner_card(
                            "deals-error",
                            IconName::WifiOff,
                            c.danger,
                            Some(t("manage.deals.failed")),
                            t("manage.deals.unavailable"),
                            Some(retry),
                            cx,
                        ),
                    )
                }
                (_, true) => (
                    Some(self.render_command_bar(
                        (free_games.len(), wishlist_count, bundles.len()),
                        (search_loading, is_loading),
                        region,
                        window,
                        cx,
                    )),
                    self.render_tab_body(&free_games, &bundles, region, global_active, window, cx),
                ),
                (_, false) => (None, div().into_any_element()),
            };

        v_flex()
            .size_full()
            .min_h_0()
            .gap_3()
            .track_focus(&self.focus_handle)
            .on_action(
                cx.listener(|this, _: &irori_ui::focus_zones::FocusSearch, window, cx| {
                    this.search.update(cx, |s, cx| s.focus(window, cx));
                }),
            )
            .image_cache(self.images.clone())
            .children(standalone_header)
            .children(pinned_toolbar)
            .child(div().flex_1().min_h_0().w_full().child(body))
    }
}
