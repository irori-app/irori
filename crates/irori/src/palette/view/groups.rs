//! Pure group/row helpers for `PaletteView`: live games, sub-level rows,
//! scope filters, and curated empty-scope groups.

use gpui_kit::App;
use gpui_kit::assets::IconName;
use irori_core::{GameId, GameInfo, StatusKind};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::super::PaletteTarget;
use super::super::entry::Entry;
use super::super::score::{EntryKind, GroupKind, ScopeFilter, ShownGroup};
use super::{Host, Level, Row};
use crate::strings::english;

/// The running and starting games, which the palette's first rows are about.
pub(super) fn live_games(cx: &App) -> Vec<(GameId, StatusKind)> {
    let b = irori_ui::backend(cx);
    let mut live: Vec<(GameId, StatusKind)> = models(cx)
        .statuses
        .read(cx)
        .all()
        .filter(|s| matches!(s.kind, StatusKind::Playing | StatusKind::Launching))
        .filter(|s| !b.concealed(&s.id))
        .map(|s| (s.id.clone(), s.kind))
        .collect();
    irori_core::util::sort_by_key(&mut live, |(id, _)| id.key());
    live
}

/// Rows for the games running (back to them) and starting (cancel).
pub(super) fn lead_rows(live: &[(GameId, StatusKind)], cx: &App) -> Vec<Row> {
    let b = irori_ui::backend(cx);
    let title = |id: &GameId| {
        b.game(id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| id.app_name.to_string())
    };
    let mut rows = Vec::new();
    for (id, _) in live.iter().filter(|(_, k)| *k == StatusKind::Playing) {
        rows.push(Row::command(
            Entry::new()
                .label(t_args(
                    "shell.palette.back_to_game",
                    &[("title", &title(id))],
                ))
                .keywords([
                    t("shell.palette.back_to_game_keywords"),
                    english("shell.palette.back_to_game_keywords").into(),
                ])
                .icon(IconName::AppWindow)
                .kind(EntryKind::Live)
                .show_when_empty(true)
                .finish(),
            PaletteTarget::BackToGame(id.clone()),
        ));
    }
    // A launch being prepared comes first: it is what the user waits on.
    for (id, _) in live.iter().filter(|(_, k)| *k == StatusKind::Launching) {
        rows.insert(
            0,
            Row::command(
                Entry::new()
                    .label(t_args(
                        "shell.palette.cancel_launch",
                        &[("title", &title(id))],
                    ))
                    .keywords([
                        t("shell.palette.cancel_launch_keywords"),
                        english("shell.palette.cancel_launch_keywords").into(),
                    ])
                    .icon(IconName::X)
                    .kind(EntryKind::Live)
                    .show_when_empty(true)
                    .finish(),
                PaletteTarget::CancelLaunch(id.clone()),
            ),
        );
    }
    rows
}

/// The rows of the random pick levels: the pools, or what to do with the
/// game picked.
pub(super) fn random_rows(level: &Level, cx: &mut App) -> Vec<Row> {
    match level {
        Level::Random => {
            let mut rows: Vec<Row> = irori_library::random_pools(cx)
                .into_iter()
                .map(|(pool, label)| {
                    Row::command(
                        Entry::new()
                            .label(label)
                            .keywords([
                                t("shell.palette.random_keywords"),
                                english("shell.palette.random_keywords").into(),
                            ])
                            .icon(IconName::Dices)
                            .finish(),
                        PaletteTarget::RandomFrom(pool),
                    )
                })
                .collect();
            rows.push(back_row());
            rows
        }
        Level::Picked(pool, id) => {
            let Some(game) = models(cx).library.read(cx).snapshot.get(id).cloned() else {
                return vec![back_row()];
            };
            let kind = models(cx).statuses.read(cx).kind(id);
            let title = game.title.as_str();
            let viewer_mode = irori_ui::models::viewer_mode(cx);
            let mut rows = Vec::new();
            match kind {
                Some(StatusKind::Playing) => rows.push(Row::command(
                    Entry::new()
                        .label(t_args("shell.palette.back_to_game", &[("title", title)]))
                        .icon(IconName::AppWindow)
                        .finish(),
                    PaletteTarget::BackToGame(id.clone()),
                )),
                Some(kind) if kind.is_busy() => {}
                _ if game.is_installed && !viewer_mode => rows.push(Row::command(
                    Entry::new()
                        .label(t_args("shell.palette.play", &[("title", title)]))
                        .icon(IconName::Play)
                        .finish(),
                    PaletteTarget::Play(id.clone()),
                )),
                _ => {}
            }
            rows.push(Row::command(
                Entry::new()
                    .label(t_args("shell.palette.show_game", &[("title", title)]))
                    .icon(IconName::Gamepad2)
                    .finish(),
                PaletteTarget::Open(id.clone()),
            ));
            rows.push(Row::command(
                Entry::new()
                    .label(t("shell.palette.pick_another"))
                    .english_label(english("shell.palette.pick_another"))
                    .icon(IconName::Dices)
                    .finish(),
                PaletteTarget::RandomFrom(pool.clone()),
            ));
            rows.push(Row::command(
                Entry::new()
                    .label(t("shell.palette.pick_other_games"))
                    .english_label(english("shell.palette.pick_other_games"))
                    .icon(IconName::ListFilter)
                    .finish(),
                PaletteTarget::Random,
            ));
            rows.push(back_row());
            rows.into_iter()
                .map(|row| Row {
                    about: Some(game.clone()),
                    ..row
                })
                .collect()
        }
        Level::Root | Level::Game(_) => Vec::new(),
    }
}

/// The row back to the palette's first level.
fn back_row() -> Row {
    Row::command(
        Entry::new()
            .label(t("shell.palette.back"))
            .english_label(english("shell.palette.back"))
            .icon(IconName::ArrowLeft)
            .finish(),
        PaletteTarget::Back,
    )
}

/// Whether `row` belongs to the `,` Settings scope (Settings sections, sub-tabs,
/// and individual settings, excluding main sidebar pages like Library).
pub(super) fn is_settings_entry(row: &Row) -> bool {
    row.entry.kind == EntryKind::Setting
        || matches!(
            row.target,
            PaletteTarget::Route(irori_ui::Route::Settings(_))
        )
}

/// Whether `row` belongs to the `#` collections / saved-views scope.
pub(super) fn is_category_or_view(row: &Row) -> bool {
    matches!(
        row.target,
        PaletteTarget::Category(_)
            | PaletteTarget::View(_)
            | PaletteTarget::SaveView
            | PaletteTarget::NewSmartCategory
            | PaletteTarget::ManageCategories
            | PaletteTarget::ManageViews
    )
}

/// Whether `row` belongs in the `Saved views` group (as opposed to `Collections`).
pub(super) fn is_saved_view_row(row: &Row) -> bool {
    matches!(
        row.target,
        PaletteTarget::View(_) | PaletteTarget::SaveView | PaletteTarget::ManageViews
    )
}

/// The facts the level of `game`'s actions is built from.
pub(super) fn game_facts(game: &GameInfo, cx: &mut App) -> super::super::game::GameFacts {
    let id = game.id();
    let actions = irori_ui::user_actions::list(&id, cx);
    let syncable = irori_game::offers_sync(game, cx);
    let kind = models(cx).statuses.read(cx).kind(&id);
    let viewer_mode = irori_ui::models::viewer_mode(cx);
    let copies = if viewer_mode {
        Vec::new()
    } else {
        irori_ui::copies::labelled(&id, cx)
            .into_iter()
            .filter(|(copy, _)| copy.id() != id)
            .filter_map(|(copy, label)| {
                let busy = models(cx)
                    .statuses
                    .read(cx)
                    .kind(&copy.id())
                    .is_some_and(irori_core::StatusKind::is_busy);
                let action = irori_ui::copies::copy_action(&copy, busy)?;
                Some(super::super::game::CopyRow {
                    id: copy.id(),
                    label: irori_ui::copies::action_label(action, &label),
                    action,
                })
            })
            .collect()
    };
    let library = models(cx).library.read(cx);
    super::super::game::GameFacts {
        kind,
        status: library.user.play_status(&id.key()),
        favourite: library.is_favourite(&id),
        hidden: library.is_hidden(&id),
        syncable,
        actions,
        copies,
    }
}

/// Curated view when the user typed only a scope prefix (`,`, `>`, `#`).
pub(super) fn scoped_empty_groups(
    host: Host,
    commands: &[Row],
    scope: ScopeFilter,
) -> Vec<ShownGroup> {
    let mut groups = Vec::new();
    let allowed = |r: &Row| host == Host::Dialog || r.entry.quick_launch;
    match scope {
        ScopeFilter::Settings => {
            let pages: Vec<Row> = commands
                .iter()
                .filter(|r| allowed(r) && is_settings_entry(r) && r.entry.kind == EntryKind::Page)
                .take(16)
                .cloned()
                .collect();
            if !pages.is_empty() {
                groups.push(ShownGroup {
                    #[cfg(test)]
                    kind: GroupKind::Pages,
                    heading: t(GroupKind::Pages.heading_key()),
                    rows: pages,
                });
            }
            let settings: Vec<Row> = commands
                .iter()
                .filter(|r| allowed(r) && r.entry.kind == EntryKind::Setting)
                .take(20)
                .cloned()
                .collect();
            if !settings.is_empty() {
                groups.push(ShownGroup {
                    #[cfg(test)]
                    kind: GroupKind::Settings,
                    heading: t(GroupKind::Settings.heading_key()),
                    rows: settings,
                });
            }
        }
        ScopeFilter::Commands => {
            let is_quick = |r: &Row| {
                r.entry.kind == EntryKind::CurrentGame
                    || r.entry.show_when_empty
                    || matches!(
                        r.target,
                        PaletteTarget::LibraryLook
                            | PaletteTarget::LibraryView(_)
                            | PaletteTarget::ToggleSidebar
                            | PaletteTarget::ToggleFullscreen
                    )
            };
            let quick: Vec<Row> = commands
                .iter()
                .filter(|r| {
                    allowed(r)
                        && matches!(r.entry.kind, EntryKind::CurrentGame | EntryKind::Command)
                        && is_quick(r)
                })
                .take(12)
                .cloned()
                .collect();
            if !quick.is_empty() {
                groups.push(ShownGroup {
                    #[cfg(test)]
                    kind: GroupKind::QuickActions,
                    heading: t(GroupKind::QuickActions.heading_key()),
                    rows: quick,
                });
            }
            let mut rest: Vec<Row> = commands
                .iter()
                .filter(|r| {
                    allowed(r)
                        && r.entry.kind == EntryKind::Command
                        && !is_quick(r)
                        && !matches!(r.target, PaletteTarget::Feedback(_))
                })
                .cloned()
                .collect();
            rest.extend(
                commands
                    .iter()
                    .filter(|r| allowed(r) && matches!(r.target, PaletteTarget::Feedback(_)))
                    .cloned(),
            );
            rest.truncate(24);
            if !rest.is_empty() {
                groups.push(ShownGroup {
                    #[cfg(test)]
                    kind: GroupKind::Commands,
                    heading: t(GroupKind::Commands.heading_key()),
                    rows: rest,
                });
            }
        }
        ScopeFilter::Categories => {
            let collections: Vec<Row> = commands
                .iter()
                .filter(|r| allowed(r) && is_category_or_view(r) && !is_saved_view_row(r))
                .take(20)
                .cloned()
                .collect();
            if !collections.is_empty() {
                groups.push(ShownGroup {
                    #[cfg(test)]
                    kind: GroupKind::Collections,
                    heading: t(GroupKind::Collections.heading_key()),
                    rows: collections,
                });
            }
            let views: Vec<Row> = commands
                .iter()
                .filter(|r| allowed(r) && is_saved_view_row(r))
                .take(15)
                .cloned()
                .collect();
            if !views.is_empty() {
                groups.push(ShownGroup {
                    #[cfg(test)]
                    kind: GroupKind::SavedViews,
                    heading: t(GroupKind::SavedViews.heading_key()),
                    rows: views,
                });
            }
        }
        ScopeFilter::All | ScopeFilter::PlayIntent => {}
    }
    groups
}
