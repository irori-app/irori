//! Shared store account card state, classification, and Steam client library
//! operation tracking used by both `feature-manage` and `feature-onboarding`.

use irori_settings_schema::AppSettings;
use std::collections::{BTreeMap, BTreeSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{App, AppContext as _, Entity, Global, SharedString};
use irori_core::{Runner, StoreAccount};

use irori_ui::deals_steam_hooks::SteamCollectionsSyncSnapshot;
use irori_ui::i18n::{t, t_args};
use irori_ui::manage_common::backend_op;
use irori_ui::store_ports::launchers_port;
use irori_ui::store_ports::steam::{ClientLibraryState, SteamHiddenGames};
use irori_ui::store_ports::steam_port;
use irori_ui::{backend, models};

/// Stores with an entry on the Stores Hub, in display order.
pub const ACCOUNT_STORES: [Runner; 10] = [
    Runner::Legendary,
    Runner::Gog,
    Runner::Nile,
    Runner::Zoom,
    Runner::Itch,
    Runner::GameJolt,
    Runner::Xbox,
    Runner::BattleNet,
    Runner::Steam,
    Runner::Psn,
];

/// Visual section a store card belongs to on the Accounts page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountSection {
    Connected,
    Available,
    Inactive,
}

/// What a store card shows; derived from the models when they change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreCard {
    pub runner: Runner,
    pub user: Option<String>,
    pub games: usize,
    pub installed: usize,
    /// The store (ZOOM Platform, itch.io, Xbox) is turned off in the settings.
    pub disabled: bool,
    /// Steam: whether local detection on this computer is enabled (`iroriSteamLocal`).
    pub steam_local: bool,
    /// The store refused the saved login, with its reason.
    pub expired: Option<String>,
    /// The store reads games installed on this computer; it has no login.
    pub local: bool,
    /// Every account of a store with accounts.
    pub accounts: Vec<StoreAccount>,
    /// Another account can log in beside the signed-in ones.
    pub can_add: bool,
    /// Steam without a signed-in account: reading its library from the Steam client.
    pub steam_client: Option<ClientLibraryState>,
    /// Steam: full explanation of games hidden in Steam (shown in tooltip).
    pub steam_hidden: Option<SharedString>,
    /// Steam: compact header chip label for games hidden in Steam.
    pub steam_hidden_chip: Option<SharedString>,
    /// Steam: the shortcut changes waiting for Steam to close.
    pub steam_waiting: Option<SharedString>,
    /// Linux Xbox: whether the optional Xbox Live account is signed in or expired.
    pub xbox_live_connected: bool,
}

impl StoreCard {
    /// Detection can come from the client library even without a local user.
    pub fn local_library_available(&self) -> bool {
        self.local
            && (matches!(self.runner, Runner::Extension(_))
                || (self.steam_local
                    && (self.user.is_some()
                        || self.steam_client.as_ref().is_some_and(|c| c.steam_found))))
    }
}

/// Group a store card by whether it is active/connected, ready to set up, or turned off.
pub fn classify_card(card: &StoreCard) -> AccountSection {
    if card.disabled {
        AccountSection::Inactive
    } else if card.local {
        if card.local_library_available()
            || card.accounts.iter().any(|a| a.signed_in)
            || card.expired.is_some()
        {
            AccountSection::Connected
        } else {
            AccountSection::Available
        }
    } else if card.user.is_some()
        || card.accounts.iter().any(|a| a.signed_in)
        || card.expired.is_some()
        || card.xbox_live_connected
        || (card.runner.has_optional_account() && (card.installed > 0 || card.games > 0))
    {
        AccountSection::Connected
    } else {
        AccountSection::Available
    }
}

/// Icon used for a store across the management screens.
pub fn store_icon(runner: &Runner) -> Icon {
    let fallback = match runner {
        Runner::Legendary => IconName::Gamepad2,
        Runner::Gog => IconName::Store,
        Runner::Nile => IconName::ShoppingBag,
        Runner::Zoom => IconName::Package,
        Runner::Itch => IconName::Gem,
        Runner::GameJolt => IconName::Zap,
        Runner::Xbox => IconName::GamepadDirectional,
        Runner::Steam => IconName::Joystick,
        Runner::Sideload => IconName::FolderOpen,
        Runner::Emulation => IconName::Gamepad,
        Runner::Launchers => IconName::Rocket,
        Runner::Recomp => IconName::Cpu,
        Runner::Psn => IconName::Gamepad2,
        Runner::BattleNet => IconName::Gamepad2,
        Runner::Extension(_) => IconName::Package,
    };
    irori_ui::components::runner_icon(runner, fallback)
}

/// Whether an opt-in store is turned on (stores without a switch always are).
pub fn store_enabled(app: &AppSettings, runner: &Runner) -> bool {
    match runner {
        Runner::Zoom => app.zoom_platform,
        Runner::Itch => app.itch_io,
        Runner::GameJolt => app.game_jolt,
        Runner::Xbox => app.xbox,
        Runner::Psn => app.psn,
        Runner::BattleNet => app.battlenet,
        _ => true,
    }
}

/// Enable or disable an opt-in store in application settings.
pub fn set_store_enabled(app: &mut AppSettings, runner: &Runner, on: bool) {
    match runner {
        Runner::Zoom => app.zoom_platform = on,
        Runner::Itch => app.itch_io = on,
        Runner::GameJolt => app.game_jolt = on,
        Runner::Xbox => app.xbox = on,
        Runner::Psn => app.psn = on,
        Runner::BattleNet => app.battlenet = on,
        _ => {}
    }
}

/// Whether a read of the Steam client or a Steam collections import/removal
/// runs, plus selection state for the Steam collections popovers; views observe it.
#[derive(Default)]
pub struct SteamLibraryOps {
    pub reading: bool,
    pub importing_collections: bool,
    pub removing_collections: bool,
    pub sync_snapshot_loaded: bool,
    pub sync_snapshot_loading: bool,
    pub sync_snapshot: SteamCollectionsSyncSnapshot,
    pub import_initialized: bool,
    pub import_favs: bool,
    pub import_cols: BTreeSet<String>,
    pub remove_favs: bool,
    pub remove_cols: BTreeSet<String>,
}

impl SteamLibraryOps {
    pub fn apply_sync_snapshot(&mut self, snap: SteamCollectionsSyncSnapshot) {
        self.remove_cols = snap
            .imported_collections
            .iter()
            .map(|(n, _)| n.clone())
            .collect();
        self.remove_favs = false;
        self.sync_snapshot = snap;
        self.import_initialized = false;
    }
}

struct OpsHandle(Entity<SteamLibraryOps>);
impl Global for OpsHandle {}

pub fn steam_library_ops(cx: &mut App) -> Entity<SteamLibraryOps> {
    if let Some(h) = cx.try_global::<OpsHandle>() {
        return h.0.clone();
    }
    let e = cx.new(|_| SteamLibraryOps::default());
    cx.set_global(OpsHandle(e.clone()));
    e
}

/// Where reading the Steam client stands; `None` without the Steam store.
pub fn steam_client_library_state(cx: &App) -> Option<ClientLibraryState> {
    steam_port(cx).map(|s| s.client_library_state())
}

/// What Irori knows about the games hidden in Steam; `None` without the Steam store.
pub fn steam_hidden_games(cx: &App) -> Option<SteamHiddenGames> {
    steam_port(cx).map(|s| s.hidden_games())
}

/// Full tooltip explanation for games hidden in Steam.
pub fn hidden_games_text(state: &SteamHiddenGames, locked: bool) -> Option<SharedString> {
    if !state.steam_found {
        return None;
    }
    Some(match (state.known, state.signed_in, state.count) {
        (false, true, _) => t("manage.steam_hidden.unknown_account"),
        (false, false, _) => t("manage.steam_hidden.unknown_local"),
        (true, _, 0) => return None,
        (true, _, _) if locked => return None,
        (true, _, 1) => t("manage.steam_hidden.count_one"),
        (true, _, n) => t_args(
            "manage.steam_hidden.count_other",
            &[("count", &n.to_string())],
        ),
    })
}

/// Compact badge text for the Steam header summarizing games hidden in Steam.
pub fn hidden_games_chip(state: &SteamHiddenGames, locked: bool) -> Option<SharedString> {
    if !state.steam_found {
        return None;
    }
    Some(match (state.known, state.count) {
        (false, _) => t("manage.steam_hidden.chip_unknown"),
        (true, 0) => return None,
        (true, _) if locked => return None,
        (true, 1) => t("manage.steam_hidden.chip_one"),
        (true, n) => t_args(
            "manage.steam_hidden.chip_other",
            &[("count", &n.to_string())],
        ),
    })
}

/// What the Steam card says about shortcut changes waiting for Steam to close.
pub fn steam_waiting_text(waiting: usize) -> Option<SharedString> {
    match waiting {
        0 => None,
        1 => Some(t("manage.steam_shortcuts.waiting_one")),
        n => Some(t_args(
            "manage.steam_shortcuts.waiting_other",
            &[("count", &n.to_string())],
        )),
    }
}

/// Cards for the stores this build has, in display order.
pub fn store_cards(cx: &App) -> Vec<StoreCard> {
    let b = backend(cx);
    let m = models(cx);
    let accounts = m.accounts.read(cx);
    let library = m.library.read(cx);
    let app = &m.settings.read(cx).app;
    let mut counts: BTreeMap<Runner, usize> = BTreeMap::new();
    let mut installed_counts: BTreeMap<Runner, usize> = BTreeMap::new();
    for g in library.snapshot.all_games() {
        *counts.entry(g.runner()).or_default() += 1;
        if g.is_installed {
            *installed_counts.entry(g.runner()).or_default() += 1;
        }
    }
    let reg = b.stores_registry();
    let ext: Vec<Runner> = reg
        .descriptors()
        .into_iter()
        .map(|d| d.runner)
        .filter(|r| matches!(r, Runner::Extension(_)))
        .collect();
    ACCOUNT_STORES
        .iter()
        .filter(|r| b.store(r).is_some())
        .chain(ext.iter())
        .map(|runner| {
            let steam_hidden_state = (*runner == Runner::Steam)
                .then(|| steam_hidden_games(cx))
                .flatten();
            let local = reg
                .descriptor(runner)
                .map_or(!runner.has_account(), |d| !d.capabilities.has_account);
            StoreCard {
                runner: runner.clone(),
                user: accounts.user(runner).map(|u| {
                    let name = u.display_name.trim();
                    if name.is_empty() {
                        t("manage.accounts.signed_in").to_string()
                    } else {
                        name.to_string()
                    }
                }),
                games: counts.get(runner).copied().unwrap_or(0),
                installed: installed_counts.get(runner).copied().unwrap_or(0),
                disabled: !store_enabled(app, runner),
                steam_local: app.steam_local,
                expired: accounts.login_expired(runner).map(str::to_string),
                local,
                accounts: accounts.accounts(runner).to_vec(),
                can_add: b.store(runner).is_some_and(|s| s.can_add_account()),
                steam_client: (*runner == Runner::Steam)
                    .then(|| steam_client_library_state(cx))
                    .flatten()
                    .filter(|s| !s.signed_in),
                steam_hidden: steam_hidden_state
                    .as_ref()
                    .and_then(|s| hidden_games_text(s, library.snapshot.hidden_locked)),
                steam_hidden_chip: steam_hidden_state
                    .as_ref()
                    .and_then(|s| hidden_games_chip(s, library.snapshot.hidden_locked)),
                steam_waiting: (*runner == Runner::Steam)
                    .then(|| steam_waiting_text(b.steam_shortcuts_waiting()))
                    .flatten(),
                xbox_live_connected: cfg!(target_os = "linux")
                    && *runner == Runner::Xbox
                    && launchers_port(cx).is_some_and(|s| {
                        let st = s.xbox_account_status();
                        st.gamertag.is_some() || st.expired.is_some()
                    }),
            }
        })
        .collect()
}

/// Enable the third-party launchers setting and refresh the library if it was off.
pub fn ensure_third_party_launchers_enabled(cx: &mut App) {
    set_third_party_launchers_enabled(true, cx);
}

/// Toggle third-party launchers visibility in settings and refresh the library.
pub fn set_third_party_launchers_enabled(enabled: bool, cx: &mut App) {
    if models(cx).settings.read(cx).app.third_party_launchers != enabled {
        backend_op(cx, move |b| {
            b.settings.update_app(|s| s.third_party_launchers = enabled);
            b.bus
                .emit(irori_core::Event::LibraryChanged(Runner::Launchers));
        });
    }
}
