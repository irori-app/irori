//! Importing an existing Lutris setup: reads it with
//! [`irori_extras::lutris_import`] (read-only) and applies the plan. Windows
//! and Linux games become added apps with their prefix, Wine build, arguments
//! and variables; emulated games join the ROM library with their emulator;
//! Steam and store games are matched to Irori's own stores. Favourites,
//! hidden games, categories, playtime and covers come along. Every game that
//! is not imported is reported with the reason.
//!
//! Bottles and Faugus Launcher are imported the same way from the plans of
//! [`irori_extras::wine_launchers`]; a bottle's Start menu shortcuts are
//! read here too, since games installed into a bottle show up there.
//!
//! The folders and prefixes the launcher keeps, and those of the games
//! imported from it, are recorded with `fs_guard::OtherLaunchers`: Irori
//! never deletes them (the launcher removes its own games).

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use irori_core::{GameId, GameOverrides, Runner, Store as _};
use irori_extras::lutris_import::{self, ImportKind, LutrisDirs, LutrisPlan, PlannedGame};
use irori_extras::wine_launchers::{bottles, faugus};
use irori_services::Backend;
use irori_sideload::{SideloadApp, SideloadPlatform, SideloadStore};
use irori_ui::hooks::{LutrisSkip, LutrisSummary};
use serde_json::Value;

#[cfg(feature = "store-emulation")]
pub type EmulationRef = irori_emulation::EmulationStore;
#[cfg(not(feature = "store-emulation"))]
pub struct EmulationRef;

/// The store a Lutris service's games belong to in Irori.
fn service_runner(service: &str) -> Option<Runner> {
    Some(match service {
        "gog" => Runner::Gog,
        "egs" => Runner::Legendary,
        "amazon" => Runner::Nile,
        "itchio" => Runner::Itch,
        "zoom" => Runner::Zoom,
        _ => return None,
    })
}

/// Lutris's name of a Wine build (`lutris-GE-Proton8-26-x86_64`) reduced to
/// what Irori's build names share with it.
fn wine_key(name: &str) -> String {
    let lower = name.to_lowercase();
    let lower = lower.strip_prefix("lutris-").unwrap_or(&lower);
    let lower = lower
        .trim_end_matches("-x86_64")
        .trim_end_matches("-i686")
        .trim_end_matches("-amd64");
    lower.replace(['_', ' '], "-")
}

/// Import every Lutris installation found on this computer.
pub async fn import(
    backend: &Backend,
    sideload: Option<Arc<SideloadStore>>,
    emulation: Option<Arc<EmulationRef>>,
) -> Result<LutrisSummary> {
    import_lutris(backend, sideload, emulation, false).await
}

async fn discover_blocking<T: Send + 'static>(
    custom: Option<std::path::PathBuf>,
    label: &str,
    f: impl FnOnce(Option<&Path>) -> Vec<T> + Send + 'static,
) -> Result<Vec<T>> {
    irori_core::task::spawn_blocking(move || f(custom.as_deref()))
        .await
        .with_context(|| format!("looking for {label} stopped"))
}

struct ImportCtx<'a> {
    backend: &'a Backend,
    sideload: Option<&'a SideloadStore>,
    emulation: Option<&'a EmulationRef>,
    launcher: &'static str,
    only_new: bool,
    folders: Vec<std::path::PathBuf>,
    summary: LutrisSummary,
}

impl<'a> ImportCtx<'a> {
    fn new(
        backend: &'a Backend,
        sideload: Option<&'a SideloadStore>,
        emulation: Option<&'a EmulationRef>,
        launcher: &'static str,
        only_new: bool,
    ) -> Self {
        let mut summary = LutrisSummary::default();
        if launcher != LUTRIS {
            summary.launcher = Some(launcher.into());
        }
        Self {
            backend,
            sideload,
            emulation,
            launcher,
            only_new,
            folders: Vec::new(),
            summary,
        }
    }

    async fn apply(&mut self, plan: LutrisPlan) {
        self.folders.extend(plan.folders());
        let known = InLibrary::read(self.backend, self.sideload, self.emulation);
        let plan = crate::launcher_sync::take_unseen(self.launcher, plan, self.only_new, &|g| {
            known.has(g)
        })
        .await;
        self.summary.warnings.extend(plan.warnings);
        for game in plan.games {
            self.summary.found += 1;
            if let Some(n) =
                crate::battlenet_launch::try_adopt_lutris_prefix(self.backend, &game.kind).await
            {
                self.summary.imported += n;
                continue;
            }
            apply_game(
                self.backend,
                self.sideload,
                self.emulation,
                game,
                &mut self.summary,
            )
            .await;
        }
    }

    async fn finish(self) -> Result<LutrisSummary> {
        let (launcher, folders) = (self.launcher, self.folders);
        if let Ok(Err(e)) = irori_core::task::spawn_blocking(move || {
            irori_core_io::fs_guard::OtherLaunchers::set_found(launcher, folders)
        })
        .await
        {
            tracing::warn!("recording {launcher}'s folders: {e:#}");
        }
        if !self.only_new {
            self.backend.refresh_all(false).await;
        } else if self.summary.imported > 0 {
            for runner in [Runner::Sideload, Runner::Emulation] {
                if let Err(e) = self.backend.refresh_store(&runner, false).await {
                    tracing::info!("refreshing after a launcher sync: {e:#}");
                }
            }
        }
        Ok(self.summary)
    }
}

/// [`import`]; with `only_new`, only the games no import or sync of this
/// launcher has seen ([`crate::launcher_sync`]).
pub(crate) async fn import_lutris(
    backend: &Backend,
    sideload: Option<Arc<SideloadStore>>,
    emulation: Option<Arc<EmulationRef>>,
    only_new: bool,
) -> Result<LutrisSummary> {
    let installs = discover_blocking(
        backend.settings.app().launcher_paths.lutris_path(),
        LUTRIS,
        LutrisDirs::discover_with,
    )
    .await?;
    anyhow::ensure!(
        !installs.is_empty(),
        "No Lutris library was found on this computer"
    );
    let mut ctx = ImportCtx::new(
        backend,
        sideload.as_deref(),
        emulation.as_deref(),
        LUTRIS,
        only_new,
    );
    for dirs in installs {
        ctx.folders.push(dirs.data_dir.join("runners"));
        ctx.apply(lutris_import::plan_async(dirs).await?).await;
    }
    ctx.finish().await
}

pub(crate) const LUTRIS: &str = "Lutris";
pub(crate) const BOTTLES: &str = "Bottles";
pub(crate) const FAUGUS: &str = "Faugus Launcher";

/// Import the programs of every bottle of every Bottles installation.
pub async fn import_bottles(
    backend: &Backend,
    sideload: Option<Arc<SideloadStore>>,
) -> Result<LutrisSummary> {
    import_bottles_with(backend, sideload, false).await
}

/// [`import_bottles`]; with `only_new`, only the games not seen before.
pub(crate) async fn import_bottles_with(
    backend: &Backend,
    sideload: Option<Arc<SideloadStore>>,
    only_new: bool,
) -> Result<LutrisSummary> {
    let installs = discover_blocking(
        backend.settings.app().launcher_paths.bottles_path(),
        BOTTLES,
        bottles::BottlesDirs::discover_with,
    )
    .await?;
    anyhow::ensure!(
        !installs.is_empty(),
        "No Bottles bottles were found on this computer"
    );
    let mut ctx = ImportCtx::new(backend, sideload.as_deref(), None, BOTTLES, only_new);
    for dirs in installs {
        ctx.folders.push(dirs.runners_dir.clone());
        let (plan, bottles) = irori_core::task::spawn_blocking(move || {
            let (mut plan, bottles) = bottles::plan(&dirs)?;
            plan.games.extend(start_menu_games(&bottles, &plan));
            anyhow::Ok((plan, bottles))
        })
        .await
        .context("reading Bottles stopped")??;
        ctx.folders.extend(bottles.into_iter().map(|b| b.path));
        ctx.apply(plan).await;
    }
    ctx.finish().await
}

/// Import the games of every Faugus Launcher installation.
pub async fn import_faugus(
    backend: &Backend,
    sideload: Option<Arc<SideloadStore>>,
) -> Result<LutrisSummary> {
    import_faugus_with(backend, sideload, false).await
}

/// [`import_faugus`]; with `only_new`, only the games not seen before.
pub(crate) async fn import_faugus_with(
    backend: &Backend,
    sideload: Option<Arc<SideloadStore>>,
    only_new: bool,
) -> Result<LutrisSummary> {
    let files = discover_blocking(
        backend.settings.app().launcher_paths.faugus_path(),
        FAUGUS,
        faugus::discover_with,
    )
    .await?;
    anyhow::ensure!(
        !files.is_empty(),
        "No Faugus Launcher game list was found on this computer"
    );
    let mut ctx = ImportCtx::new(backend, sideload.as_deref(), None, FAUGUS, only_new);
    for file in files {
        let plan = irori_core::task::spawn_blocking(move || faugus::plan(&file))
            .await
            .context("reading Faugus Launcher stopped")??;
        ctx.apply(plan).await;
    }
    ctx.finish().await
}

/// Games in a bottle's Start menus (where installers put their shortcuts)
/// that the bottle's own program list doesn't have yet.
fn start_menu_games(bottles: &[bottles::Bottle], plan: &LutrisPlan) -> Vec<PlannedGame> {
    let listed: std::collections::HashSet<std::path::PathBuf> = plan
        .games
        .iter()
        .filter_map(|g| match &g.kind {
            ImportKind::Windows { exe, .. } => Some(exe.clone()),
            _ => None,
        })
        .collect();
    let mut seen = listed.clone();
    let mut out = Vec::new();
    for bottle in bottles {
        let drive = bottle.path.join("drive_c");
        let mut menus = vec![drive.join("ProgramData/Microsoft/Windows/Start Menu/Programs")];
        if let Ok(users) = std::fs::read_dir(drive.join("users")) {
            menus.extend(users.flatten().map(|u| {
                u.path()
                    .join("AppData/Roaming/Microsoft/Windows/Start Menu/Programs")
            }));
        }
        let mut folders = Vec::new();
        for menu in menus {
            collect_folders(&menu, 0, &mut folders);
        }
        for folder in folders {
            for found in irori_sideload::scan::scan_folder(&folder) {
                if found.kind != irori_sideload::scan::FoundKind::Shortcut
                    || !seen.insert(found.executable.clone())
                {
                    continue;
                }
                out.push(PlannedGame {
                    lutris_id: 0,
                    name: found.title,
                    slug: format!("{}/{}", bottle.name, found.executable.display()),
                    runner: "bottles".into(),
                    kind: ImportKind::Windows {
                        exe: found.executable,
                        args: Some(found.args).filter(|a| !a.is_empty()),
                        working_dir: found.install_folder,
                        prefix: Some(bottle.path.clone()),
                        wine_version: Some(bottle.runner.clone()).filter(|r| !r.is_empty()),
                        arch: None,
                        env: Default::default(),
                        dll_overrides: Vec::new(),
                    },
                    favourite: false,
                    hidden: false,
                    categories: Vec::new(),
                    playtime_minutes: 0,
                    last_played: None,
                    cover: None,
                    commands: Default::default(),
                });
            }
        }
    }
    out
}

/// `dir` and its subfolders, two levels down (Start menu folders per
/// publisher and game).
fn collect_folders(dir: &Path, depth: usize, out: &mut Vec<std::path::PathBuf>) {
    if !dir.is_dir() {
        return;
    }
    out.push(dir.to_path_buf());
    if depth >= 2 {
        return;
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                collect_folders(&entry.path(), depth + 1, out);
            }
        }
    }
}

async fn apply_game(
    backend: &Backend,
    sideload: Option<&SideloadStore>,
    _emulation: Option<&EmulationRef>,
    game: PlannedGame,
    summary: &mut LutrisSummary,
) {
    let skip = |summary: &mut LutrisSummary, reason: &str, detail: Option<String>| {
        summary.skipped.push(LutrisSkip {
            title: game.name.clone(),
            reason: reason.to_string(),
            detail,
        });
    };
    let set_str = |id: &GameId, key: &str, val: String| {
        backend
            .settings
            .set_game_value(id, key, Some(Value::String(val)));
    };
    let id: GameId = match &game.kind {
        ImportKind::Windows {
            exe,
            args,
            working_dir,
            env,
            ..
        }
        | ImportKind::Native {
            exe,
            args,
            working_dir,
            env,
        } => {
            let Some(store) = sideload else {
                skip(summary, "unavailable", None);
                return;
            };
            let platform = match &game.kind {
                ImportKind::Windows { .. } => SideloadPlatform::Windows,
                _ if cfg!(target_os = "macos") => SideloadPlatform::Mac,
                _ => SideloadPlatform::Linux,
            };
            let id = match add_app(
                store,
                &game.name,
                exe,
                platform,
                args.clone(),
                working_dir.as_deref(),
            )
            .await
            {
                Ok(id) => id,
                Err(e) => {
                    skip(summary, "failed", Some(format!("{e:#}")));
                    return;
                }
            };
            set_env(backend, &id, env);
            if let ImportKind::Windows {
                prefix,
                wine_version,
                dll_overrides,
                ..
            } = &game.kind
            {
                if let Some(prefix) = prefix {
                    set_str(&id, "winePrefix", prefix.display().to_string());
                }
                if let Some(version) = wine_version {
                    let app = backend.settings.app();
                    let builds = irori_runtime::wine_installations(&app).await;
                    let key = wine_key(version);
                    match builds.iter().find(|b| {
                        let name = wine_key(&b.name);
                        name == key || name.contains(&key) || key.contains(&name)
                    }) {
                        Some(build) => backend.settings.set_game_value(
                            &id,
                            "wineVersion",
                            serde_json::to_value(build).ok(),
                        ),
                        None => summary
                            .wine_missing
                            .push((game.name.clone(), version.clone())),
                    }
                }
                if !dll_overrides.is_empty() {
                    backend.settings.set_game_value(
                        &id,
                        "iroriDllOverrides",
                        serde_json::to_value(dll_overrides).ok(),
                    );
                }
            }
            id
        }
        #[cfg(feature = "store-emulation")]
        ImportKind::Emulated {
            system,
            engine,
            rom,
            game_id,
        } => {
            let Some(id) = emulated::apply_emulated_import(
                backend,
                _emulation,
                emulated::EmulatedImport {
                    rom,
                    system,
                    engine,
                    name: &game.name,
                    game_id: game_id.as_deref(),
                },
                summary,
            )
            .await
            else {
                return;
            };
            id
        }
        #[cfg(not(feature = "store-emulation"))]
        ImportKind::Emulated { .. } => {
            skip(summary, "unavailable", None);
            return;
        }
        ImportKind::Steam { app_id, args } => {
            let id = GameId::new(Runner::Steam, app_id.as_str());
            if backend.library().get(&id).is_none() {
                skip(summary, "steamNotFound", None);
                return;
            }
            // Arguments set in Irori already win over Lutris's.
            if let Some(args) = args
                && backend.settings.game(&id).launcher_args.trim().is_empty()
            {
                set_str(&id, "launcherArgs", args.clone());
            }
            summary.matched += 1;
            id
        }
        ImportKind::StoreGame {
            service,
            service_id,
        } => match service_runner(service) {
            Some(runner) => {
                let id = GameId::new(runner.clone(), service_id.as_str());
                if backend.library().get(&id).is_some() {
                    summary.matched += 1;
                    id
                } else {
                    summary
                        .store_games
                        .push((game.name.clone(), runner.store_name().to_string()));
                    return;
                }
            }
            None => {
                skip(summary, "storeNotSupported", Some(service.clone()));
                return;
            }
        },
        ImportKind::Skipped { reason } => {
            let detail = match reason {
                lutris_import::SkipReason::UnknownRunner(r)
                | lutris_import::SkipReason::UnknownCore(r) => Some(r.clone()),
                lutris_import::SkipReason::FileMissing(p) => Some(p.display().to_string()),
                _ => None,
            };
            skip(summary, reason.id(), detail);
            return;
        }
    };
    let folders = game.folders();
    if !folders.is_empty() {
        let launcher = summary.launcher.clone().unwrap_or_else(|| LUTRIS.into());
        if let Ok(Err(e)) = irori_core::task::spawn_blocking(move || {
            irori_core_io::fs_guard::OtherLaunchers::note_imported(&launcher, folders)
        })
        .await
        {
            tracing::warn!("recording an imported game's folders: {e:#}");
        }
    }
    apply_commands(backend, &id, &game.commands);
    if !matches!(
        game.kind,
        ImportKind::Steam { .. } | ImportKind::StoreGame { .. }
    ) {
        summary.imported += 1;
    }
    apply_imported_user_data(
        backend,
        &id,
        ImportedUserData {
            favourite: game.favourite,
            hidden: game.hidden,
            categories: &game.categories,
            playtime_minutes: game.playtime_minutes,
            last_played: game.last_played.as_deref(),
            cover: game.cover.as_deref(),
        },
        summary,
    );
}

/// What of a launcher's games Irori already has, matched the way an import
/// finds them: an added game by its program, a ROM library entry by its
/// file, a Steam or store game by its id. A sync never applies these
/// again, so what the user changed about them in Irori stays.
struct InLibrary {
    programs: std::collections::HashSet<String>,
    roms: std::collections::HashSet<String>,
    games: std::collections::HashSet<String>,
}

impl InLibrary {
    fn read(
        backend: &Backend,
        sideload: Option<&SideloadStore>,
        _emulation: Option<&EmulationRef>,
    ) -> Self {
        let executables = |games: Vec<Arc<irori_core::GameInfo>>| {
            games
                .into_iter()
                .filter_map(|g| g.install.as_ref().map(|i| i.executable.clone()))
                .filter(|e| !e.is_empty())
                .collect()
        };
        #[cfg(feature = "store-emulation")]
        let roms = _emulation
            .map(|e| executables(e.games()))
            .unwrap_or_default();
        #[cfg(not(feature = "store-emulation"))]
        let roms = std::collections::HashSet::new();
        Self {
            programs: sideload.map(|s| executables(s.games())).unwrap_or_default(),
            roms,
            games: backend
                .library()
                .all_games()
                .map(|g| g.id().key())
                .collect(),
        }
    }

    fn has(&self, game: &PlannedGame) -> bool {
        let id = |runner: Runner, app: &str| self.games.contains(&GameId::new(runner, app).key());
        match &game.kind {
            ImportKind::Windows { exe, .. } | ImportKind::Native { exe, .. } => {
                self.programs.contains(&exe.display().to_string())
            }
            ImportKind::Emulated { rom, .. } => self.roms.contains(&rom.display().to_string()),
            ImportKind::Steam { app_id, .. } => id(Runner::Steam, app_id),
            ImportKind::StoreGame {
                service,
                service_id,
            } => service_runner(service).is_some_and(|r| id(r, service_id)),
            ImportKind::Skipped { .. } => false,
        }
    }
}

/// Add an app, or find the one already added for `exe`.
async fn add_app(
    store: &SideloadStore,
    title: &str,
    exe: &Path,
    platform: SideloadPlatform,
    args: Option<String>,
    working_dir: Option<&Path>,
) -> Result<GameId> {
    let exe_text = exe.display().to_string();
    if let Some(existing) = store
        .games()
        .into_iter()
        .find(|g| g.install.as_ref().is_some_and(|i| i.executable == exe_text))
    {
        return Ok(existing.id());
    }
    store
        .add_app(SideloadApp {
            title: title.to_string(),
            executable: Some(exe.to_path_buf()),
            platform,
            install_folder: working_dir.map(Path::to_path_buf),
            launcher_args: args.map(|a| app_args(platform, &a)).unwrap_or_default(),
            ..Default::default()
        })
        .await
}

/// The imported launchers keep arguments in POSIX quoting, and Irori splits
/// a Windows app's with Windows rules, so a Windows app's are written again
/// in Windows quoting: the game gets the same arguments it got there.
fn app_args(platform: SideloadPlatform, args: &str) -> String {
    if platform != SideloadPlatform::Windows {
        return args.to_string();
    }
    irori_core::cmd_spec::split_args(args)
        .iter()
        .map(|a| {
            if !a.is_empty() && !a.contains([' ', '\t', '"']) {
                a.clone()
            } else {
                irori_core::cmd_spec::windows_arg(a)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Lutris's pre-launch and post-exit commands: one Irori runs alongside the
/// game becomes a program started with it, and one the game waits for, or
/// one run after it, the game's script when it is a bare file (Irori's
/// scripts take no arguments). What the game already has in Irori wins.
fn apply_commands(backend: &Backend, id: &GameId, commands: &lutris_import::LaunchCommands) {
    let settings = backend.settings.game(id);
    let bare = |command: &str| irori_core::cmd_spec::split_args(command).len() == 1;
    let mut programs = settings.launch_programs.clone();
    if let Some(command) = &commands.prelaunch {
        if commands.prelaunch_wait && bare(command) {
            if settings.before_launch_script_path.is_empty() {
                backend.settings.set_game_value(
                    id,
                    "beforeLaunchScriptPath",
                    Some(Value::String(command.trim().to_string())),
                );
            }
        } else if let Some(program) = program_of(command)
            && !programs.iter().any(|p| p.path == program.path)
        {
            programs.push(program);
        }
    }
    if programs != settings.launch_programs {
        backend.settings.set_game_value(
            id,
            "iroriLaunchPrograms",
            serde_json::to_value(&programs).ok(),
        );
    }
    if let Some(command) = &commands.postexit
        && bare(command)
        && settings.after_launch_script_path.is_empty()
    {
        backend.settings.set_game_value(
            id,
            "afterLaunchScriptPath",
            Some(Value::String(command.trim().to_string())),
        );
    }
}

/// A Lutris command line as a program started with the game.
fn program_of(command: &str) -> Option<irori_settings_schema::LaunchProgram> {
    let mut parts = irori_core::cmd_spec::split_args(command);
    if parts.is_empty() {
        return None;
    }
    let path = parts.remove(0);
    Some(irori_settings_schema::LaunchProgram {
        path,
        args: parts
            .iter()
            .map(|a| irori_core::cmd_spec::shell_quote(a))
            .collect::<Vec<_>>()
            .join(" "),
        ..Default::default()
    })
}

fn set_env(backend: &Backend, id: &GameId, env: &std::collections::BTreeMap<String, String>) {
    if env.is_empty() {
        return;
    }
    let vars: Vec<Value> = env
        .iter()
        .map(|(k, v)| serde_json::json!({"key": k, "value": v}))
        .collect();
    backend
        .settings
        .set_game_value(id, "enviromentOptions", Some(Value::Array(vars)));
}

pub(crate) struct ImportedUserData<'a> {
    pub favourite: bool,
    pub hidden: bool,
    pub categories: &'a [String],
    pub playtime_minutes: u64,
    pub last_played: Option<&'a str>,
    pub cover: Option<&'a Path>,
}

pub(crate) fn apply_imported_user_data(
    backend: &Backend,
    id: &GameId,
    data: ImportedUserData<'_>,
    summary: &mut LutrisSummary,
) {
    let key = id.key();
    if data.favourite {
        summary.favourites += 1;
    }
    summary.categories += data.categories.len();
    if data.playtime_minutes > 0 {
        summary.playtime_games += 1;
    }
    backend.userdata.update(Some(id), |d| {
        if data.favourite {
            d.favourites.insert(key.clone());
        }
        if data.hidden {
            d.hidden.insert(key.clone());
        }
        for category in data.categories {
            d.categories
                .entry(category.clone())
                .or_default()
                .insert(key.clone());
        }
        if data.playtime_minutes > 0 || data.last_played.is_some() {
            let rec = d.playtime.entry(key.clone()).or_default();
            // Keep the larger total: playing in both launchers isn't double counted.
            rec.total_minutes = rec.total_minutes.max(data.playtime_minutes);
            if let Some(last) = data.last_played
                && rec.last_played.as_deref().is_none_or(|l| l < last)
            {
                rec.last_played = Some(last.to_string());
            }
        }
        if let Some(cover) = data.cover {
            let o = d
                .overrides
                .entry(key.clone())
                .or_insert_with(GameOverrides::default);
            if o.art_cover.is_none() {
                o.art_cover = Some(format!("file://{}", cover.display()));
            }
        }
    });
}

#[cfg(feature = "store-emulation")]
mod emulated;
#[cfg(test)]
mod tests;
