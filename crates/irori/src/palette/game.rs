//! The command palette's rows for one game: for the game whose page is
//! open, its play status, the user's own actions, troubleshooting, Steam
//! Play, playing a ROM as a PC game, ReShade and RenoDX, Steam shortcuts and
//! save backups; and for any game, the level → opens, which adds playing,
//! stopping, going back to it, its page, its store page, favourite, its
//! links and Steam link, hiding and its folder.

use super::PaletteTarget;
use super::entry::Entry;
use super::score::EntryKind;
use crate::strings::english;
use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use irori_core::{GameInfo, Runner, StatusKind, UserAction};
use irori_services::PlayStatus;
use irori_ui::i18n::{t, t_args};

/// The rows for `game`, whose play status is `current` and whose own
/// actions are `actions` (with their place), in the order the palette lists
/// them.
pub(super) fn rows(
    game: &GameInfo,
    current: Option<PlayStatus>,
    actions: &[(usize, UserAction)],
) -> Vec<(Entry, PaletteTarget)> {
    let mut rows = Vec::new();
    let mut push = |item: Entry, target: PaletteTarget| {
        rows.push((item.kind(EntryKind::CurrentGame).finish(), target));
    };
    push(
        Entry::new()
            .label(t_args(
                "shell.palette.game_settings",
                &[("title", &game.title)],
            ))
            .keywords([
                t("shell.palette.game_settings_keywords"),
                english("shell.palette.game_settings_keywords").into(),
            ])
            .icon(IconName::Settings)
            .show_when_empty(true),
        PaletteTarget::OpenGameSettings(game.id()),
    );
    if game.is_installed {
        for (index, action) in actions {
            push(
                Entry::new()
                    .label(t_args(
                        "shell.palette.user_action",
                        &[("action", &action.label()), ("title", &game.title)],
                    ))
                    .keywords([
                        t("shell.palette.user_action_keywords"),
                        english("shell.palette.user_action_keywords").into(),
                    ])
                    .icon(irori_ui::user_actions::icon(action)),
                PaletteTarget::UserAction(game.id(), *index),
            );
        }
        push(
            Entry::new()
                .label(t_args(
                    "shell.palette.edit_actions",
                    &[("title", &game.title)],
                ))
                .keywords([
                    t("shell.palette.user_action_keywords"),
                    english("shell.palette.user_action_keywords").into(),
                ])
                .icon(IconName::Pencil),
            PaletteTarget::EditActions(game.id()),
        );
    }
    let keywords = [
        irori_ui::play_status::title(),
        SharedString::new_static("play status"),
    ];
    for status in PlayStatus::ALL.into_iter().filter(|s| current != Some(*s)) {
        let label = t_args(
            "shell.palette.play_status",
            &[
                ("title", &game.title),
                ("status", &irori_ui::play_status::label(status)),
            ],
        );
        push(
            Entry::new()
                .label(label)
                .keywords(keywords.clone())
                .icon(irori_ui::play_status::icon(status)),
            PaletteTarget::PlayStatus(game.id(), Some(status)),
        );
    }
    if current.is_some() {
        push(
            Entry::new()
                .label(t_args(
                    "shell.palette.clear_play_status",
                    &[("title", &game.title)],
                ))
                .keywords(keywords)
                .icon(IconName::X),
            PaletteTarget::PlayStatus(game.id(), None),
        );
    }
    if game.is_installed && game.runner().manages_installs() {
        push(
            Entry::new()
                .label(t_args(
                    "shell.palette.troubleshoot",
                    &[("title", &game.title)],
                ))
                .keywords([
                    t("shell.palette.troubleshoot_keywords"),
                    english("shell.palette.troubleshoot_keywords").into(),
                ])
                .icon(IconName::Stethoscope),
            PaletteTarget::Troubleshoot(game.id()),
        );
    }
    if irori_game::ops::offers_steam_play(&game.id()) {
        push(
            Entry::new()
                .label(t_args(
                    "shell.palette.steam_play",
                    &[("title", &game.title)],
                ))
                .keywords([
                    t("shell.palette.steam_play_keywords"),
                    english("shell.palette.steam_play_keywords").into(),
                ])
                .icon(IconName::Wine),
            PaletteTarget::SteamPlay(game.id()),
        );
    }
    if game.runner() == Runner::Emulation {
        push(
            Entry::new()
                .label(t_args(
                    "shell.palette.play_as_pc_game",
                    &[("title", &game.title)],
                ))
                .keywords([
                    t("shell.palette.play_as_pc_game_keywords"),
                    english("shell.palette.play_as_pc_game_keywords").into(),
                ])
                .icon(IconName::Monitor),
            PaletteTarget::PlayAsPcGame(game.id()),
        );
    }
    if irori_services::supports_reshade(game) {
        push(
            Entry::new()
                .label(t_args(
                    "shell.palette.graphics_mods",
                    &[("title", &game.title)],
                ))
                .keywords([
                    t("shell.palette.graphics_mods_keywords"),
                    english("shell.palette.graphics_mods_keywords").into(),
                ])
                .icon(IconName::Sparkles),
            PaletteTarget::GraphicsMods(game.id()),
        );
        push(
            Entry::new()
                .label(t_args(
                    "shell.palette.optiscaler",
                    &[("title", &game.title)],
                ))
                .keywords([
                    t("shell.palette.optiscaler_keywords"),
                    english("shell.palette.optiscaler_keywords").into(),
                ])
                .icon(IconName::Scaling),
            PaletteTarget::Optiscaler(game.id()),
        );
    }
    if game.runner() != Runner::Steam && (game.is_installed || game.installable) {
        let keywords = [
            t("shell.palette.steam_shortcut_keywords"),
            english("shell.palette.steam_shortcut_keywords").into(),
        ];
        push(
            Entry::new()
                .label(t_args(
                    "shell.palette.add_to_steam",
                    &[("title", &game.title)],
                ))
                .keywords(keywords.clone())
                .icon(IconName::Gamepad2),
            PaletteTarget::AddToSteam(game.id()),
        );
        push(
            Entry::new()
                .label(t_args(
                    "shell.palette.remove_from_steam",
                    &[("title", &game.title)],
                ))
                .keywords(keywords)
                .icon(IconName::CircleMinus),
            PaletteTarget::RemoveFromSteam(game.id()),
        );
    }
    if irori_ui::save_backups::offers_backups(game) {
        let keywords = [SharedString::new_static("Ludusavi")];
        push(
            Entry::new()
                .label(t_args(
                    "shell.palette.back_up_saves",
                    &[("title", &game.title)],
                ))
                .keywords(keywords.clone())
                .icon(IconName::DatabaseBackup),
            PaletteTarget::BackUpSaves(game.id()),
        );
        push(
            Entry::new()
                .label(t_args(
                    "shell.palette.save_backups",
                    &[("title", &game.title)],
                ))
                .keywords(keywords)
                .icon(IconName::ArchiveRestore),
            PaletteTarget::SaveBackups(game.id()),
        );
    }
    rows
}

/// What the palette knows about a game when it lists the game's actions.
#[derive(Debug, Clone, Default)]
pub(super) struct GameFacts {
    /// Running, starting, installing…
    pub(super) kind: Option<StatusKind>,
    pub(super) status: Option<PlayStatus>,
    pub(super) favourite: bool,
    pub(super) hidden: bool,
    /// Its store keeps cloud saves Irori syncs.
    pub(super) syncable: bool,
    pub(super) actions: Vec<(usize, UserAction)>,
    /// Its entry's other copies that can be played or installed, each with
    /// its label ("Play with Steam").
    pub(super) copies: Vec<CopyRow>,
}

/// Another copy of the game's entry, played or installed from the palette.
#[derive(Debug, Clone)]
pub(super) struct CopyRow {
    pub(super) id: irori_core::GameId,
    pub(super) label: SharedString,
    pub(super) action: irori_ui::copies::CopyAction,
}

/// Every action of `game`, as the level → opens lists them: what it is
/// doing decides the first row (back to it while it runs, cancel while it
/// starts, else play), then its page and store page, favourite, the rows
/// [`rows`] gives, its folder and hiding, and Stop last, out of the way of
/// Enter.
pub(super) fn level_rows(game: &GameInfo, facts: &GameFacts) -> Vec<(Entry, PaletteTarget)> {
    let id = game.id();
    let title = game.title.as_str();
    let mut out = Vec::new();
    let mut push = |item: Entry, target: PaletteTarget| out.push((item, target));
    let playing = facts.kind == Some(StatusKind::Playing);
    match facts.kind {
        Some(StatusKind::Playing) => push(
            Entry::new()
                .label(t_args("shell.palette.back_to_game", &[("title", title)]))
                .keywords([t("shell.palette.back_to_game_keywords")])
                .icon(IconName::AppWindow),
            PaletteTarget::BackToGame(id.clone()),
        ),
        Some(StatusKind::Launching) => push(
            Entry::new()
                .label(t_args("shell.palette.cancel_launch", &[("title", title)]))
                .keywords([t("shell.palette.cancel_launch_keywords")])
                .icon(IconName::X),
            PaletteTarget::CancelLaunch(id.clone()),
        ),
        Some(kind) if kind.is_busy() => {}
        _ if game.is_installed => push(
            Entry::new()
                .label(t_args("shell.palette.play", &[("title", title)]))
                .icon(IconName::Play),
            PaletteTarget::Play(id.clone()),
        ),
        _ => {}
    }
    for copy in &facts.copies {
        let (icon, target) = match copy.action {
            irori_ui::copies::CopyAction::Play => {
                (IconName::Play, PaletteTarget::Play(copy.id.clone()))
            }
            irori_ui::copies::CopyAction::Install => (
                IconName::Download,
                PaletteTarget::InstallCopy(copy.id.clone()),
            ),
        };
        push(Entry::new().label(copy.label.clone()).icon(icon), target);
    }
    push(
        Entry::new()
            .label(t_args("shell.palette.show_game", &[("title", title)]))
            .icon(IconName::Gamepad2),
        PaletteTarget::Open(id.clone()),
    );
    if let Some(url) = game.store_url.clone().filter(|u| !u.is_empty()) {
        push(
            Entry::new()
                .label(t_args(
                    "shell.palette.store_page",
                    &[("store", game.runner().store_name())],
                ))
                .icon(IconName::Store),
            PaletteTarget::StorePage(game.runner(), url),
        );
    }
    push(
        Entry::new()
            .label(t(if facts.favourite {
                "shell.palette.remove_favourite"
            } else {
                "shell.palette.add_favourite"
            }))
            .icon(IconName::Star),
        PaletteTarget::Favourite(id.clone(), !facts.favourite),
    );
    for (item, target) in rows(game, facts.status, &facts.actions) {
        push(item, target);
    }
    push(
        Entry::new()
            .label(t_args("shell.palette.game_links", &[("title", title)]))
            .keywords([t("shell.palette.game_links_keywords")])
            .icon(IconName::ExternalLink),
        PaletteTarget::GameLinks(id.clone()),
    );
    push(
        Entry::new()
            .label(t_args("shell.palette.edit_metadata", &[("title", title)]))
            .keywords([t("shell.palette.edit_metadata_keywords")])
            .icon(IconName::Tags),
        PaletteTarget::EditMetadata(id.clone()),
    );
    push(
        Entry::new()
            .label(t_args("shell.palette.edit_playtime", &[("title", title)]))
            .keywords([t("shell.palette.edit_playtime_keywords")])
            .icon(IconName::Timer),
        PaletteTarget::EditPlaytime(id.clone()),
    );
    push(
        Entry::new()
            .label(t("shell.palette.detail_rows"))
            .english_label(english("shell.palette.detail_rows"))
            .keywords([
                t("shell.palette.detail_rows_keywords"),
                english("shell.palette.detail_rows_keywords").into(),
            ])
            .icon(IconName::Settings2)
            .window_only(),
        PaletteTarget::DetailRows,
    );
    if !matches!(game.runner(), Runner::Steam | Runner::Emulation) {
        push(
            Entry::new()
                .label(t_args("shell.palette.steam_link", &[("title", title)]))
                .keywords([t("shell.palette.steam_link_keywords")])
                .icon(IconName::Link),
            PaletteTarget::SteamLink(id.clone()),
        );
    }
    if facts.syncable {
        push(
            Entry::new()
                .label(t_args("shell.palette.sync_saves", &[("title", title)]))
                .keywords([t("shell.palette.sync_saves_keywords")])
                .icon(IconName::RefreshCw),
            PaletteTarget::SyncSaves(id.clone()),
        );
    }
    if game.is_installed && game.install_path().is_some() {
        push(
            Entry::new()
                .label(t("shell.palette.open_folder"))
                .icon(IconName::FolderOpen),
            PaletteTarget::OpenFolder(id.clone()),
        );
    }
    push(
        Entry::new()
            .label(t_args("shell.palette.captures_folder", &[("title", title)]))
            .keywords([t("shell.palette.captures_folder_keywords")])
            .icon(IconName::Images),
        PaletteTarget::CapturesFolder(id.clone()),
    );
    push(
        Entry::new()
            .label(t(if facts.hidden {
                "shell.palette.unhide_game"
            } else {
                "shell.palette.hide_game"
            }))
            .icon(if facts.hidden {
                IconName::Eye
            } else {
                IconName::EyeOff
            }),
        PaletteTarget::Hide(id.clone(), !facts.hidden),
    );
    if playing {
        push(
            Entry::new()
                .label(t_args("shell.palette.stop_game", &[("title", title)]))
                .icon(IconName::Square),
            PaletteTarget::Stop(id.clone()),
        );
    }
    push(
        Entry::new()
            .label(t("shell.palette.back"))
            .icon(IconName::ArrowLeft),
        PaletteTarget::Back,
    );
    out
}
