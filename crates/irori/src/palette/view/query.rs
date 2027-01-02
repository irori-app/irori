//! Query matching, empty-state group curation, and bucketed relevance ranking
//! for [`PaletteView`].

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::{App, Context};
use irori_core::GameInfo;
use irori_services::search::Query;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::groups::{
    game_facts, is_category_or_view, is_saved_view_row, is_settings_entry, lead_rows, push_group,
    random_rows, scoped_empty_groups,
};
use super::{Host, Level, PaletteView, Row, play_or_resume_target};
use crate::palette::PaletteTarget;
use crate::palette::entry::Entry;
use crate::palette::score::{
    EntryKind, GroupKind, ScopeFilter, ScoredGroup, ShownGroup, parse_input, rank_groups,
};
use crate::palette::search::{MAX_GAMES, rank_games_scored};

/// Canonical group ordering for scored search buckets.
const SCORED_KINDS: [GroupKind; 8] = [
    GroupKind::Live,
    GroupKind::CurrentGame,
    GroupKind::Pages,
    GroupKind::Settings,
    GroupKind::Games,
    GroupKind::Collections,
    GroupKind::SavedViews,
    GroupKind::Commands,
];

fn bucket_index(kind: GroupKind) -> usize {
    SCORED_KINDS.iter().position(|&k| k == kind).unwrap_or(7)
}

fn filter_empty(commands: &[Row], kind: EntryKind, quick_only: bool) -> Vec<Row> {
    commands
        .iter()
        .filter(|r| {
            r.entry.kind == kind && r.entry.show_when_empty && (!quick_only || r.entry.quick_launch)
        })
        .cloned()
        .collect()
}

impl PaletteView {
    /// Games matched and scored by `SearchIndex`.
    fn scored_games(&mut self, query: &str, cx: &App) -> Vec<(i64, Arc<GameInfo>)> {
        let library = models(cx).library.read(cx);
        self.revision = library.snapshot.revision;
        let (user, locked) = (&library.user, library.snapshot.hidden_locked);
        // Hidden games behind the PIN aren't found here either.
        let keep = |g: &GameInfo| !(locked && user.hidden.contains(&g.id().key()));
        rank_games_scored(
            &library.snapshot.games,
            &library.snapshot.search(),
            query,
            keep,
            MAX_GAMES,
        )
    }

    /// Curated empty-query home groups, tailored to `Host::Dialog` vs
    /// `Host::Window` (Quick Launcher).
    fn empty_groups(&mut self, cx: &App) -> Vec<ShownGroup> {
        let mut groups = Vec::new();
        let mut live = lead_rows(&self.live, cx);
        live.extend(filter_empty(&self.commands, EntryKind::Live, false));
        push_group(&mut groups, GroupKind::Live, live);

        let recent = self.recent_game_rows(cx);
        match self.host {
            Host::Dialog => {
                push_group(
                    &mut groups,
                    GroupKind::CurrentGame,
                    filter_empty(&self.commands, EntryKind::CurrentGame, false),
                );
                push_group(&mut groups, GroupKind::Recent, recent);
                push_group(
                    &mut groups,
                    GroupKind::Pages,
                    filter_empty(&self.commands, EntryKind::Page, false),
                );
                push_group(
                    &mut groups,
                    GroupKind::QuickActions,
                    filter_empty(&self.commands, EntryKind::Command, false),
                );
            }
            Host::Window => {
                push_group(&mut groups, GroupKind::Recent, recent);
                push_group(
                    &mut groups,
                    GroupKind::Pages,
                    filter_empty(&self.commands, EntryKind::Page, true),
                );
            }
        }
        groups
    }

    /// Find the grouped rows for the query again. The list highlights its first
    /// row after a change, so the preview follows it.
    pub(super) fn rebuild(&mut self, cx: &mut Context<Self>) {
        let raw_query = self.query.trim().to_owned();
        if let Level::Game(id) = self.level.clone() {
            let game = models(cx).library.read(cx).snapshot.get(&id).cloned();
            let Some(game) = game else {
                // The game left the library meanwhile.
                self.level = Level::Root;
                return self.rebuild(cx);
            };
            let viewer_mode = irori_ui::models::viewer_mode(cx);
            let facts = game_facts(&game, cx);
            let rows: Vec<Row> = crate::palette::game::level_rows(&game, &facts)
                .into_iter()
                .filter(|(_, target)| {
                    !viewer_mode || crate::palette::viewer::allowed_in_viewer_mode(target)
                })
                .filter(|(entry, _)| entry.matches_text(&raw_query))
                .map(|(entry, target)| Row {
                    about: Some(game.clone()),
                    ..Row::command(entry, target)
                })
                .collect();
            return self.show_flat(rows, cx);
        }
        if matches!(self.level, Level::Random | Level::Picked(..)) {
            let rows = random_rows(&self.level, cx)
                .into_iter()
                .filter(|r| r.entry.matches_text(&raw_query))
                .collect();
            return self.show_flat(rows, cx);
        }

        #[cfg(feature = "feature-extensions")]
        self.ext_search
            .update_query(&raw_query, cx, |this, key, items, cx| {
                if this.ext_search.apply_results(key, items) {
                    this.rebuild(cx);
                }
            });
        let parsed = parse_input(&raw_query);
        if parsed.text.is_empty() {
            let groups = if parsed.scope == ScopeFilter::All {
                self.empty_groups(cx)
            } else {
                scoped_empty_groups(self.host, &self.commands, parsed.scope)
            };
            return self.show_groups(groups, cx);
        }

        let Some(query) = Query::new(parsed.text) else {
            return self.show_groups(Vec::new(), cx);
        };
        let full_query = Query::new(parsed.full);

        let include_games = matches!(parsed.scope, ScopeFilter::All | ScopeFilter::PlayIntent);
        let scored_games = if include_games {
            self.scored_games(parsed.text, cx)
        } else {
            Vec::new()
        };

        let mut buckets: [Vec<(i64, Row)>; 8] = Default::default();
        let viewer_mode = irori_ui::models::viewer_mode(cx);

        // Explicit `play <game>` / `jogar <game>` puts direct Play rows first.
        if parsed.scope == ScopeFilter::PlayIntent && !viewer_mode {
            let statuses = models(cx).statuses.read(cx);
            for (score, g) in scored_games.iter().filter(|(_, g)| g.is_installed).take(4) {
                let kind = statuses.kind(&g.id());
                let target = play_or_resume_target(g, kind);
                let (label, icon) = match &target {
                    PaletteTarget::BackToGame(_) => (
                        t_args("shell.palette.back_to_game", &[("title", &g.title)]),
                        IconName::AppWindow,
                    ),
                    PaletteTarget::CancelLaunch(_) => (
                        t_args("shell.palette.cancel_launch", &[("title", &g.title)]),
                        IconName::X,
                    ),
                    _ => (
                        t_args("shell.palette.play", &[("title", &g.title)]),
                        IconName::Play,
                    ),
                };
                buckets[bucket_index(GroupKind::Live)].push((
                    score + 1000,
                    Row {
                        about: Some(g.clone()),
                        ..Row::command(
                            Entry::new()
                                .label(label)
                                .icon(icon)
                                .kind(EntryKind::Live)
                                .finish(),
                            target,
                        )
                    },
                ));
            }
        }

        // Running/launching lead rows match either directly or via their game.
        if parsed.scope == ScopeFilter::All {
            for row in lead_rows(&self.live, cx) {
                let matched_game = match &row.target {
                    PaletteTarget::BackToGame(id) | PaletteTarget::CancelLaunch(id) => scored_games
                        .iter()
                        .find(|(_, g)| g.id() == *id)
                        .map(|(s, _)| *s),
                    _ => None,
                };
                if let Some(score) = row.entry.score(&query).or(matched_game) {
                    buckets[bucket_index(GroupKind::Live)].push((score, row));
                }
            }
        }

        {
            let statuses = models(cx).statuses.read(cx);
            for (score, g) in &scored_games {
                let kind = statuses.kind(&g.id());
                buckets[bucket_index(GroupKind::Games)]
                    .push((*score, self.make_game_row(g.clone(), kind, viewer_mode)));
            }
        }

        self.score_commands(
            parsed.scope,
            #[cfg(feature = "feature-extensions")]
            parsed.text,
            &query,
            full_query.as_ref(),
            #[cfg(feature = "feature-extensions")]
            viewer_mode,
            &mut buckets,
        );

        let scored: Vec<ScoredGroup> = SCORED_KINDS
            .into_iter()
            .zip(buckets)
            .map(|(kind, rows)| ScoredGroup {
                kind,
                heading: t(kind.heading_key()),
                rows,
            })
            .collect();
        let mut groups = rank_groups(self.host, scored);
        #[cfg(feature = "feature-extensions")]
        if let Some((h, items)) = self.ext_search.results(&raw_query) {
            groups.insert(0, super::groups::ext_search_group(h, items));
        }
        self.show_groups(groups, cx);
    }

    fn score_commands(
        &self,
        scope: ScopeFilter,
        #[cfg(feature = "feature-extensions")] text: &str,
        query: &Query,
        full_query: Option<&Query>,
        #[cfg(feature = "feature-extensions")] viewer_mode: bool,
        buckets: &mut [Vec<(i64, Row)>; 8],
    ) {
        // For `PlayIntent`, score commands against the full string so queries
        // like `"play status"` still match `"Group the library by play status"`.
        let cmd_query = if scope == ScopeFilter::PlayIntent {
            full_query.unwrap_or(query)
        } else {
            query
        };

        #[cfg(feature = "feature-extensions")]
        let mut search_rows = 0;
        for row in &self.commands {
            if self.host == Host::Window && !row.entry.quick_launch {
                continue;
            }
            let in_scope = match scope {
                ScopeFilter::All | ScopeFilter::PlayIntent => true,
                ScopeFilter::Settings => is_settings_entry(row),
                ScopeFilter::Commands => {
                    matches!(row.entry.kind, EntryKind::Command | EntryKind::CurrentGame)
                }
                ScopeFilter::Categories => is_category_or_view(row),
            };
            if !in_scope {
                continue;
            }
            #[cfg(feature = "feature-extensions")]
            if !viewer_mode
                && search_rows < 6
                && matches!(scope, ScopeFilter::All | ScopeFilter::Commands)
                && let PaletteTarget::ExtensionCommand(cmd) = &row.target
                && let Some(search) = cmd.for_query(text)
            {
                let entry = Entry::new()
                    .label(search.label.clone())
                    .icon(IconName::Search)
                    .window_only()
                    .finish();
                buckets[bucket_index(GroupKind::Commands)].push((
                    900,
                    Row::command(entry, PaletteTarget::ExtensionCommand(search)),
                ));
                search_rows += 1;
                continue;
            }
            let Some(score) = row.entry.score(cmd_query) else {
                continue;
            };
            let target_kind = if scope == ScopeFilter::Categories {
                if is_saved_view_row(row) {
                    GroupKind::SavedViews
                } else {
                    GroupKind::Collections
                }
            } else {
                GroupKind::from_entry_kind(row.entry.kind)
            };
            buckets[bucket_index(target_kind)].push((score, row.clone()));
        }
    }
}
