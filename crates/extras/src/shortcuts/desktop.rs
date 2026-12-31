//! freedesktop `.desktop` entries: per-game launchers on the desktop and in
//! the application menu, the `x-scheme-handler/irori` URL handler, and the
//! handler that opens Windows programs with Irori.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use irori_core::{CommandSpec, GameId, GameInfo, Paths};
use irori_core_io::host;
use irori_core_io::process::{self, RunOptions};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use super::LauncherCommand;
use crate::util;

/// Key in Irori's entries that identifies the game (`runner/app_name`).
const GAME_KEY: &str = "X-Irori-Game";
/// File name of the Nexus Mods (`nxm://`) handler entry.
pub const NXM_HANDLER_FILE: &str = "irori-nxm.desktop";
/// File name of the URL handler entry.
pub const URL_HANDLER_FILE: &str = "irori-url-handler.desktop";
/// File name of the entry that opens Windows programs.
pub const WINDOWS_FILES_HANDLER_FILE: &str = "irori-windows-files.desktop";
/// The MIME types of the files in `irori_runtime::windows_file::EXTENSIONS`.
/// shared-mime-info names `.exe` files `application/x-msdownload` (older
/// releases `application/x-ms-dos-executable`) by their name, and
/// `application/vnd.microsoft.portable-executable` by their content.
pub const WINDOWS_FILE_TYPES: &[&str] = &[
    "application/x-msdownload",
    "application/x-ms-dos-executable",
    "application/vnd.microsoft.portable-executable",
    "application/x-msi",
    "application/x-bat",
    "text/x-ms-regedit",
];

/// Host `~/.local/share/applications` (escapes Flatpak's sandboxed
/// `XDG_DATA_HOME` so entries appear in the desktop application menu).
pub fn applications_dir() -> PathBuf {
    host::host_applications_dir()
}

/// The XDG desktop directory, when the user has one.
pub fn desktop_dir() -> Option<PathBuf> {
    dirs::desktop_dir()
}

/// Stable menu entry path of a game (independent of its title).
pub fn menu_file(id: &GameId) -> PathBuf {
    applications_dir().join(format!(
        "irori-{}-{}.desktop",
        id.runner.id(),
        irori_core::paths::sanitize(&id.app_name).replace(' ', "_")
    ))
}

/// Quote one `Exec` argument per the Desktop Entry spec, then apply the
/// string-value escaping (`\` → `\\`) and field-code escaping (`%` → `%%`).
pub fn exec_arg(arg: &str) -> String {
    const RESERVED: &[char] = &[
        ' ', '\t', '\n', '"', '\'', '\\', '>', '<', '~', '|', '&', ';', '$', '*', '?', '#', '(',
        ')', '`',
    ];
    let quoted = if arg.is_empty() || arg.contains(RESERVED) {
        let mut s = String::from("\"");
        for c in arg.chars() {
            if matches!(c, '"' | '`' | '$' | '\\') {
                s.push('\\');
            }
            s.push(c);
        }
        s.push('"');
        s
    } else {
        arg.to_string()
    };
    quoted.replace('\\', "\\\\").replace('%', "%%")
}

/// Escape a `string`/`localestring` value (`Name`, `Icon`, …).
pub fn escape_value(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

/// Content of a game launcher entry.
pub fn game_entry(game: &GameInfo, launcher: &LauncherCommand, icon: Option<&Path>) -> String {
    let id = game.id();
    let exec: Vec<String> = launcher
        .launch_args(&id)
        .iter()
        .map(|a| exec_arg(a))
        .collect();
    let mut s = String::from("[Desktop Entry]\n");
    s.push_str("Type=Application\nVersion=1.0\n");
    s.push_str(&format!("Name={}\n", escape_value(&game.title)));
    let verb = if super::client_of(&id).is_some() {
        "Open"
    } else {
        "Play"
    };
    s.push_str(&format!(
        "Comment={verb} {} with Irori\n",
        escape_value(&game.title)
    ));
    s.push_str(&format!("Exec={}\n", exec.join(" ")));
    s.push_str(&format!(
        "Icon={}\n",
        icon.map(|p| escape_value(&p.to_string_lossy()))
            .unwrap_or_else(|| "applications-games".into())
    ));
    s.push_str("Terminal=false\nCategories=Game;\n");
    s.push_str(&format!(
        "{GAME_KEY}={}\n",
        escape_value(&super::launch_target(&id))
    ));
    s
}

/// Content of the `x-scheme-handler/nxm` entry.
pub fn nxm_handler_entry(launcher: &LauncherCommand) -> String {
    let mut exec: Vec<String> = std::iter::once(launcher.program.as_str())
        .chain(launcher.prefix_args.iter().map(String::as_str))
        .map(exec_arg)
        .collect();
    exec.push("%u".into());
    format!(
        "[Desktop Entry]\nType=Application\nName=Irori (Nexus Mods links)\nExec={}\nNoDisplay=true\nTerminal=false\nMimeType=x-scheme-handler/nxm;\n",
        exec.join(" ")
    )
}

/// Content of the `x-scheme-handler/irori` entry.
pub fn url_handler_entry(launcher: &LauncherCommand) -> String {
    let mut exec: Vec<String> = std::iter::once(launcher.program.as_str())
        .chain(launcher.prefix_args.iter().map(String::as_str))
        .map(exec_arg)
        .collect();
    exec.push("%u".into());
    format!(
        "[Desktop Entry]\nType=Application\nName=Irori\nExec={}\nTerminal=false\nNoDisplay=true\nMimeType=x-scheme-handler/irori;\n",
        exec.join(" ")
    )
}

/// Content of the entry that opens Windows programs with Irori.
pub fn windows_files_entry(launcher: &LauncherCommand) -> String {
    let mut exec: Vec<String> = std::iter::once(launcher.program.as_str())
        .chain(launcher.prefix_args.iter().map(String::as_str))
        .map(exec_arg)
        .collect();
    exec.push("%f".into());
    format!(
        "[Desktop Entry]\nType=Application\nName=Irori\nExec={}\nIcon=app.irori.Irori\nTerminal=false\nNoDisplay=true\nMimeType={};\n",
        exec.join(" "),
        WINDOWS_FILE_TYPES.join(";")
    )
}

/// The game an existing entry belongs to, if Irori wrote it.
fn entry_game(content: &str) -> Option<&str> {
    content
        .lines()
        .find_map(|l| l.strip_prefix(GAME_KEY)?.strip_prefix('='))
        .map(str::trim)
}

/// Shortcut files written per game, so they are found again after a rename.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Manifest {
    games: BTreeMap<String, Vec<PathBuf>>,
}

static MANIFEST_LOCK: Mutex<()> = Mutex::const_new(());

fn manifest_file() -> PathBuf {
    Paths::get().state_dir().join("shortcuts.json")
}

async fn read_manifest() -> Manifest {
    match tokio::fs::read(manifest_file()).await {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => Manifest::default(),
    }
}

async fn write_manifest(m: &Manifest) -> Result<()> {
    util::write_atomic(&manifest_file(), &serde_json::to_vec_pretty(m)?).await
}

/// Where the desktop file goes: `<Desktop>/<title>.desktop`, or
/// `<title> (<store>).desktop` when another game already uses that name.
async fn desktop_target(dir: &Path, game: &GameInfo) -> PathBuf {
    let base = match util::sanitize_filename(&game.title) {
        s if s.is_empty() => format!("{}-{}", game.runner().id(), game.app_name),
        s => s,
    };
    let target = super::launch_target(&game.id());
    let plain = dir.join(format!("{base}.desktop"));
    match tokio::fs::read_to_string(&plain).await {
        Err(_) => plain,
        Ok(content) if entry_game(&content) == Some(target.as_str()) => plain,
        Ok(_) => dir.join(format!("{} ({}).desktop", base, game.runner().short_name())),
    }
}

async fn write_entry(path: &Path, content: &str, executable: bool) -> Result<()> {
    util::write_atomic(path, content.as_bytes()).await?;
    #[cfg(not(unix))]
    let _ = executable;
    #[cfg(unix)]
    if executable {
        use std::os::unix::fs::PermissionsExt as _;
        tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .await
            .with_context(|| format!("making {} executable", path.display()))?;
    }
    Ok(())
}

/// Files created by [`create`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreatedEntries {
    pub desktop: Option<PathBuf>,
    pub menu: Option<PathBuf>,
}

/// Opportunistically refresh the desktop entry cache in `dir` on the host.
async fn refresh_desktop_database(dir: &Path) {
    let spec = host::preferred_command(CommandSpec::new("update-desktop-database").arg(dir)).await;
    match process::run(&spec, RunOptions::default()).await {
        Ok(r) if r.success() => {}
        Ok(r) => tracing::debug!("{spec} failed: {}", r.error_summary()),
        Err(e) => tracing::debug!("{spec} unavailable: {e:#}"),
    }
}

/// Write the requested entries for a game and record them.
pub async fn create(
    game: &GameInfo,
    launcher: &LauncherCommand,
    icon: Option<&Path>,
    desktop: bool,
    menu: bool,
) -> Result<CreatedEntries> {
    let content = game_entry(game, launcher, icon);
    let mut created = CreatedEntries::default();
    if menu {
        let path = menu_file(&game.id());
        write_entry(&path, &content, false).await?;
        created.menu = Some(path);
    }
    if desktop {
        let dir = desktop_dir().context("no desktop folder is configured (XDG_DESKTOP_DIR)")?;
        tokio::fs::create_dir_all(&dir)
            .await
            .with_context(|| format!("creating {}", dir.display()))?;
        let path = desktop_target(&dir, game).await;
        write_entry(&path, &content, true).await?;
        created.desktop = Some(path);
    }
    {
        let _guard = MANIFEST_LOCK.lock().await;
        let mut manifest = read_manifest().await;
        let files = manifest.games.entry(game.id().key()).or_default();
        for p in [&created.desktop, &created.menu].into_iter().flatten() {
            if !files.contains(p) {
                files.push(p.clone());
            }
        }
        write_manifest(&manifest).await?;
    }
    if created.menu.is_some() {
        refresh_desktop_database(&applications_dir()).await;
    }
    Ok(created)
}

/// Remove every entry Irori wrote for the game: recorded files, the stable
/// menu entry, and a desktop file under the current title that belongs to
/// the game. Returns the removed paths.
pub async fn remove(game: &GameInfo) -> Result<Vec<PathBuf>> {
    let id = game.id();
    let target = super::launch_target(&id);
    let apps_dir = applications_dir();
    let removed = {
        let _guard = MANIFEST_LOCK.lock().await;
        let mut manifest = read_manifest().await;
        let mut candidates = manifest.games.remove(&id.key()).unwrap_or_default();
        candidates.push(menu_file(&id));
        if let Some(dir) = desktop_dir() {
            candidates.push(desktop_target(&dir, game).await);
        }
        let mut removed = Vec::new();
        for path in candidates {
            let Ok(content) = tokio::fs::read_to_string(&path).await else {
                continue;
            };
            if entry_game(&content) != Some(target.as_str()) {
                continue;
            }
            match tokio::fs::remove_file(&path).await {
                Ok(()) => removed.push(path),
                Err(e) => tracing::warn!("removing {}: {e}", path.display()),
            }
        }
        write_manifest(&manifest).await?;
        removed
    };
    if removed.iter().any(|p| p.starts_with(&apps_dir)) {
        refresh_desktop_database(&apps_dir).await;
    }
    Ok(removed)
}

/// Whether a desktop or menu entry exists for the game.
pub async fn exists(game: &GameInfo) -> bool {
    let id = game.id();
    let manifest = read_manifest().await;
    let mut candidates = manifest.games.get(&id.key()).cloned().unwrap_or_default();
    candidates.push(menu_file(&id));
    if let Some(dir) = desktop_dir() {
        candidates.push(desktop_target(&dir, game).await);
    }
    for p in candidates {
        if tokio::fs::try_exists(&p).await.unwrap_or(false) {
            return true;
        }
    }
    false
}

/// Rewrite every existing `.desktop` entry owned by `game` among `candidates`
/// with the latest entry content (including its updated `Icon=`), preserving
/// executable bits on entries outside `apps_dir`. Never creates missing files.
pub(crate) async fn refresh_existing_in(
    candidates: &[PathBuf],
    apps_dir: &Path,
    game: &GameInfo,
    launcher: &LauncherCommand,
    icon: Option<&Path>,
) -> Result<usize> {
    let target = super::launch_target(&game.id());
    let expected = game_entry(game, launcher, icon);
    let mut seen = std::collections::HashSet::new();
    let mut updated = 0usize;
    for path in candidates {
        if !seen.insert(path.clone()) {
            continue;
        }
        let Ok(existing) = tokio::fs::read_to_string(path).await else {
            continue;
        };
        if entry_game(&existing) != Some(target.as_str()) {
            continue;
        }
        let executable = !path.starts_with(apps_dir);
        write_entry(path, &expected, executable).await?;
        updated += 1;
    }
    Ok(updated)
}

/// Update any existing desktop or application-menu shortcuts owned by `game`
/// (e.g. after customizing its icon). Never creates shortcuts that do not
/// already exist. Returns how many entries were rewritten.
pub async fn refresh_existing(
    game: &GameInfo,
    launcher: &LauncherCommand,
    icon: Option<&Path>,
) -> Result<usize> {
    let id = game.id();
    let apps_dir = applications_dir();
    let mut candidates = {
        let _guard = MANIFEST_LOCK.lock().await;
        read_manifest()
            .await
            .games
            .get(&id.key())
            .cloned()
            .unwrap_or_default()
    };
    candidates.push(menu_file(&id));
    if let Some(dir) = desktop_dir() {
        candidates.push(desktop_target(&dir, game).await);
    }
    let updated = refresh_existing_in(&candidates, &apps_dir, game, launcher, icon).await?;
    if updated > 0 && candidates.iter().any(|p| p.starts_with(&apps_dir)) {
        refresh_desktop_database(&apps_dir).await;
    }
    Ok(updated)
}

/// Install `irori-url-handler.desktop` and make Irori the default handler for
/// `irori://` URLs. Does nothing when the entry is already current. Missing
/// `xdg-mime` / `update-desktop-database` tools are tolerated.
pub async fn register_url_scheme(launcher: &LauncherCommand) -> Result<()> {
    let dir = applications_dir();
    let path = dir.join(URL_HANDLER_FILE);
    let content = url_handler_entry(launcher);
    if tokio::fs::read_to_string(&path).await.ok().as_deref() == Some(content.as_str()) {
        return Ok(());
    }
    write_entry(&path, &content, false).await?;
    let args = ["default", URL_HANDLER_FILE, "x-scheme-handler/irori"];
    let xdg_mime = host::command(CommandSpec::new("xdg-mime").args(args));
    match process::run(&xdg_mime, RunOptions::default()).await {
        Ok(r) if r.success() => {}
        Ok(r) => tracing::debug!("{xdg_mime} failed: {}", r.error_summary()),
        Err(e) => tracing::debug!("{xdg_mime} unavailable: {e:#}"),
    }
    refresh_desktop_database(&dir).await;
    Ok(())
}

/// Install `irori-windows-files.desktop` and make Irori the default program
/// for Windows programs, installers, batch and registry files, so a double
/// click in the file manager opens them in Irori. Replaces the user's
/// current choice (often Wine's own entry), so only on request.
pub async fn register_windows_files(launcher: &LauncherCommand) -> Result<()> {
    let dir = applications_dir();
    let path = dir.join(WINDOWS_FILES_HANDLER_FILE);
    write_entry(&path, &windows_files_entry(launcher), false).await?;
    let default = host::command(
        CommandSpec::new("xdg-mime")
            .args(["default", WINDOWS_FILES_HANDLER_FILE])
            .args(WINDOWS_FILE_TYPES.iter().copied()),
    );
    process::run(&default, RunOptions::default())
        .await
        .context("xdg-mime was not found")?
        .check()
        .context("the desktop did not accept Irori as the program for Windows files")?;
    refresh_desktop_database(&dir).await;
    Ok(())
}

/// Extract the `Exec=` value from a `.desktop` entry.
fn desktop_exec_line(content: &str) -> Option<&str> {
    content
        .lines()
        .find_map(|line| line.strip_prefix("Exec="))
        .map(str::trim)
}

/// Refresh existing Irori handler `.desktop` entries inside `dir` when their
/// `Exec=` line points to a stale, `/nix/store/`, or different launcher than
/// `launcher`. Never creates entries that do not already exist on disk, and
/// leaves already-matching entries untouched. Returns the number rewritten.
pub async fn refresh_handler_entries_in(dir: &Path, launcher: &LauncherCommand) -> usize {
    let handlers: [(&str, String); 3] = [
        (NXM_HANDLER_FILE, nxm_handler_entry(launcher)),
        (URL_HANDLER_FILE, url_handler_entry(launcher)),
        (WINDOWS_FILES_HANDLER_FILE, windows_files_entry(launcher)),
    ];
    let mut rewritten = 0usize;
    for (file_name, expected) in handlers {
        let path = dir.join(file_name);
        let Ok(existing) = tokio::fs::read_to_string(&path).await else {
            continue;
        };
        let (Some(existing_exec), Some(expected_exec)) =
            (desktop_exec_line(&existing), desktop_exec_line(&expected))
        else {
            continue;
        };
        if existing_exec == expected_exec {
            continue;
        }
        match write_entry(&path, &expected, false).await {
            Ok(()) => rewritten += 1,
            Err(e) => tracing::warn!("refreshing {}: {e:#}", path.display()),
        }
    }
    rewritten
}

/// Refresh existing Irori handler `.desktop` entries in the user's
/// `applications/` folder, updating the desktop database if any changed.
pub async fn refresh_handler_entries(launcher: &LauncherCommand) -> usize {
    let dir = applications_dir();
    let rewritten = refresh_handler_entries_in(&dir, launcher).await;
    if rewritten > 0 {
        let database = CommandSpec::new("update-desktop-database").arg(dir.as_os_str());
        match process::run(&database, RunOptions::default()).await {
            Ok(r) if r.success() => {}
            Ok(r) => tracing::debug!("{database} failed: {}", r.error_summary()),
            Err(e) => tracing::debug!("{database} unavailable: {e:#}"),
        }
    }
    rewritten
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::Runner;

    #[test]
    fn windows_files_entry_takes_a_file_path() {
        let launcher = LauncherCommand {
            program: "/opt/My Apps/irori".into(),
            prefix_args: vec![],
            working_dir: PathBuf::from("/"),
        };
        let entry = windows_files_entry(&launcher);
        assert!(
            entry.contains("Exec=\"/opt/My Apps/irori\" %f\n"),
            "{entry}"
        );
        assert!(entry.contains("NoDisplay=true\n"));
        assert!(entry.contains(
            "MimeType=application/x-msdownload;application/x-ms-dos-executable;\
             application/vnd.microsoft.portable-executable;application/x-msi;\
             application/x-bat;text/x-ms-regedit;\n"
        ));
    }

    /// The packaged entry (tarball, AppImage, `install.sh`) offers Irori for
    /// the same files, so it is listed under "Open with" there too.
    #[test]
    fn packaged_entry_lists_the_windows_file_types() {
        let packaged = include_str!("../../../../packaging/app.irori.Irori.desktop");
        let types = packaged
            .lines()
            .find_map(|l| l.strip_prefix("MimeType="))
            .expect("MimeType line");
        for t in WINDOWS_FILE_TYPES {
            assert!(
                types.split(';').any(|p| p == *t),
                "{t} missing from {types}"
            );
        }
    }

    #[test]
    fn exec_quoting() {
        assert_eq!(exec_arg("/usr/bin/irori"), "/usr/bin/irori");
        assert_eq!(exec_arg("gog/123"), "gog/123");
        assert_eq!(exec_arg("/opt/My Apps/irori"), "\"/opt/My Apps/irori\"");
        assert_eq!(exec_arg("a$b"), "\"a\\\\$b\"");
        assert_eq!(exec_arg("100%"), "100%%");
        assert_eq!(exec_arg(""), "\"\"");
    }

    #[test]
    fn game_entry_content() {
        let game = GameInfo {
            runner: Some(Runner::Gog),
            app_name: "1423049311".into(),
            title: "Cyberpunk 2077\\x".into(),
            ..Default::default()
        };
        let launcher = LauncherCommand {
            program: "/usr/bin/irori".into(),
            prefix_args: vec![],
            working_dir: "/usr/bin".into(),
        };
        let s = game_entry(&game, &launcher, Some(Path::new("/i/gog-1.png")));
        assert_eq!(
            s,
            "[Desktop Entry]\nType=Application\nVersion=1.0\nName=Cyberpunk 2077\\\\x\n\
             Comment=Play Cyberpunk 2077\\\\x with Irori\n\
             Exec=/usr/bin/irori --launch gog/1423049311 --minimized\nIcon=/i/gog-1.png\n\
             Terminal=false\nCategories=Game;\nX-Irori-Game=gog/1423049311\n"
        );
        assert_eq!(entry_game(&s), Some("gog/1423049311"));
    }

    #[test]
    fn url_handler_content() {
        let launcher = LauncherCommand {
            program: "flatpak".into(),
            prefix_args: vec!["run".into(), "app.irori.Irori".into()],
            working_dir: "/home/u".into(),
        };
        let s = url_handler_entry(&launcher);
        assert!(s.contains("Exec=flatpak run app.irori.Irori %u\n"));
        assert!(s.contains("MimeType=x-scheme-handler/irori;\n"));
    }

    #[test]
    fn menu_file_is_stable() {
        let p = menu_file(&GameId::new(Runner::Sideload, "my app/x"));
        assert!(p.ends_with("irori-sideload-my_app_x.desktop"));
    }

    #[test]
    fn nxm_handler_content_supports_stable_and_flatpak_launchers() {
        let nix = LauncherCommand {
            program: "irori".into(),
            prefix_args: vec![],
            working_dir: "/home/u".into(),
        };
        let entry = nxm_handler_entry(&nix);
        assert!(entry.contains("Exec=irori %u\n"), "{entry}");
        assert!(entry.contains("MimeType=x-scheme-handler/nxm;\n"));

        let flatpak = LauncherCommand {
            program: "flatpak".into(),
            prefix_args: vec!["run".into(), "app.irori.Irori".into()],
            working_dir: "/home/u".into(),
        };
        assert!(nxm_handler_entry(&flatpak).contains("Exec=flatpak run app.irori.Irori %u\n"));
    }

    #[tokio::test]
    async fn refresh_handler_entries_rewrites_stale_nix_paths_without_creating_missing_files() {
        let dir = tempfile::tempdir().unwrap();
        let launcher = LauncherCommand {
            program: "irori".into(),
            prefix_args: vec![],
            working_dir: "/home/u".into(),
        };

        // Nothing exists yet: creates nothing.
        assert_eq!(refresh_handler_entries_in(dir.path(), &launcher).await, 0);
        assert!(!dir.path().join(NXM_HANDLER_FILE).exists());
        assert!(!dir.path().join(URL_HANDLER_FILE).exists());
        assert!(!dir.path().join(WINDOWS_FILES_HANDLER_FILE).exists());

        // Write stale Nix store entries for nxm and url-handler, leave windows-files absent.
        let stale_nxm = "[Desktop Entry]\nType=Application\nName=Irori (Nexus Mods links)\n\
                         Exec=/nix/store/abc-irori-unwrapped-1.5.0/bin/.irori-wrapped %u\n\
                         NoDisplay=true\nTerminal=false\nMimeType=x-scheme-handler/nxm;\n";
        let stale_url = "[Desktop Entry]\nType=Application\nName=Irori\n\
                         Exec=/nix/store/abc-irori-unwrapped-1.5.0/bin/.irori-wrapped %u\n\
                         Terminal=false\nNoDisplay=true\nMimeType=x-scheme-handler/irori;\n";
        std::fs::write(dir.path().join(NXM_HANDLER_FILE), stale_nxm).unwrap();
        std::fs::write(dir.path().join(URL_HANDLER_FILE), stale_url).unwrap();

        assert_eq!(refresh_handler_entries_in(dir.path(), &launcher).await, 2);
        let nxm = std::fs::read_to_string(dir.path().join(NXM_HANDLER_FILE)).unwrap();
        let url = std::fs::read_to_string(dir.path().join(URL_HANDLER_FILE)).unwrap();
        assert!(nxm.contains("Exec=irori %u\n"), "{nxm}");
        assert!(!nxm.contains("/nix/store/"), "{nxm}");
        assert!(url.contains("Exec=irori %u\n"), "{url}");
        assert!(!url.contains("/nix/store/"), "{url}");
        assert!(!dir.path().join(WINDOWS_FILES_HANDLER_FILE).exists());

        // Second pass does nothing when Exec already matches.
        assert_eq!(refresh_handler_entries_in(dir.path(), &launcher).await, 0);

        // Stale windows-files entry is also refreshed when present.
        let stale_win = "[Desktop Entry]\nType=Application\nName=Irori\n\
                         Exec=/old/missing/irori %f\nIcon=app.irori.Irori\nTerminal=false\nNoDisplay=true\n";
        std::fs::write(dir.path().join(WINDOWS_FILES_HANDLER_FILE), stale_win).unwrap();
        assert_eq!(refresh_handler_entries_in(dir.path(), &launcher).await, 1);
        let win = std::fs::read_to_string(dir.path().join(WINDOWS_FILES_HANDLER_FILE)).unwrap();
        assert!(win.contains("Exec=irori %f\n"), "{win}");
    }

    #[tokio::test]
    async fn refresh_existing_updates_owned_entries_only() {
        let dir = tempfile::tempdir().unwrap();
        let apps = dir.path().join("applications");
        let desktop = dir.path().join("Desktop");
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::create_dir_all(&desktop).unwrap();

        let game = GameInfo {
            runner: Some(Runner::Gog),
            app_name: "42".into(),
            title: "Test Game".into(),
            ..Default::default()
        };
        let launcher = LauncherCommand {
            program: "/usr/bin/irori".into(),
            prefix_args: vec![],
            working_dir: PathBuf::from("/"),
        };
        let menu = apps.join("irori-gog-42.desktop");
        let desk = desktop.join("Test Game.desktop");
        let foreign = desktop.join("Other.desktop");
        let missing = desktop.join("Missing.desktop");

        let legacy_entry = "[Desktop Entry]\nType=Application\nVersion=1.0\nName=Test Game\n\
             Comment=Play Test Game with Irori\n\
             Exec=/usr/bin/irori --launch gog/42\nIcon=/old.png\n\
             Terminal=false\nCategories=Game;\nX-Irori-Game=gog/42\n";
        std::fs::write(&menu, legacy_entry).unwrap();
        std::fs::write(&desk, legacy_entry).unwrap();
        std::fs::write(&foreign, "[Desktop Entry]\nName=Other\nIcon=/keep.png\n").unwrap();

        let updated = refresh_existing_in(
            &[menu.clone(), desk.clone(), foreign.clone(), missing.clone()],
            &apps,
            &game,
            &launcher,
            Some(Path::new("/new-icon.png")),
        )
        .await
        .unwrap();
        assert_eq!(updated, 2);
        let menu_after = std::fs::read_to_string(&menu).unwrap();
        let desk_after = std::fs::read_to_string(&desk).unwrap();
        assert!(menu_after.contains("Icon=/new-icon.png\n"));
        assert!(menu_after.contains("Exec=/usr/bin/irori --launch gog/42 --minimized\n"));
        assert!(desk_after.contains("Icon=/new-icon.png\n"));
        assert!(desk_after.contains("Exec=/usr/bin/irori --launch gog/42 --minimized\n"));
        assert!(
            std::fs::read_to_string(&foreign)
                .unwrap()
                .contains("Icon=/keep.png\n")
        );
        assert!(!missing.exists());
    }
}
