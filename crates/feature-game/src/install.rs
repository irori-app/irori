//! The install modal (new installs) and its Modify mode (language, branch,
//! build and DLCs of an installed game), centered with game artwork, live
//! storage metrics and progressive disclosure.

mod chrome;
mod controls;
mod fetch;
mod offline;
mod offline_detect;
mod options;
mod proton;
mod requirements;
mod sections;
mod source;
mod submit;
#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::SelectEvent;
use gpui_kit::component::v_flex;
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement,
    Pixels, Render, SharedString, Styled, Subscription, Task, Window, px, rems,
};
use irori_core::{GameId, GameInfo, InstallInfo, InstallPlatform, Runner};
use irori_settings_schema::WineInstallation;
use irori_ui::backend;
use irori_ui::components::Placeholder;
use irori_ui::components::clamped_modal_width;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{reduce_motion, visible_size};
use irori_ui_dialogs::wine_installs;

pub use self::chrome::InstallFooter;
use self::chrome::InstallHeader;
use self::offline::OfflineInstallerState;
use self::proton::ProtonDownload;
use crate::choice::{Choice, ChoiceSelect, choice_select};
use crate::hooks::CompatibilityInfo;
use crate::load::Load;
use crate::ops::notify_error;
use crate::sizes::{DiskSpace, InstallSize, drive_label};

/// Whether the modal installs a new game or modifies an installed one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallMode {
    Install,
    Modify,
}

/// A selectable destination chip (configured library folder or auto-detected drive).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InstallTarget {
    pub(crate) label: SharedString,
    pub(crate) base_path: String,
    pub(crate) free: Option<u64>,
    pub(crate) is_default: bool,
}

/// State of the install / modify modal. Owns its inputs and selects; the hero
/// header and footer are separate views observing this one so they stay pinned
/// while the body scrolls.
pub struct InstallSheet {
    id: GameId,
    game: Arc<GameInfo>,
    mode: InstallMode,
    platforms: Vec<InstallPlatform>,
    platform: InstallPlatform,
    owners: Vec<(String, String)>,
    account: Option<String>,
    path: Entity<InputState>,
    initial_path: String,
    install_targets: Vec<InstallTarget>,
    info: Load<InstallInfo>,
    info_auth_required: bool,
    info_rev: u64,
    dlc_sizes: HashMap<String, InstallSize>,
    selected_dlcs: BTreeSet<String>,
    language: Option<String>,
    language_select: Entity<ChoiceSelect>,
    sdl: BTreeSet<String>,
    branch: Option<String>,
    branch_select: Entity<ChoiceSelect>,
    pin_build: bool,
    build: Option<String>,
    build_select: Entity<ChoiceSelect>,
    password: Entity<InputState>,
    password_busy: bool,
    wines: Load<Vec<WineInstallation>>,
    wine: Option<WineInstallation>,
    wine_select: Entity<ChoiceSelect>,
    proton: ProtonDownload,
    _proton_ticker: Option<Task<()>>,
    steam_aurelia_launch: bool,
    prefix: Entity<InputState>,
    disk: Load<DiskSpace>,
    disk_rev: u64,
    selection_made: bool,
    options_expanded: bool,
    compat: Option<CompatibilityInfo>,
    requirements: Vec<irori_core::Requirement>,
    pc_check: Option<irori_extras::pc_check::PcCheck>,
    requirements_expanded: bool,
    anticheat_ack: bool,
    submitting: bool,
    offline: OfflineInstallerState,
    _subscriptions: Vec<Subscription>,
}

/// Open the install modal of a game. Defaults to the native Linux build when
/// the store offers one.
pub fn open_install_sheet(id: GameId, window: &mut Window, cx: &mut App) {
    if !source::choose_before_handoff(&id, window, cx) {
        open_sheet_at(id, InstallMode::Install, None, window, cx);
    }
}

/// Open the modal that changes language, branch, build and DLCs of an
/// installed game.
pub fn open_modify_sheet(id: GameId, window: &mut Window, cx: &mut App) {
    open_sheet_at(id, InstallMode::Modify, None, window, cx);
}

fn open_sheet_at(
    id: GameId,
    mode: InstallMode,
    path: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    if id.runner.is_read_only() {
        return;
    }
    if !backend(cx).store_manages_installs(&id.runner) {
        if mode == InstallMode::Install {
            crate::ops::client_action(&id, irori_core::ClientAction::Install, window, cx);
        }
        return;
    }
    let Some(game) = backend(cx).game(&id) else {
        notify_error(
            t("game.install.open_failed"),
            &anyhow::anyhow!(t_args(
                "game.install.not_in_library",
                &[("id", &id.app_name)]
            )),
            window,
            cx,
        );
        return;
    };
    let sheet = cx.new(|cx| {
        cx.on_release(|this: &mut InstallSheet, _| this.cancel_offline_installer())
            .detach();
        let mut sheet = InstallSheet::new(game, mode, window, cx);
        if let Some(path) = path {
            sheet.path.update(cx, |s, cx| s.set_value(path, window, cx));
            sheet.refresh_disk(window, cx);
        }
        sheet
    });
    let header = cx.new(|cx| InstallHeader::new(sheet.clone(), cx));
    let footer = cx.new(|cx| InstallFooter::new(sheet.clone(), cx));
    irori_ui::components::open_dialog(window, cx, move |d, window, cx| {
        let entrance = if reduce_motion(cx) {
            DialogEntrance::None
        } else {
            DialogEntrance::FadeSlide
        };
        d.width(clamped_modal_width(48.0, window))
            .margin_top(modal_margin_top(window))
            .p_0()
            .gap_0()
            .overflow_hidden()
            .close_button(false)
            .entrance(entrance)
            .on_ok(|_, _, _| false)
            .title(header.clone())
            .child(sheet.clone())
            .footer(footer.clone())
    });
}

/// Whether the store's answer leaves nothing to download (a GOG goodie
/// pack, say). A game another launcher installs (EA app, Ubisoft Connect)
/// has no sizes either, yet Irori installs it by starting that launcher, so
/// it never counts (#167).
pub(crate) fn nothing_to_install(info: &InstallInfo, game: &GameInfo) -> bool {
    if game.runner() == Runner::Emulation && game.app_name.starts_with("romm:") {
        return false;
    }
    let launcher = info
        .third_party_managed_app
        .as_ref()
        .or(game.third_party_managed_app.as_ref());
    launcher.is_none()
        && info.download_size == 0
        && info.disk_size == 0
        && info.language_sizes.is_empty()
}

/// The explanation for [`nothing_to_install`]: only GOG's mentions GOG's
/// bonus content.
pub(crate) fn nothing_to_install_text(runner: Runner) -> &'static str {
    match runner {
        Runner::Gog => "game.install.nothing_to_install",
        _ => "game.install.nothing_to_install_other",
    }
}

fn modal_margin_top(window: &Window) -> Pixels {
    (visible_size(window).height * 0.16).clamp(px(36.), px(160.))
}

fn should_auto_expand_options(
    mode: InstallMode,
    needs_wine: bool,
    wines_empty: bool,
    proton: &ProtonDownload,
) -> bool {
    mode == InstallMode::Modify
        || (needs_wine
            && (wines_empty
                || matches!(
                    proton,
                    ProtonDownload::Finding
                        | ProtonDownload::Running(_)
                        | ProtonDownload::Failed(_)
                )))
}

/// Platforms the user can install on this host, native platform first.
pub fn installable_platforms(game: &GameInfo) -> Vec<InstallPlatform> {
    installable_platforms_for(game, irori_core::HostPlatform::current())
}

/// Platforms the user can install on `host`, native platform first (so macOS
/// users can pick native macOS or Windows builds when a game ships both).
pub(crate) fn installable_platforms_for(
    game: &GameInfo,
    host: irori_core::HostPlatform,
) -> Vec<InstallPlatform> {
    let native = host.native();
    if game.runner() == Runner::Emulation {
        return vec![native];
    }
    let mut out = Vec::new();
    if native != InstallPlatform::Windows
        && (game.platforms.contains(&native)
            || (native == InstallPlatform::Linux && game.is_linux_native)
            || (native == InstallPlatform::Mac && game.is_mac_native))
    {
        out.push(native);
    }
    if game.platforms.is_empty() || game.platforms.contains(&InstallPlatform::Windows) {
        out.push(InstallPlatform::Windows);
    }
    if game.platforms.contains(&InstallPlatform::Browser) {
        out.push(InstallPlatform::Browser);
    }
    if out.is_empty() {
        out.push(InstallPlatform::Windows);
    }
    out
}

fn default_target_label(dir: &Path, base_label: SharedString) -> SharedString {
    let drive = drive_label(dir);
    if drive.is_empty() {
        base_label
    } else {
        format!("{base_label} ({drive})").into()
    }
}

impl InstallTarget {
    fn new(label: SharedString, base_path: String, is_default: bool) -> Self {
        Self {
            label,
            base_path,
            free: None,
            is_default,
        }
    }
}

/// Default download folder and quick-pick destination chips for a RomM game:
/// the effective RomM download folder (default) followed by configured ROM
/// folders, deduplicated.
pub(crate) fn romm_install_targets(
    app: &irori_settings_schema::AppSettings,
) -> (String, Vec<InstallTarget>) {
    let default_dir = app.effective_romm_download_folder();
    let default_path = default_dir.display().to_string();
    let base_label = irori_ui::library_folders::label(
        &irori_settings_schema::settings::LibraryFolder::default(),
    );
    let mut targets = vec![InstallTarget::new(
        default_target_label(&default_dir, base_label),
        default_path.clone(),
        true,
    )];
    for trimmed in app
        .rom_folders
        .iter()
        .map(|f| f.trim())
        .filter(|s| !s.is_empty())
    {
        if !targets
            .iter()
            .any(|e| irori_settings_schema::settings::same_folder(&e.base_path, trimmed))
        {
            targets.push(InstallTarget::new(
                irori_settings_schema::settings::folder_name(trimmed).into(),
                trimmed.to_string(),
                false,
            ));
        }
    }
    (default_path, targets)
}

/// Whether the install sheet shows a compatibility-tool selector for this
/// runner/platform combination. Steam only uses Irori's Wine/Proton choice
/// when launching through Aurelia (`iroriSteamAureliaLaunch`); native Steam
/// launches read Steam's own `CompatToolMapping` in Game Settings.
pub(crate) fn sheet_uses_wine(
    runner: &Runner,
    platform: InstallPlatform,
    steam_aurelia_launch: bool,
) -> bool {
    if !platform.needs_wine() {
        return false;
    }
    match runner {
        Runner::Emulation => false,
        Runner::Steam => steam_aurelia_launch,
        _ => true,
    }
}

/// Whether the install sheet should display and persist an Irori Wine prefix
/// folder. Steam and Aurelia always manage `steamapps/compatdata/<appid>`.
pub(crate) fn sheet_shows_wine_prefix(runner: &Runner) -> bool {
    *runner != Runner::Steam
}

/// Default install folder and quick-pick destination chips for a Steam/Aurelia
/// game: Steam's configured library folders (`libraryfolders.vdf`), deduplicated.
pub(crate) fn steam_install_targets(
    steam_libraries: &[std::path::PathBuf],
) -> Option<(String, Vec<InstallTarget>)> {
    let base_label = irori_ui::library_folders::label(
        &irori_settings_schema::settings::LibraryFolder::default(),
    );
    let mut targets: Vec<InstallTarget> = Vec::new();
    for dir in steam_libraries {
        let raw = dir.display().to_string();
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || targets
                .iter()
                .any(|e| irori_settings_schema::settings::same_folder(&e.base_path, trimmed))
        {
            continue;
        }
        let is_default = targets.is_empty();
        let label = if is_default {
            default_target_label(dir, base_label.clone())
        } else {
            irori_settings_schema::settings::folder_name(trimmed).into()
        };
        targets.push(InstallTarget::new(label, trimmed.to_string(), is_default));
    }
    let first = targets.first()?.base_path.clone();
    Some((first, targets))
}

pub(crate) fn build_install_targets(
    app: &irori_settings_schema::AppSettings,
    id: &GameId,
    mode: InstallMode,
    steam_libraries: &[std::path::PathBuf],
) -> (String, Vec<InstallTarget>) {
    if crate::is_romm_game(id) {
        let (path, targets) = romm_install_targets(app);
        return (
            path,
            if mode == InstallMode::Install {
                targets
            } else {
                Vec::new()
            },
        );
    }
    if id.runner == Runner::Steam
        && let Some((path, targets)) = steam_install_targets(steam_libraries)
    {
        return (
            path,
            if mode == InstallMode::Install {
                targets
            } else {
                Vec::new()
            },
        );
    }
    let path = app.install_folder(&id.runner);
    if mode != InstallMode::Install {
        return (path, Vec::new());
    }
    let targets = app
        .library_folders()
        .into_iter()
        .filter(|f| !f.path.trim().is_empty())
        .map(|f| {
            let (base, is_default) = (irori_ui::library_folders::label(&f), f.is_default());
            let label = if is_default {
                default_target_label(&irori_core::paths::expand_home(f.path.trim()), base)
            } else {
                base
            };
            InstallTarget::new(label, f.path, is_default)
        })
        .collect();
    (path, targets)
}

fn on_select(
    select: &Entity<ChoiceSelect>,
    window: &mut Window,
    cx: &mut Context<InstallSheet>,
    f: impl Fn(&mut InstallSheet, Option<String>, &mut Window, &mut Context<InstallSheet>) + 'static,
) -> Subscription {
    cx.subscribe_in(
        select,
        window,
        move |this, _, e: &SelectEvent<Vec<Choice>>, w, cx| {
            let SelectEvent::Confirm(v) = e;
            f(this, v.as_ref().map(|v| v.to_string()), w, cx);
        },
    )
}

impl InstallSheet {
    pub fn new(
        game: Arc<GameInfo>,
        mode: InstallMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let b = backend(cx);
        let id = game.id();
        let (app, settings) = (b.settings.app(), b.settings.game(&id));
        let platforms = match (mode, game.installed_platform()) {
            (InstallMode::Modify, Some(p)) => vec![p],
            _ => installable_platforms(&game),
        };
        let platform = platforms.first().copied().unwrap_or_default();
        let install = game.install.as_ref();
        let owners: Vec<(String, String)> = if mode == InstallMode::Install && !game.is_installed {
            let accounts = irori_ui::models(cx).accounts.read(cx);
            let accounts = accounts.accounts(&id.runner);
            let list: Vec<_> = b
                .library()
                .owners(&id)
                .iter()
                .map(|owner| {
                    let name = accounts
                        .iter()
                        .find(|a| a.account_id == *owner)
                        .map(|a| a.display_name.clone())
                        .filter(|n| !n.trim().is_empty())
                        .unwrap_or_else(|| owner.clone());
                    (owner.clone(), name)
                })
                .collect();
            if list.len() > 1 { list } else { Vec::new() }
        } else {
            Vec::new()
        };
        let account = owners.first().map(|(id, _)| id.clone());
        let steam_libraries = if id.runner == Runner::Steam {
            irori_ui::store_ports::steam_port(cx)
                .map(|p| p.steam_library_folders())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let (default_path, install_targets) =
            build_install_targets(&app, &id, mode, &steam_libraries);
        let initial_path = default_path.clone();
        let path = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("game.install.path_placeholder"))
                .default_value(default_path)
        });
        let password = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("game.install.password_placeholder"))
                .masked(true)
        });
        let prefix_default = if !sheet_shows_wine_prefix(&id.runner) {
            String::new()
        } else if settings.wine_prefix.is_empty() {
            irori_runtime::default_prefix(&app, &game)
                .to_string_lossy()
                .into_owned()
        } else {
            settings.wine_prefix.clone()
        };
        let prefix = cx.new(|cx| InputState::new(window, cx).default_value(prefix_default));
        let language_select = choice_select(Vec::new(), None, window, cx);
        let branch_select = choice_select(Vec::new(), None, window, cx);
        let build_select = choice_select(Vec::new(), None, window, cx);
        let wine_select = choice_select(Vec::new(), None, window, cx);
        let installs = wine_installs::wine_ops(cx);
        let subscriptions = vec![
            cx.subscribe_in(&path, window, |this, _, e: &InputEvent, w, cx| {
                if matches!(e, InputEvent::Change) {
                    this.refresh_disk(w, cx);
                }
            }),
            on_select(&language_select, window, cx, |this, v, _, cx| {
                this.language = v;
                cx.notify();
            }),
            on_select(&branch_select, window, cx, |this, v, w, cx| {
                let next = v.filter(|s| !s.is_empty());
                if next != this.branch {
                    this.branch = next;
                    this.build = None;
                    this.fetch_info(w, cx);
                }
            }),
            on_select(&build_select, window, cx, |this, v, w, cx| {
                if v != this.build {
                    this.build = v;
                    this.fetch_info(w, cx);
                }
            }),
            on_select(&wine_select, window, cx, |this, v, _, cx| {
                if let (Some(bin), Some(list)) = (v, this.wines.ready()) {
                    this.wine = list.iter().find(|w| w.bin == bin).cloned();
                }
                cx.notify();
            }),
            cx.observe_in(&installs, window, |this, _, w, cx| {
                this.proton_progressed(w, cx)
            }),
        ];

        let steam_aurelia_launch = app.steam_aurelia_launch;
        let needs_wine = sheet_uses_wine(&id.runner, platform, steam_aurelia_launch);
        let options_expanded =
            should_auto_expand_options(mode, needs_wine, false, &ProtonDownload::Offered);

        let mut this = Self {
            id,
            mode,
            platforms,
            platform,
            owners,
            account,
            path,
            initial_path,
            install_targets,
            info: Load::Loading,
            info_auth_required: false,
            info_rev: 0,
            dlc_sizes: HashMap::new(),
            selected_dlcs: BTreeSet::new(),
            language: install.and_then(|i| i.language.clone()),
            language_select,
            sdl: BTreeSet::new(),
            branch: install.and_then(|i| i.branch.clone()),
            branch_select,
            pin_build: install.is_some_and(|i| i.pinned_version),
            build: install.and_then(|i| i.build_id.clone()),
            build_select,
            password,
            password_busy: false,
            wines: Load::Idle,
            wine: settings
                .wine_version
                .is_set()
                .then(|| settings.wine_version.clone()),
            wine_select,
            proton: ProtonDownload::Offered,
            _proton_ticker: None,
            steam_aurelia_launch,
            prefix,
            disk: Load::Idle,
            disk_rev: 0,
            selection_made: false,
            options_expanded,
            compat: None,
            requirements: Vec::new(),
            pc_check: None,
            requirements_expanded: false,
            anticheat_ack: false,
            submitting: false,
            offline: OfflineInstallerState::Idle,
            game,
            _subscriptions: subscriptions,
        };
        this.fetch_info(window, cx);
        this.fetch_wines(window, cx);
        this.fetch_compat(window, cx);
        this.fetch_requirements(window, cx);
        this.refresh_disk(window, cx);
        this.probe_library_folders(window, cx);
        this.check_prefix(window, cx);
        this
    }

    fn is_modify(&self) -> bool {
        self.mode == InstallMode::Modify
    }

    pub(super) fn uses_wine(&self) -> bool {
        sheet_uses_wine(&self.id.runner, self.platform, self.steam_aurelia_launch)
    }

    fn sync_auto_expand(&mut self) {
        let wines_empty = self.wines.ready().is_some_and(|w| w.is_empty());
        if should_auto_expand_options(self.mode, self.uses_wine(), wines_empty, &self.proton) {
            self.options_expanded = true;
        }
    }

    fn set_platform(
        &mut self,
        platform: InstallPlatform,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if platform != self.platform {
            self.platform = platform;
            self.branch = None;
            self.build = None;
            self.sync_auto_expand();
            self.fetch_info(window, cx);
        }
    }

    fn select_install_target(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.install_targets.get(index) else {
            return;
        };
        let dir = irori_ui::models(cx)
            .settings
            .read(cx)
            .app
            .install_folder_in(&target.base_path, &self.id.runner);
        self.path.update(cx, |s, cx| s.set_value(dir, window, cx));
        self.refresh_disk(window, cx);
    }

    fn apply_store_default_dir(
        &mut self,
        info: &InstallInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_modify() {
            return;
        }
        let Some(dir) = info.default_install_dir.as_ref() else {
            return;
        };
        let dir = dir.display().to_string();
        if !self
            .install_targets
            .iter()
            .any(|t| irori_settings_schema::settings::same_folder(&t.base_path, &dir))
        {
            let ix = self.install_targets.len();
            self.install_targets.push(InstallTarget::new(
                irori_settings_schema::settings::folder_name(&dir).into(),
                dir.clone(),
                false,
            ));
            let probe_path = irori_core::paths::expand_home(dir.trim());
            let task =
                cx.background_spawn(async move { crate::sizes::free_space(&probe_path).ok() });
            cx.spawn_in(window, async move |this, cx| {
                let free = task.await;
                let _ = this.update(cx, |this, cx| {
                    if let (Some(free), Some(target)) = (free, this.install_targets.get_mut(ix)) {
                        target.free = Some(free);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        if self.path.read(cx).value() == self.initial_path {
            self.path.update(cx, |s, cx| s.set_value(dir, window, cx));
            self.refresh_disk(window, cx);
        }
    }

    fn package_choice(&self) -> bool {
        matches!(self.id.runner, Runner::Xbox | Runner::GameJolt) && !self.is_modify()
    }

    fn chosen_build(&self) -> Option<String> {
        self.build
            .clone()
            .filter(|_| self.pin_build || self.package_choice())
    }
}

impl Render for InstallSheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let notices = self.render_notices(cx);
        let offline = self.render_offline_installer(cx);
        let platform = self.render_platform(cx);
        let account = self.render_account(cx);
        let location = self.render_location(cx);
        let sdl = self.info.ready().and_then(|i| self.render_sdl(i, cx));
        let dlcs = self.info.ready().and_then(|i| self.render_dlcs(i, cx));
        let requirements = self.render_requirements(cx);
        let more_options = self.render_more_options(cx);
        let modify_loading = (self.is_modify()
            && self.info.is_loading()
            && notices.is_empty()
            && dlcs.is_none()
            && more_options.is_none())
        .then(|| {
            Self::card(cx)
                .p_3p5()
                .gap_2p5()
                .child(Placeholder::default().h_4().w(rems(10.)).rounded_sm())
                .child(Placeholder::default().h_8().w_full().rounded_sm())
                .into_any_element()
        });

        v_flex()
            .id("install-sheet")
            .debug_selector(|| "install-sheet".into())
            .w_full()
            .px_6()
            .pt_3()
            .pb_5()
            .gap_4()
            .children(notices)
            .children(offline)
            .children(platform)
            .children(account)
            .children(location)
            .children(sdl)
            .children(dlcs)
            .children(requirements)
            .children(more_options)
            .children(modify_loading)
    }
}
