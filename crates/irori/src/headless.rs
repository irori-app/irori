//! Command-line operations that run without a window: `irori <command>`.
//! Useful for scripts, SSH sessions and troubleshooting.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::util::{format_bytes, format_duration};
use irori_core::{
    GameId, GameInfo, InstallInfoQuery, InstallPlatform, InstallRequest, RemoveArgs, Runner,
};
use irori_services::{Backend, DownloadState};

mod addons;

pub const COMMANDS: &[&str] = &[
    "import-heroic",
    "import-lutris",
    "import-bottles",
    "import-faugus",
    "import-playnite",
    "import-steam-collections",
    "list",
    "refresh",
    "info",
    "playtime",
    "install",
    "uninstall",
    "accounts",
    "sunshine-sync",
    "steam-shortcuts",
    "displays",
    "pack",
    "ext",
];

pub const HELP: &str = "Commands (run without opening a window):
  irori accounts                      Show which stores are logged in
  irori import-heroic                 Import accounts, installs and settings from Heroic
  irori import-lutris                 Import games, categories and playtime from Lutris
  irori import-bottles                Import the programs of every Bottles bottle
  irori import-faugus                 Import the games of Faugus Launcher
  irori import-playnite               Import the games and playtime of Playnite (Windows)
  irori import-steam-collections      Import favourites and manual collections from Steam
  irori refresh                       Refresh every store's library
  irori <pack|ext> submit ZIP RELEASE.json PREVIEW.png [--confirm DIGEST --output FILE]
  irori <pack|ext> withdraw ID VERSION REASON [--confirm DIGEST --output FILE]
                                      Review first, then write the exact review packet
  irori list [--installed]            List the library
  irori list --json [--include-clients]
                                      Installed games as JSON: folders, programs,
                                      Wine prefixes, builds and local art paths
                                      (--include-clients adds Steam and other
                                      launchers' games)
  irori info <runner>/<app> [--platform windows|linux]
                                      Show download size, languages, DLCs and builds
  irori playtime <runner>/<app>       Show recorded playtime (and GOG's server total)
  irori install <runner>/<app> [--path DIR] [--platform windows|linux]
                                      Install a game (Ctrl+C stops; run again to resume)
  irori uninstall <runner>/<app> [--keep-files]
                                      Uninstall a game, or discard a stopped install
  irori sunshine-sync [--remove]      Bring Irori's games in Sunshine up to date
                                      (--remove: take them out of Sunshine)
  irori steam-shortcuts [--remove] [<runner>/<app>...]
                                      Bring Irori's Steam shortcuts up to date for every
                                      installed game, or the games named (Steam must be
                                      closed; --remove: take them out of Steam)
  irori displays [--json]             Show the displays: modes, HDR and VRR (--json:
                                      for other tools)
  irori pack new <dir> [--code] [--name NAME] [--id ID | --draft] [--author AUTHOR]
                                      Create a shareable v2 pack (JSON or TypeScript --code) or draft
  irori pack check <dir|zip> [--fix] [--hub] [--json]
                                      Validate a pack folder or .irori-pack.zip archive
  irori pack build <dir> [--output FILE]
                                      Validate under HubStrict and build a .irori-pack.zip
  irori ext doctor [--probe] [--json]
  irori ext capabilities [--json]
  irori ext new <dir> [--kind general|ui-slot|store-adapter|collection|artwork]
  irori ext test <dir|zip> [--event NAME] [--input FILE] [--responses FILE] [--scenario normal|empty|unavailable|denied] [--now-ms N] [--json]
  irori ext check <dir|zip> [--hub] [--json]
                                      Validate an extension folder or .irori-ext.zip archive
  irori ext build <dir> [--output FILE]
                                      Validate under strict Hub rules and build .irori-ext.zip";

/// Parsed options for `irori list`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct ListArgs {
    installed: bool,
    json: bool,
    include_clients: bool,
}

fn parse_list_args(args: &[String]) -> std::result::Result<ListArgs, String> {
    let mut opts = ListArgs::default();
    for arg in args {
        match arg.as_str() {
            "--installed" => opts.installed = true,
            "--json" => opts.json = true,
            "--include-clients" => opts.include_clients = true,
            a if a.starts_with('-') => return Err(format!("unknown option '{a}'")),
            a => return Err(format!("unexpected argument '{a}'")),
        }
    }
    Ok(opts)
}

/// Whether this headless command needs decrypted credentials from the OS
/// keyring. Read-only commands stay off the keyring so external tools and
/// scripts never trigger desktop unlock prompts.
pub fn needs_os_keyring(args: &[String]) -> bool {
    match args.first().map(String::as_str) {
        Some("list" | "displays" | "pack" | "ext") => false,
        Some("playtime") => parse_id(args.get(1)).is_ok_and(|id| id.runner == Runner::Gog),
        _ => true,
    }
}

/// Run a headless command. Returns the process exit code.
pub fn run(args: &[String]) -> Result<i32> {
    if args.first().map(String::as_str) == Some("pack") {
        let out = addons::run_pack_command(&args[1..])?;
        if !out.stdout.is_empty() {
            print!("{}", out.stdout);
        }
        if !out.stderr.is_empty() {
            eprint!("{}", out.stderr);
        }
        return Ok(out.exit_code);
    }
    if args.first().map(String::as_str) == Some("ext") {
        let out = addons::run_ext_command(&args[1..])?;
        if !out.stdout.is_empty() {
            print!("{}", out.stdout);
        }
        if !out.stderr.is_empty() {
            eprint!("{}", out.stderr);
        }
        return Ok(out.exit_code);
    }
    if args.first().map(String::as_str) == Some("displays") {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let report = rt.block_on(irori_services::displays::probe());
        if args.iter().any(|a| a == "--json") {
            println!("{}", displays_json(&report)?);
        } else {
            print!("{}", irori_services::displays::format(&report));
        }
        return Ok(0);
    }
    let list_args = if args.first().map(String::as_str) == Some("list") {
        match parse_list_args(&args[1..]) {
            Ok(parsed) => Some(parsed),
            Err(msg) => {
                eprintln!("irori list: {msg}");
                return Ok(2);
            }
        }
    } else {
        None
    };
    let backend = Backend::start_headless(crate::stores::build)?;
    crate::register_service_satellites(&backend);
    let rt = backend.runtime();
    rt.block_on(async {
        wait_for_stores(&backend).await;
        match args[0].as_str() {
            "accounts" => accounts(&backend),
            "import-heroic" => Box::pin(import_heroic(&backend)).await,
            "import-lutris" | "import-bottles" | "import-faugus" | "import-playnite" => {
                Box::pin(import_launcher(&backend, args[0].as_str())).await
            }
            "import-steam-collections" => {
                #[cfg(feature = "store-steam")]
                {
                    let steam = crate::stores::STEAM
                        .get()
                        .cloned()
                        .context("Steam store is not available")?;
                    let s =
                        Box::pin(crate::steam_collections::import(&backend, &steam, false)).await?;
                    if !s.known {
                        println!("No readable Steam collections were found on this computer.");
                    } else if s.favourites_added + s.collections_added + s.collections_extended == 0
                    {
                        println!("Already up to date.");
                    } else {
                        println!(
                            "Imported {} favourites, {} new collections, {} updated collections",
                            s.favourites_added, s.collections_added, s.collections_extended
                        );
                    }
                    if s.collections_skipped > 0 {
                        println!(
                            "Skipped {} collections whose names are used by smart categories",
                            s.collections_skipped
                        );
                    }
                    if s.unlisted_favourites > 0 {
                        println!(
                            "{} Steam favourites are not currently in Irori's library",
                            s.unlisted_favourites
                        );
                    }
                    Ok(0)
                }
                #[cfg(not(feature = "store-steam"))]
                {
                    bail!("Steam store is not compiled in this build")
                }
            }
            "refresh" => {
                Box::pin(backend.refresh_all(false)).await;
                println!("{} games", backend.library().len());
                Ok(0)
            }
            "list" => {
                let opts = list_args.unwrap_or_default();
                if opts.json {
                    let export = Box::pin(crate::export::collect(
                        &backend,
                        crate::export::CollectOptions {
                            include_clients: opts.include_clients,
                        },
                    ))
                    .await;
                    println!("{}", serde_json::to_string_pretty(&export)?);
                    Ok(0)
                } else {
                    list(&backend, opts.installed)
                }
            }
            #[cfg(feature = "services-media-tuning")]
            "sunshine-sync" => {
                use irori_services_media_tuning::MediaTuningServiceExt as _;
                let r = if args.iter().any(|a| a == "--remove") {
                    Box::pin(backend.remove_from_sunshine()).await?
                } else {
                    Box::pin(backend.sync_sunshine()).await?
                };
                println!(
                    "Sunshine: {} added, {} updated, {} removed",
                    r.added, r.updated, r.removed
                );
                r.failed.iter().for_each(|line| eprintln!("  {line}"));
                Ok(i32::from(!r.failed.is_empty()))
            }
            #[cfg(not(feature = "services-media-tuning"))]
            "sunshine-sync" => bail!("Sunshine sync is not compiled in this build"),
            "steam-shortcuts" => Box::pin(steam_shortcuts(&backend, &args[1..])).await,
            "info" => Box::pin(info(&backend, &args[1..])).await,
            "playtime" => Box::pin(playtime(&backend, &args[1..])).await,
            "install" => Box::pin(install(&backend, &args[1..])).await,
            "uninstall" => Box::pin(uninstall(&backend, &args[1..])).await,
            other => bail!("unknown command {other}"),
        }
    })
}

/// The display report for other tools, with a version they can check:
/// fields are added over time, never renamed or removed.
fn displays_json(report: &irori_services::displays::DisplayReport) -> Result<String> {
    let mut value = serde_json::to_value(report)?;
    if let Some(map) = value.as_object_mut() {
        map.insert("version".into(), 1.into());
    }
    Ok(serde_json::to_string_pretty(&value)?)
}

/// How long headless commands wait for every store to finish loading from
/// disk. Exceeds `KEYRING_WAIT` (30 s in `irori-secrets`) so a cold Secret
/// Service unlock prompt can finish before CLI commands inspect the library.
const STORE_INIT_TIMEOUT: Duration = Duration::from_secs(35);

/// Stores initialise in the background at startup; wait until every store
/// has finished loading and the initial library snapshot is built.
async fn wait_for_stores(backend: &Backend) {
    let timed_out = !backend.wait_until_stores_ready(STORE_INIT_TIMEOUT).await;
    let errors = backend.store_init_errors();
    for warning in store_init_warnings(timed_out, &errors) {
        eprintln!("{warning}");
    }
}

fn store_init_warnings(timed_out: bool, errors: &[(Runner, String)]) -> Vec<String> {
    let mut warnings = Vec::new();
    if timed_out {
        warnings.push(
            "Warning: timed out waiting for every store to finish loading; the library may be incomplete"
                .to_string(),
        );
    }
    for (runner, error) in errors {
        warnings.push(format!(
            "Warning: {} failed to load ({error}); its games may be missing",
            runner.store_name()
        ));
    }
    warnings
}

fn parse_id(s: Option<&String>) -> Result<GameId> {
    let s = s.context("missing <runner>/<app>")?;
    let (r, app) = s.split_once('/').context("expected <runner>/<app>")?;
    let runner = Runner::from_id(r).with_context(|| format!("unknown runner {r}"))?;
    Ok(GameId::new(runner, app))
}

fn flag_value<'a>(args: &'a [String], name: &str) -> Option<&'a String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
}

/// `--remove` and the games named, from `steam-shortcuts`' arguments.
fn steam_shortcut_args(args: &[String]) -> Result<(bool, Vec<GameId>)> {
    let mut remove = false;
    let mut games = Vec::new();
    for arg in args {
        match arg.as_str() {
            "--remove" => remove = true,
            a if a.starts_with('-') => bail!("unknown option {a}"),
            _ => games.push(parse_id(Some(arg))?),
        }
    }
    Ok((remove, games))
}

/// The games a full sync gives a Steam shortcut: installed ones that Steam
/// doesn't list itself, without DLCs and without hidden games while they
/// are locked.
fn steam_shortcut_games<'a>(
    games: impl IntoIterator<Item = &'a Arc<GameInfo>>,
    concealed: impl Fn(&GameId) -> bool,
) -> Vec<Arc<GameInfo>> {
    games
        .into_iter()
        .filter(|g| g.is_installed && !g.is_dlc && g.runner() != Runner::Steam)
        .filter(|g| !concealed(&g.id()))
        .cloned()
        .collect()
}

/// `steam-shortcuts`: bring Irori's Steam shortcuts up to date for every
/// installed game (removing those of games that left the library), or for
/// the games named; with `--remove`, take them out of Steam.
async fn steam_shortcuts(backend: &Backend, args: &[String]) -> Result<i32> {
    use irori_extras::shortcuts;
    let (remove, picked) = steam_shortcut_args(args)?;
    let app = backend.settings.app();
    let report = if remove {
        let ids: Option<HashSet<GameId>> =
            (!picked.is_empty()).then(|| picked.into_iter().collect());
        shortcuts::remove_from_steam(ids.as_ref(), &app).await?
    } else if picked.is_empty() {
        let library = backend.library();
        let games = steam_shortcut_games(library.all_games(), |id| backend.concealed(id));
        let known: HashSet<GameId> = library.all_games().map(|g| g.id()).collect();
        let suppressed = backend.boot_guard.is_suppressed() || backend.ext_host.is_suppressed();
        let pending = backend.stores_registry().pending_consent_extensions();
        // A store that is signed out lists fewer games; its shortcuts stay.
        let listing: HashSet<Runner> = backend
            .stores()
            .into_iter()
            .filter(|s| !s.descriptor().capabilities.has_account || s.user().is_some())
            .map(|s| s.runner())
            .collect();
        let gone = |id: &GameId| {
            !shortcuts::steam::sync::is_protected_extension_game(id, suppressed, &pending)
                && !known.contains(id)
                && listing.contains(&id.runner)
        };
        shortcuts::sync_steam(&games, Some(&gone), &app).await?
    } else {
        let games = picked
            .iter()
            .map(|id| {
                backend
                    .game(id)
                    .with_context(|| format!("{id} isn't in your library"))
            })
            .collect::<Result<Vec<_>>>()?;
        shortcuts::sync_steam(&games, None, &app).await?
    };
    println!(
        "Steam: {} added, {} updated, {} removed",
        report.added, report.updated, report.removed
    );
    for line in &report.errors {
        eprintln!("  {line}");
    }
    Ok(i32::from(!report.errors.is_empty()))
}

fn accounts(backend: &Backend) -> Result<i32> {
    for store in backend.stores() {
        let runner = store.runner();
        let name = runner.store_name();
        let accounts = store.accounts();
        if accounts.is_empty() || !store.descriptor().capabilities.has_account {
            let state = store.user().map_or_else(
                || "not logged in".into(),
                |u| format!("logged in as {}", u.display_name),
            );
            println!(
                "{name:<16} {state} ({} games)",
                backend.library().count(&runner)
            );
            continue;
        }
        for a in accounts {
            let state = if a.expired.is_some() {
                format!("{} must log in again", a.display_name)
            } else if a.signed_in {
                format!("logged in as {}", a.display_name)
            } else {
                format!("{} logged out", a.display_name)
            };
            let count = if a.signed_in {
                format!("{} games", a.games)
            } else {
                format!("{} installed", a.installed)
            };
            println!("{name:<16} {state} ({count})");
        }
    }
    Ok(0)
}

async fn import_heroic(backend: &Backend) -> Result<i32> {
    let dir =
        irori_core::paths::heroic_config_dir().context("No Heroic configuration was found")?;
    println!("Importing from {}", dir.display());
    let imports = crate::stores::HEROIC_IMPORTS;
    for &(name, import) in imports {
        let d = dir.clone();
        match irori_core::task::spawn_blocking(move || import(&d)).await? {
            Ok(()) => println!("✓ {name}"),
            Err(e) => println!("✗ {name}: {e:#}"),
        }
    }
    for store in backend.stores() {
        store.init().await?;
    }
    let mut summary = irori_ui::hooks::ImportSummary::default();
    Box::pin(irori_import_dialogs::heroic_import::apply_launcher_data(
        backend,
        &dir,
        &mut summary,
    ))
    .await?;
    println!(
        "Settings for {} games, {} favourites, {} categories",
        summary.games_with_settings, summary.favourites, summary.categories
    );
    backend.refresh_all(false).await;
    accounts(backend)
}

/// Run a launcher import (`import-lutris`, `import-bottles`, `import-faugus`,
/// or `import-playnite`) and print its terminal summary.
async fn import_launcher(backend: &Backend, cmd: &str) -> Result<i32> {
    let sideload = crate::stores::SIDELOAD.get().cloned();
    let (launcher, s) = match cmd {
        "import-lutris" => ("Lutris", {
            #[cfg(feature = "store-emulation")]
            let emu = crate::stores::EMULATION.get().cloned();
            #[cfg(not(feature = "store-emulation"))]
            let emu = None;
            crate::lutris::import(backend, sideload, emu).await?
        }),
        "import-bottles" => (
            "Bottles",
            crate::lutris::import_bottles(backend, sideload).await?,
        ),
        "import-faugus" => (
            "Faugus Launcher",
            crate::lutris::import_faugus(backend, sideload).await?,
        ),
        _ => (
            "Playnite",
            crate::playnite::import(backend, sideload).await?,
        ),
    };
    if cmd == "import-lutris" {
        println!(
            "{} games in Lutris: {} imported, {} already in Irori",
            s.found, s.imported, s.matched
        );
        println!(
            "{} favourites, {} category entries, playtime for {} games",
            s.favourites, s.categories, s.playtime_games
        );
    } else {
        println!("{} games in {launcher}: {} imported", s.found, s.imported);
        if s.matched > 0 {
            println!("{} already in Irori", s.matched);
        }
        if s.favourites + s.categories + s.playtime_games > 0 {
            println!(
                "{} favourites, {} category entries, playtime for {} games",
                s.favourites, s.categories, s.playtime_games
            );
        }
    }
    for (title, store) in &s.store_games {
        println!("→ {title}: log in to {store} in Irori to see it");
    }
    for (title, build) in &s.wine_missing {
        println!("! {title}: Wine build {build} isn't installed; it uses your default build");
    }
    for skip in &s.skipped {
        match &skip.detail {
            Some(d) => println!("✗ {}: {} ({d})", skip.title, skip.reason),
            None => println!("✗ {}: {}", skip.title, skip.reason),
        }
    }
    for w in &s.warnings {
        println!("! {w}");
    }
    Ok(0)
}

/// Library games shown by `irori list`: optionally only installed ones,
/// always omitting hidden games whether or not a PIN is set.
fn list_games<'a>(
    games: impl IntoIterator<Item = &'a Arc<GameInfo>>,
    installed_only: bool,
    hidden: &BTreeSet<String>,
) -> Vec<Arc<GameInfo>> {
    games
        .into_iter()
        .filter(|g| !installed_only || g.is_installed)
        .filter(|g| !hidden.contains(&g.id().key()))
        .cloned()
        .collect()
}

fn list(backend: &Backend, installed_only: bool) -> Result<i32> {
    let library = backend.library();
    let user = backend.userdata.snapshot();
    for g in list_games(&library.games, installed_only, &user.hidden) {
        let state = match &g.install {
            Some(i) if g.is_installed => format!("installed {} {}", i.platform, i.install_size),
            _ => String::new(),
        };
        println!(
            "{:<10} {:<28} {:<40} {state}",
            g.runner().short_name(),
            g.app_name,
            g.title
        );
    }
    Ok(0)
}

async fn info(backend: &Backend, args: &[String]) -> Result<i32> {
    let id = parse_id(args.first())?;
    let store = backend.store(&id.runner).context("store not available")?;
    let platform = flag_value(args, "--platform")
        .and_then(|p| InstallPlatform::parse(p))
        .unwrap_or_default();
    let i = store
        .install_info(&id.app_name, platform, &InstallInfoQuery::default())
        .await?;
    println!("{} ({platform})", i.title);
    println!("  download   {}", format_bytes(i.download_size));
    println!("  on disk    {}", format_bytes(i.disk_size));
    println!("  version    {}", i.version.unwrap_or_default());
    println!("  languages  {}", i.languages.join(", "));
    println!("  native     {}", i.is_native);
    for d in &i.dlcs {
        println!("  dlc        {} ({})", d.title, d.app_name);
    }
    for b in i.builds.iter().take(5) {
        println!("  build      {} {} {}", b.build_id, b.version_name, b.date);
    }
    if !i.branches.is_empty() {
        println!("  branches   {}", i.branches.join(", "));
    }
    if !i.dependencies.is_empty() {
        println!("  requires   {}", i.dependencies.join(", "));
    }
    Ok(0)
}

async fn playtime(backend: &Backend, args: &[String]) -> Result<i32> {
    let id = parse_id(args.first())?;
    let user = backend.userdata.snapshot();
    let rec = user.playtime.get(&id.key()).cloned().unwrap_or_default();
    println!(
        "Irori:  {} min (last played {})",
        rec.total_minutes,
        rec.last_played.as_deref().unwrap_or("never")
    );
    #[cfg(feature = "store-gog")]
    if id.runner == Runner::Gog
        && let Some(gog) = crate::stores::GOG.get()
    {
        match gog.store_for(&id.app_name).gog_playtime(&id.app_name).await {
            Some(m) => println!("GOG:    {m} min"),
            None => println!("GOG:    unavailable"),
        }
    }
    Ok(0)
}

async fn install(backend: &Backend, args: &[String]) -> Result<i32> {
    let id = parse_id(args.first())?;
    let game = backend
        .game(&id)
        .with_context(|| format!("{id} is not in the library"))?;
    if game.is_installed {
        bail!("{} is already installed", game.title);
    }
    let store = backend.store(&id.runner).context("store not available")?;
    let platform = flag_value(args, "--platform")
        .and_then(|p| InstallPlatform::parse(p))
        .unwrap_or_else(|| {
            if game.platforms.contains(&InstallPlatform::Linux) {
                InstallPlatform::Linux
            } else {
                InstallPlatform::Windows
            }
        });
    let info = store
        .install_info(&id.app_name, platform, &InstallInfoQuery::default())
        .await?;
    let path = flag_value(args, "--path")
        .map(|p| irori_core::paths::expand_home(p))
        .or_else(|| {
            info.default_install_dir
                .clone()
                .filter(|p| !p.as_os_str().is_empty())
        })
        .unwrap_or_else(|| {
            irori_core::paths::expand_home(&backend.settings.app().install_folder(&id.runner))
        });
    println!(
        "Installing {} ({platform}) to {} — download {}, on disk {}",
        game.title,
        path.display(),
        format_bytes(info.download_size),
        format_bytes(info.disk_size)
    );
    let request = InstallRequest {
        path,
        platform,
        language: preferred_language(&info.languages, &backend.settings.app().ui_language),
        dependencies: info.dependencies.clone(),
        ..Default::default()
    };
    backend.enqueue_install(id.clone(), game.title.clone(), request, info.download_size);

    let stop = tokio::signal::ctrl_c();
    tokio::pin!(stop);
    let mut stopped = false;
    loop {
        tokio::select! {
            _ = &mut stop, if !stopped => {
                println!("\nStopping (run the same command to resume)…");
                backend.cancel_download(&id, true);
                stopped = true;
            }
            _ = tokio::time::sleep(Duration::from_millis(1000)) => {}
        }
        if let Some(s) = backend.statuses.get(&id)
            && let Some(p) = s.progress
        {
            print!(
                "\r{} {:>5.1}%  {} / {}  {}/s  eta {}      ",
                progress_label(s.kind, &p),
                p.percent.unwrap_or(0.0),
                format_bytes(p.bytes_done.unwrap_or(0)),
                format_bytes(p.bytes_total.unwrap_or(info.download_size)),
                format_bytes(p.download_speed.unwrap_or(0)),
                format_duration(p.eta_secs.unwrap_or(0)),
            );
            use std::io::Write as _;
            let _ = std::io::stdout().flush();
        }
        if !backend.is_queued(&id) {
            break;
        }
    }
    let finished = backend
        .downloads()
        .finished
        .into_iter()
        .find(|i| i.id == id);
    println!();
    match finished.map(|i| (i.state, i.error)) {
        Some((DownloadState::Done, _)) => {
            println!("Installed.");
            Ok(0)
        }
        Some((DownloadState::Canceled, _)) => {
            println!("Stopped. Partial files kept.");
            Ok(130)
        }
        Some((_, err)) => {
            println!("Failed: {}", err.unwrap_or_default());
            Ok(1)
        }
        None => Ok(1),
    }
}

async fn uninstall(backend: &Backend, args: &[String]) -> Result<i32> {
    let id = parse_id(args.first())?;
    let keep = args.iter().any(|a| a == "--keep-files");
    let installed = backend.game(&id).is_some_and(|g| g.is_installed);
    let remove = RemoveArgs {
        delete_files: !keep,
        ..Default::default()
    };
    if installed {
        backend.uninstall(&id, remove).await?;
    } else {
        // A stopped install: discard its partial download.
        let store = backend.store(&id.runner).context("store not available")?;
        store.uninstall(&id.app_name, remove).await?;
    }
    println!("Done.");
    Ok(0)
}

/// Label shown beside CLI download progress; never stays on "Queued" once
/// bytes are actively arriving.
fn progress_label(kind: irori_core::StatusKind, p: &irori_core::InstallProgress) -> &'static str {
    if kind == irori_core::StatusKind::Queued && p.bytes_done.unwrap_or(0) > 0 {
        "Downloading"
    } else {
        kind.label()
    }
}

/// The game language matching the interface language (`de` → `de-DE`),
/// else English, else the store's first.
fn preferred_language(languages: &[String], ui: &str) -> Option<String> {
    let base = |s: &str| s.split(['-', '_']).next().unwrap_or(s).to_ascii_lowercase();
    let want = base(ui);
    languages
        .iter()
        .find(|l| base(l) == want)
        .or_else(|| languages.iter().find(|l| l.eq_ignore_ascii_case("en-US")))
        .or_else(|| languages.iter().find(|l| base(l) == "en"))
        .or_else(|| languages.first())
        .cloned()
}

#[cfg(test)]
mod tests;
