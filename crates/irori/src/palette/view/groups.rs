//! Pure group/row helpers for `PaletteView`: live games, sub-level rows,
//! scope filters, and curated empty-scope groups.

use gpui_kit::App;
use gpui_kit::assets::IconName;
use irori_core::{GameId, GameInfo, StatusKind};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::super::commands::arg_cmd;
use super::super::entry::Entry;
use super::super::score::{EntryKind, GroupKind, ScopeFilter, ShownGroup};
use super::super::{PaletteTarget, kw};
use super::{Host, Level, Row};
use crate::strings::english;

fn push_group(groups: &mut Vec<ShownGroup>, kind: GroupKind, rows: Vec<Row>) {
    if !rows.is_empty() {
        groups.push(ShownGroup {
            #[cfg(test)]
            kind,
            heading: t(kind.heading_key()),
            rows,
        });
    }
}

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
    let live_row = |id: &GameId, label_key, kw_key, icon, target| {
        Row::command(
            arg_cmd(label_key, ("title", &title(id)), kw_key, icon)
                .kind(EntryKind::Live)
                .show_when_empty(true)
                .finish(),
            target,
        )
    };
    let mut rows = Vec::new();
    for (id, _) in live.iter().filter(|(_, k)| *k == StatusKind::Playing) {
        rows.push(live_row(
            id,
            "shell.palette.back_to_game",
            "shell.palette.back_to_game_keywords",
            IconName::AppWindow,
            PaletteTarget::BackToGame(id.clone()),
        ));
    }
    // A launch being prepared comes first: it is what the user waits on.
    for (id, _) in live.iter().filter(|(_, k)| *k == StatusKind::Launching) {
        rows.insert(
            0,
            live_row(
                id,
                "shell.palette.cancel_launch",
                "shell.palette.cancel_launch_keywords",
                IconName::X,
                PaletteTarget::CancelLaunch(id.clone()),
            ),
        );
    }
    rows
}

fn plain_row(key: &'static str, icon: IconName, target: PaletteTarget) -> Row {
    Row::command(
        Entry::new()
            .label(t(key))
            .english_label(english(key))
            .icon(icon)
            .finish(),
        target,
    )
}

/// The rows of non-game sub-levels (`Random`, `Picked`, `Language`).
pub(super) fn sublevel_rows(level: &Level, cx: &mut App) -> Vec<Row> {
    match level {
        Level::Random => {
            let mut rows: Vec<Row> = irori_library::random_pools(cx)
                .into_iter()
                .map(|(pool, label)| {
                    Row::command(
                        Entry::new()
                            .label(label)
                            .keywords(kw("shell.palette.random_keywords"))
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
            let titled = |key, icon, target| {
                Row::command(
                    Entry::new()
                        .label(t_args(key, &[("title", title)]))
                        .icon(icon)
                        .finish(),
                    target,
                )
            };
            match kind {
                Some(StatusKind::Playing) => rows.push(titled(
                    "shell.palette.back_to_game",
                    IconName::AppWindow,
                    PaletteTarget::BackToGame(id.clone()),
                )),
                Some(kind) if kind.is_busy() => {}
                _ if game.is_installed && !viewer_mode => rows.push(titled(
                    "shell.palette.play",
                    IconName::Play,
                    PaletteTarget::Play(id.clone()),
                )),
                _ => {}
            }
            rows.extend([
                titled(
                    "shell.palette.show_game",
                    IconName::Gamepad2,
                    PaletteTarget::Open(id.clone()),
                ),
                plain_row(
                    "shell.palette.pick_another",
                    IconName::Dices,
                    PaletteTarget::RandomFrom(pool.clone()),
                ),
                plain_row(
                    "shell.palette.pick_other_games",
                    IconName::ListFilter,
                    PaletteTarget::Random,
                ),
                back_row(),
            ]);
            rows.into_iter()
                .map(|row| Row {
                    about: Some(game.clone()),
                    ..row
                })
                .collect()
        }
        Level::Language => language_rows(cx),
        Level::Root | Level::Game(_) => Vec::new(),
    }
}

/// The rows of the language picker sub-level: all 19 shipped interface
/// languages searchable by native name or locale code, plus Back.
fn language_rows(cx: &App) -> Vec<Row> {
    let current = irori_ui::i18n::resolve_locale(&models(cx).settings.read(cx).app.ui_language);
    let mut rows: Vec<Row> = irori_ui::i18n::LANGUAGES
        .iter()
        .map(|lang| {
            let icon = if lang.code == current {
                IconName::Check
            } else {
                IconName::Globe
            };
            let entry = Entry::new()
                .label(lang.native_name)
                .keywords([lang.code, lang.native_name])
                .icon(icon)
                .finish();
            Row {
                detail: Some(lang.code.into()),
                ..Row::command(entry, PaletteTarget::SetLanguage(lang.code))
            }
        })
        .collect();
    rows.push(back_row());
    rows
}

/// The row back to the palette's first level.
fn back_row() -> Row {
    plain_row(
        "shell.palette.back",
        IconName::ArrowLeft,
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
    let copies = if irori_ui::models::viewer_mode(cx) {
        Vec::new()
    } else {
        irori_ui_dialogs::copies::labelled(&id, cx)
            .into_iter()
            .filter(|(copy, _)| copy.id() != id)
            .filter_map(|(copy, label)| {
                let busy = models(cx)
                    .statuses
                    .read(cx)
                    .kind(&copy.id())
                    .is_some_and(irori_core::StatusKind::is_busy);
                let action = irori_ui_dialogs::copies::copy_action(&copy, busy)?;
                Some(super::super::game::CopyRow {
                    id: copy.id(),
                    label: irori_ui_dialogs::copies::action_label(action, &label),
                    action,
                })
            })
            .collect()
    };
    let caps = super::super::game::row_caps(game, cx);
    let library = models(cx).library.read(cx);
    let pinned = library
        .user
        .is_game_pinned(&id, library.snapshot.copies_of(&id));
    super::super::game::GameFacts {
        kind,
        status: library.user.play_status(&id.key()),
        favourite: library.is_favourite(&id),
        pinned,
        hidden: library.is_hidden(&id),
        syncable,
        actions,
        caps,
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
    let take_matching = |pred: &dyn Fn(&Row) -> bool, limit: usize| -> Vec<Row> {
        commands
            .iter()
            .filter(|r| allowed(r) && pred(r))
            .take(limit)
            .cloned()
            .collect()
    };
    match scope {
        ScopeFilter::Settings => {
            push_group(
                &mut groups,
                GroupKind::Pages,
                take_matching(
                    &|r| is_settings_entry(r) && r.entry.kind == EntryKind::Page,
                    16,
                ),
            );
            push_group(
                &mut groups,
                GroupKind::Settings,
                take_matching(&|r| r.entry.kind == EntryKind::Setting, 20),
            );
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
            push_group(
                &mut groups,
                GroupKind::QuickActions,
                take_matching(
                    &|r| {
                        matches!(r.entry.kind, EntryKind::CurrentGame | EntryKind::Command)
                            && is_quick(r)
                    },
                    12,
                ),
            );
            let mut rest = take_matching(
                &|r| {
                    r.entry.kind == EntryKind::Command
                        && !is_quick(r)
                        && !matches!(r.target, PaletteTarget::Feedback(_))
                },
                usize::MAX,
            );
            rest.extend(take_matching(
                &|r| matches!(r.target, PaletteTarget::Feedback(_)),
                usize::MAX,
            ));
            rest.truncate(24);
            push_group(&mut groups, GroupKind::Commands, rest);
        }
        ScopeFilter::Categories => {
            push_group(
                &mut groups,
                GroupKind::Collections,
                take_matching(&|r| is_category_or_view(r) && !is_saved_view_row(r), 20),
            );
            push_group(
                &mut groups,
                GroupKind::SavedViews,
                take_matching(&is_saved_view_row, 15),
            );
        }
        ScopeFilter::All | ScopeFilter::PlayIntent => {}
    }
    groups
}
