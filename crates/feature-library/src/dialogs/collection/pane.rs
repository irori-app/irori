//! Shared, virtualised game selection for both collection editors.
use super::super::{
    centered_empty,
    collection_games::{
        GameRowActions, build_search_rows, build_unified_rows, render_game_row, row_sizes,
    },
    collection_look::{icon_capsule, tonal_panel},
    labeled_input, muted_xs, text,
};
use super::model::{CollectionPreview, GamesListCache, PreviewInput};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, Sizable as _, StyledExt as _, VirtualListScrollHandle, h_flex,
    input::{InputEvent, InputState},
    scroll::ScrollableElement as _,
    v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, ScrollStrategy, Styled as _, Subscription, Window, div, rems,
};
use irori_services::{
    SmartCategory,
    smart_categories::{IndexKey, count_matches, rule_matches},
};
use irori_ui::{
    backend,
    i18n::{t, t_args},
    models,
    style::{TEXT_CONTRAST, legible},
    theme::UiColors,
};
use std::{collections::BTreeSet, ops::Range, rc::Rc};
pub(crate) struct GamesPane {
    pub(crate) banner: super::banner::Banner,
    game_search: Entity<InputState>,
    pub(crate) included_games: BTreeSet<String>,
    pub(crate) excluded_games: BTreeSet<String>,
    preview: Option<CollectionPreview>,
    games_cache: Option<GamesListCache>,
    games_scroll: VirtualListScrollHandle,
    _subscription: Subscription,
}
impl GamesPane {
    pub(crate) fn new<T: GamesEditor>(
        base: &SmartCategory,
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> Self {
        let game_search = labeled_input(
            t("library.collection.game_search_placeholder"),
            None,
            window,
            cx,
        );
        let subscription = cx.subscribe_in(&game_search, window, |this, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.pane_mut()
                    .games_scroll
                    .scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            }
        });
        Self {
            banner: super::banner::Banner::new(base),
            game_search,
            included_games: base.included_games.clone(),
            excluded_games: base.excluded_games.clone(),
            games_scroll: VirtualListScrollHandle::new(),
            preview: None,
            games_cache: None,
            _subscription: subscription,
        }
    }
    pub(crate) fn ensure_preview(&mut self, draft: &SmartCategory, cx: &App) -> usize {
        let inputs = backend(cx).category_inputs();
        let lib = models(cx).library.read(cx);
        let key = IndexKey::new(&lib.snapshot, &lib.user, &inputs);
        let input = PreviewInput::from_draft(draft, key);
        if let Some(prev) = &self.preview
            && prev.input == input
        {
            return prev.count;
        }
        let today = chrono::Local::now().date_naive();
        let count = count_matches(
            draft,
            &lib.snapshot,
            &lib.user,
            &inputs,
            today,
            &chrono::Local,
        );
        let rule_matched = rule_matches(
            draft,
            &lib.snapshot,
            &lib.user,
            &inputs,
            today,
            &chrono::Local,
        );
        let unified = build_unified_rows(
            &lib.snapshot,
            &lib.user,
            &rule_matched,
            &self.included_games,
            &self.excluded_games,
        );
        use super::super::collection_games::GameRow;
        self.banner.refresh(
            unified.rows.iter().filter_map(|row| match row {
                GameRow::Manual { primary_key, .. } | GameRow::ByTag { primary_key, .. }
                    if !lib.user.hidden.contains(primary_key) =>
                {
                    super::banner::game_for_key(primary_key, lib)
                }
                _ => None,
            }),
            &lib.user,
        );
        self.preview = Some(CollectionPreview {
            input,
            count,
            rule_matched,
            unified,
        });
        count
    }

    fn sync_games_list(
        &mut self,
        draft: &SmartCategory,
        query_lower: &str,
        rem_size: Pixels,
        cx: &App,
    ) {
        self.ensure_preview(draft, cx);
        let Some(preview) = self.preview.as_ref() else {
            return;
        };
        if let Some(cache) = self.games_cache.as_ref()
            && cache.input == preview.input
            && cache.query_lower == query_lower
            && cache.rem_size == rem_size
        {
            return;
        }
        let rows = if query_lower.is_empty() {
            preview.unified.rows.clone()
        } else {
            let lib = models(cx).library.read(cx);
            build_search_rows(
                &lib.snapshot,
                query_lower,
                &preview.rule_matched,
                &self.included_games,
                &self.excluded_games,
            )
        };
        let sizes = row_sizes(&rows, rem_size);
        self.games_cache = Some(GamesListCache {
            input: preview.input.clone(),
            query_lower: query_lower.to_owned(),
            rem_size,
            rows,
            sizes,
        });
    }
}
pub(crate) trait GamesEditor: gpui_kit::Render + Sized + 'static {
    fn pane(&self) -> &GamesPane;
    fn pane_mut(&mut self) -> &mut GamesPane;
    fn add_manual_game(
        &mut self,
        primary_key: String,
        copy_keys: &[String],
        cx: &mut Context<Self>,
    ) {
        for key in copy_keys {
            self.pane_mut().excluded_games.remove(key);
        }
        self.pane_mut().included_games.insert(primary_key);
        cx.notify();
    }

    fn remove_manual_game(&mut self, copy_keys: &[String], cx: &mut Context<Self>) {
        if copy_keys.iter().fold(false, |acc, k| {
            acc | self.pane_mut().included_games.remove(k)
        }) {
            cx.notify();
        }
    }

    fn exclude_game(&mut self, primary_key: String, copy_keys: &[String], cx: &mut Context<Self>) {
        for key in copy_keys {
            self.pane_mut().included_games.remove(key);
        }
        self.pane_mut().excluded_games.insert(primary_key);
        cx.notify();
    }

    fn restore_excluded(&mut self, copy_keys: &[String], cx: &mut Context<Self>) {
        if copy_keys.iter().fold(false, |acc, k| {
            acc | self.pane_mut().excluded_games.remove(k)
        }) {
            cx.notify();
        }
    }

    fn render_games_rows(&self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(cache) = self.pane().games_cache.as_ref() else {
            return Vec::new();
        };
        let actions = GameRowActions {
            add_manual: Self::add_manual_game,
            remove_manual: Self::remove_manual_game,
            exclude: Self::exclude_game,
            restore: Self::restore_excluded,
        };
        range
            .filter_map(|ix| Some(render_game_row(ix, cache.rows.get(ix)?, actions, cx)))
            .collect()
    }

    fn render_games_column(
        &mut self,
        draft: &SmartCategory,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let query = text(&self.pane().game_search, cx);
        let query_lower = query.to_lowercase();
        self.pane_mut()
            .sync_games_list(draft, &query_lower, window.rem_size(), cx);

        let active_count = self
            .pane()
            .preview
            .as_ref()
            .map_or(0, |p| p.unified.active_count);
        let sizes = self
            .pane()
            .games_cache
            .as_ref()
            .map_or_else(|| Rc::new(Vec::new()), |c| c.sizes.clone());
        let is_empty = sizes.is_empty();
        let c = UiColors::of(cx);
        let active_fg = legible(c.primary, &[c.bg], TEXT_CONTRAST, cx);

        let body: AnyElement = if is_empty {
            if !query_lower.is_empty() {
                div()
                    .debug_selector(|| "collection-games-no-match".into())
                    .w_full()
                    .py_6()
                    .px_3()
                    .flex()
                    .justify_center()
                    .child(muted_xs(
                        t_args("library.collection.no_games_match", &[("query", &query)]),
                        cx,
                    ))
                    .into_any_element()
            } else {
                centered_empty(
                    IconName::LibraryBig,
                    t("library.collection.games_empty"),
                    None,
                    cx,
                )
                .debug_selector(|| "collection-games-empty".into())
                .size_full()
                .px_4()
                .into_any_element()
            }
        } else {
            div()
                .size_full()
                .p_2()
                .pr_3()
                .child(
                    v_virtual_list(
                        cx.entity(),
                        "collection-games-virtual-list",
                        sizes,
                        |this, range, _, cx| this.render_games_rows(range, cx),
                    )
                    .track_scroll(&self.pane().games_scroll)
                    .size_full(),
                )
                .into_any_element()
        };

        v_flex()
            .flex_1()
            .min_w_0()
            .gap_1p5()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .min_h(rems(1.65))
                    .child(
                        Icon::new(IconName::LibraryBig)
                            .xsmall()
                            .text_color(active_fg),
                    )
                    .child(
                        div()
                            .text_sm()
                            .child(t("library.collection.games_heading"))
                            .font_semibold()
                            .debug_selector(|| "collection-games-heading".into()),
                    )
                    .when(active_count > 0, |el| {
                        el.child(
                            div()
                                .debug_selector(|| "collection-games-count".into())
                                .text_xs()
                                .font_medium()
                                .text_color(active_fg)
                                .child(active_count.to_string()),
                        )
                    }),
            )
            .child(
                div()
                    .w_full()
                    .min_h(rems(2.))
                    .debug_selector(|| "collection-game-search".into())
                    .child(icon_capsule(
                        &self.pane().game_search,
                        IconName::Search,
                        true,
                        true,
                        window,
                        cx,
                    )),
            )
            .child(
                tonal_panel(0.24, cx)
                    .debug_selector(|| "collection-games-viewport".into())
                    .overflow_hidden()
                    .child(
                        div()
                            .id("collection-games-picker")
                            .debug_selector(|| "collection-games-picker".into())
                            .relative()
                            .w_full()
                            .h(rems(
                                if irori_ui::style::visible_size(window).height
                                    < window.rem_size() * 44.
                                {
                                    10.5
                                } else {
                                    15.5
                                },
                            ))
                            .child(body)
                            .when(!is_empty, |el| {
                                el.vertical_scrollbar(&self.pane().games_scroll)
                            }),
                    ),
            )
            .into_any_element()
    }
}
