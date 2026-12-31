//! The command palette's rows for one game: for the game whose page is
//! open, its play status, the user's own actions, troubleshooting, Steam
//! Play, playing a ROM as a PC game, ReShade and RenoDX, Steam shortcuts and
//! save backups; and for any game, the level → opens, which adds playing,
//! stopping, going back to it, its page, its store page, favourite, its
//! links and Steam link, hiding and its folder.

use gpui_kit::assets::IconName;
use gpui_kit::{App, SharedString};
use irori_core::{GameInfo, HostPlatform, InstallPlatform, Runner, StatusKind};
use irori_services::PlayStatus;
use irori_settings_schema::UserAction;
use irori_ui::i18n::{t, t_args};

/// Host and feature-gated capabilities of one game for palette action rows.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct GameRowCaps {
    pub(super) mods_sheet: bool,
    pub(super) mod_store: bool,
    pub(super) wine_prefix: bool,
    pub(super) prefix_backups: bool,
}

/// Compute which optional game-level commands apply to `game` right now.
pub(super) fn row_caps(game: &GameInfo, cx: &App) -> GameRowCaps {
    #[cfg(feature = "services-mods")]
    let supports_mods = irori_services_mods::supports_mods(game);
    #[cfg(not(feature = "services-mods"))]
    let supports_mods = false;

    let host = HostPlatform::current();
    let uses_wine = game.is_installed
        && game.runner().manages_installs()
        && game.runner() != Runner::Emulation
        && host.needs_wine(
            game.installed_platform()
                .unwrap_or(InstallPlatform::Windows),
        );
    let linux_steam = game.is_installed
        && cfg!(target_os = "linux")
        && game.runner() == Runner::Steam
        && game.installed_platform() != Some(InstallPlatform::Linux);
    GameRowCaps {
        mods_sheet: supports_mods && irori_ui::hooks::mod_hooks(cx).sheet.is_some(),
        mod_store: supports_mods && irori_manage::stores_tabs_available(cx).mods,
        wine_prefix: uses_wine,
        prefix_backups: uses_wine || linux_steam,
    }
}

use super::PaletteTarget;
use super::commands::{arg_cmd, cmd};
use super::entry::Entry;
use super::kw;
use super::score::EntryKind;

/// Build an entry whose localized label formats `("title", title)` and carries
/// optional keywords.
fn title_entry(
    title: &str,
    label_key: &'static str,
    kw_key: Option<&'static str>,
    icon: IconName,
) -> Entry {
    let entry = Entry::new()
        .label(t_args(label_key, &[("title", title)]))
        .icon(icon);
    match kw_key {
        Some(key) => entry.keywords(kw(key)),
        None => entry,
    }
}

/// The rows for `game`, whose play status is `current` and whose own
/// actions are `actions` (with their place), in the order the palette lists
/// them.
pub(super) fn rows(
    game: &GameInfo,
    current: Option<PlayStatus>,
    actions: &[(usize, UserAction)],
    caps: GameRowCaps,
) -> Vec<(Entry, PaletteTarget)> {
    let title = game.title.as_str();
    let id = game.id();
    let mut rows = Vec::new();
    let mut push = |item: Entry, target: PaletteTarget| {
        rows.push((item.kind(EntryKind::CurrentGame).finish(), target));
    };
    push(
        arg_cmd(
            "shell.palette.game_settings",
            ("title", title),
            "shell.palette.game_settings_keywords",
            IconName::Settings,
        )
        .show_when_empty(true),
        PaletteTarget::OpenGameSettings(id.clone()),
    );
    if game.is_installed {
        for (index, action) in actions {
            push(
                Entry::new()
                    .label(t_args(
                        "shell.palette.user_action",
                        &[("action", &action.label()), ("title", title)],
                    ))
                    .keywords(kw("shell.palette.user_action_keywords"))
                    .icon(irori_ui::user_actions::icon(action)),
                PaletteTarget::UserAction(id.clone(), *index),
            );
        }
        push(
            arg_cmd(
                "shell.palette.edit_actions",
                ("title", title),
                "shell.palette.user_action_keywords",
                IconName::Pencil,
            ),
            PaletteTarget::EditActions(id.clone()),
        );
    }
    let status_kw = [
        irori_ui::play_status::title(),
        SharedString::new_static("play status"),
    ];
    for status in PlayStatus::ALL.into_iter().filter(|s| current != Some(*s)) {
        push(
            Entry::new()
                .label(t_args(
                    "shell.palette.play_status",
                    &[
                        ("title", title),
                        ("status", &irori_ui::play_status::label(status)),
                    ],
                ))
                .keywords(status_kw.clone())
                .icon(irori_ui::play_status::icon(status)),
            PaletteTarget::PlayStatus(id.clone(), Some(status)),
        );
    }
    if current.is_some() {
        push(
            Entry::new()
                .label(t_args(
                    "shell.palette.clear_play_status",
                    &[("title", title)],
                ))
                .keywords(status_kw)
                .icon(IconName::X),
            PaletteTarget::PlayStatus(id.clone(), None),
        );
    }
    use IconName as I;
    use PaletteTarget as P;
    let mut add = |label, kw_key, icon, target| {
        push(arg_cmd(label, ("title", title), kw_key, icon), target);
    };
    #[cfg(all(feature = "services-media-tuning", feature = "feature-graphics-tuning"))]
    let reshade = irori_services_media_tuning::supports_reshade(game);
    #[cfg(not(all(feature = "services-media-tuning", feature = "feature-graphics-tuning")))]
    let reshade = false;
    let steam_shortcut = game.runner() != Runner::Steam && (game.is_installed || game.installable);
    if game.is_installed && game.runner().manages_installs() {
        add(
            "shell.palette.troubleshoot",
            "shell.palette.troubleshoot_keywords",
            I::Stethoscope,
            P::Troubleshoot(id.clone()),
        );
    }
    if game.runner() == Runner::Emulation {
        add(
            "shell.palette.play_as_pc_game",
            "shell.palette.play_as_pc_game_keywords",
            I::Monitor,
            P::PlayAsPcGame(id.clone()),
        );
    }
    if reshade {
        add(
            "shell.palette.graphics_mods",
            "shell.palette.graphics_mods_keywords",
            I::Sparkles,
            P::GraphicsMods(id.clone()),
        );
        add(
            "shell.palette.optiscaler",
            "shell.palette.optiscaler_keywords",
            I::Scaling,
            P::Optiscaler(id.clone()),
        );
    }
    if steam_shortcut {
        let skw = "shell.palette.steam_shortcut_keywords";
        add(
            "shell.palette.add_to_steam",
            skw,
            I::Gamepad2,
            P::AddToSteam(id.clone()),
        );
        add(
            "shell.palette.remove_from_steam",
            skw,
            I::CircleMinus,
            P::RemoveFromSteam(id.clone()),
        );
    }
    if irori_ui::save_backups::offers_backups(game) {
        let ludusavi = [SharedString::new_static("Ludusavi")];
        push(
            title_entry(
                title,
                "shell.palette.back_up_saves",
                None,
                I::DatabaseBackup,
            )
            .keywords(ludusavi.clone()),
            P::BackUpSaves(id.clone()),
        );
        push(
            title_entry(title, "shell.palette.save_backups", None, I::ArchiveRestore)
                .keywords(ludusavi),
            P::SaveBackups(id.clone()),
        );
    }
    append_mod_and_prefix_rows(&mut rows, &id, title, caps);
    rows
}

fn append_mod_and_prefix_rows(
    rows: &mut Vec<(Entry, PaletteTarget)>,
    id: &irori_core::GameId,
    title: &str,
    caps: GameRowCaps,
) {
    use IconName as I;
    use PaletteTarget as P;
    let m = "shell.palette.mods_keywords";
    let w = "shell.palette.wine_prefix_keywords";
    for (on, l, k, i, t) in [
        (
            caps.mods_sheet,
            "shell.palette.manage_mods",
            m,
            I::Puzzle,
            P::ManageMods(id.clone()),
        ),
        (
            caps.mod_store,
            "shell.palette.browse_mods",
            m,
            I::Store,
            P::BrowseMods(id.clone()),
        ),
        (
            caps.wine_prefix,
            "shell.palette.move_to_prefix",
            w,
            I::FolderInput,
            P::MoveToPrefix(id.clone()),
        ),
        (
            caps.prefix_backups,
            "shell.palette.backup_prefix",
            w,
            I::FileArchive,
            P::BackupPrefix(id.clone()),
        ),
        (
            caps.prefix_backups,
            "shell.palette.prefix_snapshots",
            w,
            I::Clock,
            P::PrefixSnapshots(id.clone()),
        ),
    ] {
        if on {
            rows.push((
                arg_cmd(l, ("title", title), k, i)
                    .kind(EntryKind::CurrentGame)
                    .window_only()
                    .finish(),
                t,
            ));
        }
    }
}

/// What the palette knows about a game when it lists the game's actions.
#[derive(Debug, Clone, Default)]
pub(super) struct GameFacts {
    /// Running, starting, installing…
    pub(super) kind: Option<StatusKind>,
    pub(super) status: Option<PlayStatus>,
    pub(super) favourite: bool,
    pub(super) pinned: bool,
    pub(super) hidden: bool,
    /// Its store keeps cloud saves Irori syncs.
    pub(super) syncable: bool,
    pub(super) actions: Vec<(usize, UserAction)>,
    pub(super) caps: GameRowCaps,
    /// Its entry's other copies that can be played or installed, each with
    /// its label ("Play with Steam").
    pub(super) copies: Vec<CopyRow>,
}

/// Another copy of the game's entry, played or installed from the palette.
#[derive(Debug, Clone)]
pub(super) struct CopyRow {
    pub(super) id: irori_core::GameId,
    pub(super) label: SharedString,
    pub(super) action: irori_ui_dialogs::copies::CopyAction,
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
            title_entry(
                title,
                "shell.palette.back_to_game",
                Some("shell.palette.back_to_game_keywords"),
                IconName::AppWindow,
            ),
            PaletteTarget::BackToGame(id.clone()),
        ),
        Some(StatusKind::Launching) => push(
            title_entry(
                title,
                "shell.palette.cancel_launch",
                Some("shell.palette.cancel_launch_keywords"),
                IconName::X,
            ),
            PaletteTarget::CancelLaunch(id.clone()),
        ),
        Some(kind) if kind.is_busy() => {}
        _ if game.is_installed => push(
            title_entry(title, "shell.palette.play", None, IconName::Play),
            PaletteTarget::Play(id.clone()),
        ),
        _ => {}
    }
    for copy in &facts.copies {
        let (icon, target) = match copy.action {
            irori_ui_dialogs::copies::CopyAction::Play => {
                (IconName::Play, PaletteTarget::Play(copy.id.clone()))
            }
            irori_ui_dialogs::copies::CopyAction::Install => (
                IconName::Download,
                PaletteTarget::InstallCopy(copy.id.clone()),
            ),
        };
        push(Entry::new().label(copy.label.clone()).icon(icon), target);
    }
    push(
        title_entry(title, "shell.palette.show_game", None, IconName::Gamepad2),
        PaletteTarget::Open(id.clone()),
    );
    if let Some(url) = game.store_url.clone().filter(|u| !u.is_empty()) {
        let store = irori_ui::i18n::runner_name(&game.runner());
        push(
            Entry::new()
                .label(t_args(
                    "shell.palette.store_page",
                    &[("store", store.as_str())],
                ))
                .icon(IconName::Store),
            PaletteTarget::StorePage(game.runner(), url),
        );
    }
    let fav_key = if facts.favourite {
        "shell.palette.remove_favourite"
    } else {
        "shell.palette.add_favourite"
    };
    push(
        Entry::new().label(t(fav_key)).icon(IconName::Star),
        PaletteTarget::Favourite(id.clone(), !facts.favourite),
    );
    out.extend(rows(game, facts.status, &facts.actions, facts.caps));
    use IconName as I;
    use PaletteTarget as P;
    let add = |out: &mut Vec<(Entry, PaletteTarget)>, l, k, i, t| {
        out.push((title_entry(title, l, Some(k), i), t));
    };
    add(
        &mut out,
        "shell.palette.game_links",
        "shell.palette.game_links_keywords",
        I::ExternalLink,
        P::GameLinks(id.clone()),
    );
    add(
        &mut out,
        "shell.palette.edit_metadata",
        "shell.palette.edit_metadata_keywords",
        I::Tags,
        P::EditMetadata(id.clone()),
    );
    add(
        &mut out,
        "shell.palette.edit_playtime",
        "shell.palette.edit_playtime_keywords",
        I::Timer,
        P::EditPlaytime(id.clone()),
    );
    out.push((
        cmd(
            "shell.palette.detail_rows",
            "shell.palette.detail_rows_keywords",
            I::Settings2,
        )
        .window_only(),
        P::DetailRows(id.clone()),
    ));
    if !matches!(game.runner(), Runner::Steam | Runner::Emulation) {
        add(
            &mut out,
            "shell.palette.steam_link",
            "shell.palette.steam_link_keywords",
            I::Link,
            P::SteamLink(id.clone()),
        );
    }
    if facts.syncable {
        add(
            &mut out,
            "shell.palette.sync_saves",
            "shell.palette.sync_saves_keywords",
            I::RefreshCw,
            P::SyncSaves(id.clone()),
        );
    }
    if game.is_installed && game.install_path().is_some() {
        out.push((
            Entry::new()
                .label(t("shell.palette.open_folder"))
                .icon(I::FolderOpen),
            P::OpenFolder(id.clone()),
        ));
    }
    add(
        &mut out,
        "shell.palette.captures_folder",
        "shell.palette.captures_folder_keywords",
        I::Images,
        P::CapturesFolder(id.clone()),
    );
    let (pin_key, pin_icon) = if facts.pinned {
        ("shell.palette.unpin_game", IconName::PinOff)
    } else {
        ("shell.palette.pin_game", IconName::Pin)
    };
    out.push((
        cmd(pin_key, "shell.palette.pin_game_keywords", pin_icon).window_only(),
        P::PinGame(id.clone(), !facts.pinned),
    ));
    let (hide_key, hide_icon) = if facts.hidden {
        ("shell.palette.unhide_game", IconName::Eye)
    } else {
        ("shell.palette.hide_game", IconName::EyeOff)
    };
    out.push((
        Entry::new().label(t(hide_key)).icon(hide_icon),
        P::Hide(id.clone(), !facts.hidden),
    ));
    if playing {
        out.push((
            title_entry(title, "shell.palette.stop_game", None, IconName::Square),
            P::Stop(id),
        ));
    }
    out.push((
        Entry::new()
            .label(t("shell.palette.back"))
            .icon(IconName::ArrowLeft),
        P::Back,
    ));
    out
}
