//! RetroArch specifics: libretro cores from the libretro buildbot (the same
//! files RetroArch's own online updater fetches), and the settings file
//! Irori hands RetroArch so BIOS files, saves and cores are found without the
//! user opening RetroArch's menus.
//!
//! Managed, Flatpak and system RetroArch installs use cores in Irori's
//! folder; a RetroArch the user set up themselves (`Origin::Custom` or
//! `Origin::Windows`) prefers cores in its own cores folder.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core_io::json_store;
use irori_depot::{FileEntry, Finished, Job, Options};
use irori_settings_schema::OpContext;
use serde_json::Value;

use crate::discovery::{Installation, Origin};
use crate::host::{Host, Os};
use crate::state::{self, CoreInstall};

const BUILDBOT: &str = "https://buildbot.libretro.com/nightly";
/// Cores are rebuilt nightly, so a core counts as outdated only when its build
/// is this many days behind; otherwise there would be an update every day.
const CORE_UPDATE_DAYS: i64 = 14;

/// The buildbot folder of this host's cores and their file extension.
fn platform_dir(host: Host) -> Option<(&'static str, &'static str)> {
    Some(match (host.os, host.arch) {
        (Os::Linux, "x86_64") => ("linux/x86_64/latest", "so"),
        (Os::Linux, "aarch64") => ("linux/aarch64/latest", "so"),
        (Os::Macos, "aarch64") => ("apple/osx/arm64/latest", "dylib"),
        (Os::Macos, "x86_64") => ("apple/osx/x86_64/latest", "dylib"),
        (Os::Windows, "x86_64") => ("windows/x86_64/latest", "dll"),
        _ => return None,
    })
}

/// Where cores are kept.
pub fn cores_dir() -> PathBuf {
    crate::dirs::engine("retroarch").join("cores")
}

/// Whether `path` lives inside Irori's managed cores folder.
pub fn is_managed_core_path(path: &Path) -> bool {
    path.starts_with(cores_dir())
}

/// Where Irori keeps RetroArch's settings, saves and states.
pub fn home() -> PathBuf {
    crate::dirs::home("retroarch")
}

/// The file name of `core` on this host (`mgba_libretro.so`).
pub fn core_file(core: &str) -> Option<String> {
    let (_, ext) = platform_dir(Host::current())?;
    Some(format!("{core}_libretro.{ext}"))
}

/// The installed library of `core` inside Irori's managed cores folder, if any.
pub fn installed_core(core: &str) -> Option<PathBuf> {
    let s = state::load();
    s.cores
        .get(core)
        .map(|c| c.path.clone())
        .filter(|p| p.exists())
        .or_else(|| {
            let p = cores_dir().join(core_file(core)?);
            p.exists().then_some(p)
        })
}

fn own_config_dir(installation: &Installation, key: &str, default_sub: &str) -> Option<PathBuf> {
    if !is_users_own(installation) {
        return None;
    }
    let program_dir = installation.program.parent()?;
    let configured = std::fs::read_to_string(program_dir.join("retroarch.cfg"))
        .ok()
        .and_then(|text| config_value(&text, key))
        .filter(|value| !value.is_empty() && value != "default");
    let dir = match configured {
        Some(value) => match value.strip_prefix(':') {
            Some(relative) => program_dir.join(relative.trim_start_matches(['/', '\\'])),
            None => {
                let expanded = irori_core::paths::expand_home(&value);
                if expanded.is_absolute() {
                    expanded
                } else {
                    program_dir.join(expanded)
                }
            }
        },
        None => program_dir.join(default_sub),
    };
    dir.is_dir().then_some(dir)
}

/// The cores folder of a RetroArch Irori didn't install (one the user chose
/// or one in a known Windows location): the `libretro_directory` its
/// `retroarch.cfg` names, else `cores` beside the program. In that file a
/// leading `:` stands for the program's folder, and `default` means `cores`.
/// Managed, Flatpak and system installs use Irori's cores only.
pub fn own_cores_dir(installation: &Installation) -> Option<PathBuf> {
    own_config_dir(installation, "libretro_directory", "cores")
}

/// The BIOS (`system`) folder of a RetroArch the user set up themselves: the
/// `system_directory` its `retroarch.cfg` names, else `system` beside the
/// program.
pub fn own_system_dir(installation: &Installation) -> Option<PathBuf> {
    own_config_dir(installation, "system_directory", "system")
}

/// Whether `installation` is a RetroArch the user set up themselves (one
/// they chose, or one in a known Windows location), so its own folders and
/// settings are theirs.
pub fn is_users_own(installation: &Installation) -> bool {
    matches!(
        installation.origin,
        Origin::Custom | Origin::Windows | Origin::ExternalPortable
    )
}

/// The value of `key` in a RetroArch config (`key = "value"`).
fn config_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (k, v) = line.split_once('=')?;
        (k.trim() == key).then(|| v.trim().trim_matches('"').to_string())
    })
}

/// The cores in `installation`'s own cores folder (see [`own_cores_dir`]),
/// by core id.
pub fn own_cores(installation: &Installation) -> Vec<(String, PathBuf)> {
    let (Some(dir), Some((_, ext))) = (own_cores_dir(installation), platform_dir(Host::current()))
    else {
        return Vec::new();
    };
    let suffix = format!("_libretro.{ext}");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut cores: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if !path.is_file() {
                return None;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let id = if cfg!(windows) {
                let lower = name.to_ascii_lowercase();
                let stem_len = lower.strip_suffix(&suffix)?.len();
                lower.get(..stem_len)?.to_string()
            } else {
                name.strip_suffix(&suffix)?.to_string()
            };
            (!id.is_empty()).then_some((id, path))
        })
        .collect();
    cores.sort();
    cores
}

/// The library of `core` to run with `installation`: the one in that
/// RetroArch's own cores folder when it has it (built for that RetroArch),
/// else the one Irori installed.
pub fn core_for(core: &str, installation: &Installation) -> Option<PathBuf> {
    own_cores_dir(installation)
        .zip(core_file(core))
        .map(|(dir, file)| dir.join(file))
        .filter(|p| p.is_file())
        .or_else(|| installed_core(core))
}

/// One line of the buildbot's `.index-extended`: date, the CRC-32 of the
/// library inside the zip, and the zip's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexEntry {
    pub date: String,
    pub crc32: String,
    pub file: String,
}

pub fn parse_index(text: &str) -> Vec<IndexEntry> {
    text.lines()
        .filter_map(|l| {
            let mut p = l.split_whitespace();
            Some(IndexEntry {
                date: p.next()?.to_string(),
                crc32: p.next()?.to_ascii_lowercase(),
                file: p.next()?.to_string(),
            })
        })
        .collect()
}

/// Installed cores whose buildbot build is well ahead of theirs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreUpdates {
    pub cores: Vec<String>,
    /// The oldest installed build among them.
    pub oldest: String,
    /// The newest build on offer.
    pub newest: String,
}

/// Days of a `YYYY-MM-DD` date, close enough to compare builds weeks apart.
fn day_number(date: &str) -> Option<i64> {
    let mut parts = date.split('-').map(|p| p.parse::<i64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    Some(year * 365 + month * 30 + day)
}

/// What [`CoreUpdates`] holds for `installed` (core id and build date) against
/// the buildbot's `index`. A core with no recorded date counts as outdated.
fn outdated_cores(
    index: &[IndexEntry],
    installed: &[(String, String)],
    ext: &str,
) -> Option<CoreUpdates> {
    let mut cores = Vec::new();
    let (mut oldest, mut newest) = (String::new(), String::new());
    for (core, date) in installed {
        let file = format!("{core}_libretro.{ext}.zip");
        let Some(entry) = index.iter().find(|e| e.file == file) else {
            continue;
        };
        let behind = match (day_number(date), day_number(&entry.date)) {
            (Some(have), Some(offered)) => offered - have >= CORE_UPDATE_DAYS,
            (None, Some(_)) => true,
            _ => false,
        };
        if behind {
            cores.push(core.clone());
            if oldest.is_empty() || date < &oldest {
                oldest.clone_from(date);
            }
            if entry.date > newest {
                newest.clone_from(&entry.date);
            }
        }
    }
    (!cores.is_empty()).then_some(CoreUpdates {
        cores,
        oldest,
        newest,
    })
}

/// Look for newer builds of the Irori-managed cores in `installed`. Cores
/// from the user's own RetroArch folder are skipped so Irori never offers to
/// overwrite or duplicate them.
pub async fn check_core_updates(
    installed: &[(String, CoreInstall)],
) -> Result<Option<CoreUpdates>> {
    let Some((dir, ext)) = platform_dir(Host::current()) else {
        return Ok(None);
    };
    let managed_root = cores_dir();
    let dates: Vec<(String, String)> = installed
        .iter()
        .filter(|(_, i)| i.path.starts_with(&managed_root))
        .map(|(core, i)| (core.clone(), i.date.clone()))
        .collect();
    if dates.is_empty() {
        return Ok(None);
    }
    let index = fetch_index(&format!("{BUILDBOT}/{dir}")).await?;
    Ok(outdated_cores(&index, &dates, ext))
}

async fn fetch_index(base: &str) -> Result<Vec<IndexEntry>> {
    let text = irori_core_io::http::client()
        .get(format!("{base}/.index-extended"))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .context("Could not reach the libretro buildbot")?
        .text()
        .await?;
    Ok(parse_index(&text))
}

/// Download `core` (verified against the buildbot's CRC-32) into
/// [`cores_dir`]. Returns `None` when cancelled.
pub async fn install_core(core: &str, ctx: &OpContext) -> Result<Option<CoreInstall>> {
    let host = Host::current();
    let Some((dir, _)) = platform_dir(host) else {
        bail!("libretro has no cores for {host}");
    };
    let file = core_file(core).context("no cores for this computer")?;
    let zip_name = format!("{file}.zip");
    let base = format!("{BUILDBOT}/{dir}");
    let entry = fetch_index(&base)
        .await?
        .into_iter()
        .find(|e| e.file == zip_name)
        .with_context(|| format!("The libretro buildbot has no {core} core for this computer"))?;
    install_core_from(core, &format!("{base}/{zip_name}"), &entry, ctx).await
}

pub(crate) async fn install_core_from(
    core: &str,
    url: &str,
    entry: &IndexEntry,
    ctx: &OpContext,
) -> Result<Option<CoreInstall>> {
    let size = crate::install::content_length(url).await?;
    let downloads = crate::dirs::cache().join("downloads").join("cores");
    let progress = ctx.progress.clone();
    let finished = irori_depot::download(
        &irori_core_io::http::download_client(),
        Job {
            root: &downloads,
            files: &[FileEntry::whole(
                entry.file.clone(),
                size,
                // The index's CRC-32 is of the library inside the zip;
                // it is checked once unpacked.
                None,
                vec![url.to_string()],
            )],
            remove: &[],
        },
        &Options::default(),
        std::sync::Arc::new(move |p: irori_depot::Progress| {
            progress(irori_core::InstallProgress {
                percent: Some(p.percent),
                bytes_done: Some(p.bytes_done),
                bytes_total: Some(p.bytes_total),
                download_speed: Some(p.download_speed),
                ..Default::default()
            })
        }),
        &ctx.cancel,
    )
    .await
    .with_context(|| format!("Could not download the {core} core"))?;
    if finished == Finished::Cancelled {
        return Ok(None);
    }
    let zip = downloads.join(&entry.file);
    let dest = cores_dir();
    let (zip2, dest2, cancel) = (zip.clone(), dest.clone(), ctx.cancel.clone());
    let staging = dest.join(format!(".{core}.partial"));
    let staging2 = staging.clone();
    irori_core::task::spawn_blocking(move || {
        let _ = irori_core_io::fs_guard::remove_dir_all(&staging2);
        crate::archive::unpack(&zip2, "core.zip", &staging2, &cancel)?;
        std::fs::create_dir_all(&dest2)?;
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("unpacking stopped")??;
    let name = core_file(core).context("no cores for this computer")?;
    let unpacked = crate::discovery::locate_program(&staging, std::slice::from_ref(&name))
        .with_context(|| format!("The {core} download holds no {name}"))?;
    let actual = {
        let file = unpacked.clone();
        irori_core::task::spawn_blocking(move || std::fs::read(&file).map(|b| crc32fast::hash(&b)))
            .await
            .context("checking stopped")??
    };
    if format!("{actual:08x}") != entry.crc32 {
        let _ = irori_core_io::fs_guard::remove_dir_all_async(&staging).await;
        let _ = tokio::fs::remove_file(&zip).await;
        anyhow::bail!("The {core} core is damaged (its checksum does not match); try again");
    }
    let path = dest.join(&name);
    tokio::fs::rename(&unpacked, &path)
        .await
        .with_context(|| format!("saving {}", path.display()))?;
    let _ = irori_core_io::fs_guard::remove_dir_all_async(&staging).await;
    let _ = tokio::fs::remove_file(&zip).await;
    let installed = CoreInstall {
        size: tokio::fs::metadata(&path)
            .await
            .map(|m| m.len())
            .unwrap_or(0),
        path,
        date: entry.date.clone(),
    };
    let (core, record) = (core.to_string(), installed.clone());
    irori_core::task::spawn_blocking(move || state::update(|s| s.cores.insert(core, record)))
        .await
        .context("saving the core")??;
    Ok(Some(installed))
}

/// Delete an installed core.
pub async fn remove_core(core: &str) -> Result<()> {
    if let Some(path) = installed_core(core)
        && is_managed_core_path(&path)
    {
        tokio::fs::remove_file(&path)
            .await
            .with_context(|| format!("Could not delete {}", path.display()))?;
    }
    let core = core.to_string();
    irori_core::task::spawn_blocking(move || state::update(|s| s.cores.remove(&core)))
        .await
        .context("saving the removal")??;
    Ok(())
}

/// RetroArch settings Irori manages, from the engine's option values.
pub fn managed_settings(values: &BTreeMap<String, Value>) -> Vec<(&'static str, String)> {
    let flag = |id: &str, default: bool| {
        values
            .get(id)
            .and_then(Value::as_bool)
            .unwrap_or(default)
            .to_string()
    };
    let home = home();
    let mut out = vec![
        (
            "system_directory",
            crate::dirs::system().display().to_string(),
        ),
        ("libretro_directory", cores_dir().display().to_string()),
        (
            "savefile_directory",
            home.join("saves").display().to_string(),
        ),
        (
            "savestate_directory",
            home.join("states").display().to_string(),
        ),
        (
            "screenshot_directory",
            home.join("screenshots").display().to_string(),
        ),
        ("video_fullscreen", flag("fullscreen", true)),
        ("video_vsync", flag("vsync", true)),
        ("fps_show", flag("show_fps", false)),
        ("pause_nonactive", flag("pause_in_background", true)),
        // Start + Select opens the menu on any controller; Escape twice quits.
        ("input_menu_toggle_gamepad_combo", "4".to_string()),
        ("quit_press_twice", "true".to_string()),
        ("config_save_on_exit", "true".to_string()),
    ];
    if let Some(driver) = values.get("video_driver").and_then(Value::as_str)
        && !driver.is_empty()
    {
        out.push(("video_driver", driver.to_string()));
    }
    out
}

/// Build RetroArch config arguments (`--config` or `--appendconfig`) and
/// write the corresponding managed file when needed. Shared by `launch` and
/// `open` so both start RetroArch with identical configuration rules.
///
/// When `prefer_own_system` is true and `installation` is the user's own
/// RetroArch, an existing `system_directory` (or `system/`) beside it is kept
/// even under Irori's settings so portable BIOS files still work.
pub fn config_args(
    installation: &Installation,
    values: &BTreeMap<String, Value>,
    own_settings: bool,
    home: &Path,
    prefer_own_system: bool,
) -> Result<Vec<OsString>> {
    if own_settings && is_users_own(installation) {
        // The user's own RetroArch keeps its whole configuration,
        // BIOS folder included; Irori only names the core.
        return Ok(Vec::new());
    }
    let mut settings = managed_settings(values);
    if own_settings {
        // Only what Irori must decide: where BIOS files and cores are.
        let essentials: Vec<_> = settings
            .into_iter()
            .filter(|(k, _)| matches!(*k, "system_directory" | "libretro_directory"))
            .collect();
        let append = home.join("irori-append.cfg");
        write_config(&append, &essentials)?;
        Ok(vec!["--appendconfig".into(), append.into_os_string()])
    } else {
        if is_users_own(installation) {
            if let Some(dir) = own_cores_dir(installation)
                && let Some((_, val)) = settings
                    .iter_mut()
                    .find(|(k, _)| *k == "libretro_directory")
            {
                *val = dir.display().to_string();
            }
            if prefer_own_system
                && let Some(dir) = own_system_dir(installation)
                && let Some((_, val)) = settings.iter_mut().find(|(k, _)| *k == "system_directory")
            {
                *val = dir.display().to_string();
            }
        }
        let config = home.join("retroarch.cfg");
        write_config(&config, &settings)?;
        Ok(vec!["--config".into(), config.into_os_string()])
    }
}

/// Set `settings` in the RetroArch config at `path`, keeping every other
/// line (RetroArch saves its own changes there on exit).
pub fn write_config(path: &Path, settings: &[(&str, String)]) -> Result<()> {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<String> = existing.lines().map(str::to_string).collect();
    for (key, value) in settings {
        let line = format!("{key} = \"{}\"", value.replace('"', ""));
        let found = lines
            .iter_mut()
            .find(|l| l.split_once('=').is_some_and(|(k, _)| k.trim() == *key));
        match found {
            Some(l) => *l = line,
            None => lines.push(line),
        }
    }
    let mut text = lines.join("\n");
    text.push('\n');
    json_store::write_bytes(path, text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_cores_well_behind_are_outdated() {
        let index = parse_index(
            "2026-10-30 aaaa mgba_libretro.so.zip\n\
             2026-10-30 bbbb snes9x_libretro.so.zip\n\
             2026-10-30 cccc gambatte_libretro.so.zip\n",
        );
        let installed = [
            ("mgba".to_string(), "2026-10-25".to_string()),
            ("snes9x".to_string(), "2026-06-01".to_string()),
            ("gambatte".to_string(), String::new()),
            ("gone".to_string(), "2020-01-01".to_string()),
        ];
        let updates = outdated_cores(&index, &installed, "so").unwrap();
        assert_eq!(updates.cores, ["snes9x", "gambatte"]);
        assert_eq!(updates.newest, "2026-10-30");
        assert!(outdated_cores(&index, &installed[..1], "so").is_none());
    }

    fn chosen_retroarch(dir: &Path, origin: Origin) -> Installation {
        Installation {
            engine: "retroarch".into(),
            origin,
            version: None,
            program: dir.join("retroarch.exe"),
            flatpak: None,
            dir: None,
            size: 0,
        }
    }

    #[test]
    fn a_chosen_retroarch_plays_with_the_cores_beside_it() {
        let Some(file) = core_file("swanstation") else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let cores = dir.path().join("cores");
        std::fs::create_dir(&cores).unwrap();
        std::fs::write(cores.join(&file), b"core").unwrap();
        std::fs::write(cores.join("readme.txt"), b"").unwrap();

        let chosen = chosen_retroarch(dir.path(), Origin::Custom);
        assert_eq!(own_cores_dir(&chosen).unwrap(), cores);
        assert_eq!(
            own_cores(&chosen),
            [("swanstation".to_string(), cores.join(&file))]
        );
        assert_eq!(core_for("swanstation", &chosen).unwrap(), cores.join(&file));

        // Irori's own RetroArch never looks beside the program.
        let managed = chosen_retroarch(dir.path(), Origin::Managed);
        assert!(own_cores_dir(&managed).is_none());
        assert!(own_cores(&managed).is_empty());
    }

    #[test]
    fn the_cores_folder_follows_retroarch_cfg() {
        let dir = tempfile::tempdir().unwrap();
        let chosen = chosen_retroarch(dir.path(), Origin::Custom);
        let elsewhere = dir.path().join("my-cores");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::create_dir(dir.path().join("cores")).unwrap();

        std::fs::write(
            dir.path().join("retroarch.cfg"),
            format!("libretro_directory = \"{}\"\n", elsewhere.display()),
        )
        .unwrap();
        assert_eq!(own_cores_dir(&chosen).unwrap(), elsewhere);

        // `:` is the program's folder.
        std::fs::write(
            dir.path().join("retroarch.cfg"),
            "libretro_directory = \":\\my-cores\"\n",
        )
        .unwrap();
        assert_eq!(own_cores_dir(&chosen).unwrap(), elsewhere);

        std::fs::write(
            dir.path().join("retroarch.cfg"),
            "libretro_directory = \"default\"\n",
        )
        .unwrap();
        assert_eq!(own_cores_dir(&chosen).unwrap(), dir.path().join("cores"));

        // Relative paths without `:` resolve against the program's folder.
        std::fs::write(
            dir.path().join("retroarch.cfg"),
            "libretro_directory = \"my-cores\"\n",
        )
        .unwrap();
        assert_eq!(own_cores_dir(&chosen).unwrap(), elsewhere);

        // `system_directory` follows the same rules.
        let bios = dir.path().join("system");
        std::fs::create_dir(&bios).unwrap();
        assert_eq!(own_system_dir(&chosen).unwrap(), bios);
    }

    #[tokio::test]
    async fn check_core_updates_ignores_cores_outside_iroris_folder() {
        let _root = crate::test_root("cores-updates-external");
        let dir = tempfile::tempdir().unwrap();
        let own = vec![(
            "swanstation".to_string(),
            CoreInstall {
                path: dir.path().join("cores/swanstation_libretro.so"),
                date: String::new(),
                size: 0,
            },
        )];
        // Returns Ok(None) immediately without hitting the buildbot.
        assert_eq!(check_core_updates(&own).await.unwrap(), None);
    }

    #[test]
    fn a_retroarch_without_a_cores_folder_has_no_own_cores() {
        let dir = tempfile::tempdir().unwrap();
        let chosen = chosen_retroarch(dir.path(), Origin::Custom);
        assert!(own_cores_dir(&chosen).is_none());
        assert!(own_cores(&chosen).is_empty());
    }

    #[test]
    fn parses_the_buildbot_index() {
        let entries = parse_index("2025-10-01 0a1b2c3d mgba_libretro.so.zip\n\nbad\n");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].crc32, "0a1b2c3d");
        assert_eq!(entries[0].file, "mgba_libretro.so.zip");
    }

    #[test]
    fn config_keeps_the_users_lines() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("retroarch.cfg");
        std::fs::write(
            &cfg,
            "menu_driver = \"ozone\"\nvideo_fullscreen = \"false\"\n",
        )
        .unwrap();
        write_config(
            &cfg,
            &[
                ("video_fullscreen", "true".into()),
                ("fps_show", "false".into()),
            ],
        )
        .unwrap();
        let text = std::fs::read_to_string(&cfg).unwrap();
        assert_eq!(
            text,
            "menu_driver = \"ozone\"\nvideo_fullscreen = \"true\"\nfps_show = \"false\"\n"
        );
    }

    #[tokio::test]
    async fn installs_a_core_checked_against_its_crc() {
        let _root = crate::test_root("cores");
        let Some(name) = core_file("testcore") else {
            return;
        };
        let zip = {
            use std::io::Write as _;
            let mut out = std::io::Cursor::new(Vec::new());
            let mut z = zip::ZipWriter::new(&mut out);
            z.start_file(name.as_str(), zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(b"core").unwrap();
            z.finish().unwrap();
            out.into_inner()
        };
        let crc = format!("{:08x}", crc32fast::hash(b"core"));
        let served = zip.clone();
        let server = irori_depot::test_server::TestServer::start(move |req| {
            irori_depot::test_server::serve_bytes(req, &served, true)
        });
        let entry = IndexEntry {
            date: "2025-10-01".into(),
            crc32: crc,
            file: format!("{name}.zip"),
        };
        let core = install_core_from(
            "testcore",
            &server.url("/core.zip"),
            &entry,
            &OpContext::detached(),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(std::fs::read(&core.path).unwrap(), b"core");
        assert_eq!(installed_core("testcore").unwrap(), core.path);
        remove_core("testcore").await.unwrap();
        assert!(installed_core("testcore").is_none());

        // A damaged download fails instead of installing.
        let bad = IndexEntry {
            crc32: "00000000".into(),
            ..entry
        };
        assert!(
            install_core_from(
                "testcore",
                &server.url("/core.zip"),
                &bad,
                &OpContext::detached()
            )
            .await
            .is_err()
        );
    }

    #[test]
    fn finds_cores_inside_portable_retroarch_folder() {
        let Some(name) = core_file("swanstation") else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let cores = tmp.path().join("cores");
        std::fs::create_dir_all(&cores).unwrap();
        let core_path = cores.join(&name);
        std::fs::write(&core_path, b"lib").unwrap();

        let inst = Installation {
            engine: "retroarch".into(),
            origin: Origin::ExternalPortable,
            version: Some("1.20.0".into()),
            program: tmp.path().join("retroarch.exe"),
            flatpak: None,
            dir: Some(tmp.path().to_path_buf()),
            size: 0,
        };
        assert_eq!(core_for("swanstation", &inst), Some(core_path.clone()));
        let scanned = own_cores(&inst);
        assert_eq!(scanned, vec![("swanstation".into(), core_path)]);
    }
}
