//! Local emulator trophy and achievement discovery (RPCS3, shadPS4, Xenia)
//! with Irori-managed/portable Xenia root resolution and prior-unlock
//! preservation on missing, empty, or damaged files.

use std::path::{Path, PathBuf};

use irori_core::{Achievement, AchievementSignal, Paths};
use irori_core_io::{achievement_cache::AchievementCache, json_store};
use irori_engines::state::EngineState;
use irori_file_achievements::emulators::{self as local_trophies, EmulatorRoots, xenia};

use crate::RomEntry;

/// Cache variant key for local emulator achievements stored in `local_progress`.
const LOCAL_CACHE_VARIANT: &str = "local";

/// Built-in Xbox 360 engine manifest IDs that use Xenia's `content/` layout.
const BUILTIN_XENIA_ENGINES: &[&str] = &["xenia-canary", "xenia-edge"];

/// Whether `system` reads achievements directly from local emulator files.
pub(crate) fn is_local_achievement_system(system: &str) -> bool {
    matches!(system, "ps3" | "ps4" | "xbox360")
}

/// Build [`EmulatorRoots`] enriched with Irori-managed engine homes, adopted
/// external portable folders, and custom user-chosen Xenia binaries.
pub(crate) fn current_emulator_roots() -> EmulatorRoots {
    let base = EmulatorRoots::current();
    let Some(paths) = Paths::try_get() else {
        return base;
    };
    let engine_homes = paths.data.join("engines").join("home");
    let state_file = paths.state_dir().join("engines.json");
    let state: EngineState = json_store::read_or_default(&state_file);
    let xbox360_ids: Vec<String> = irori_engines::engines()
        .iter()
        .filter(|m| m.systems.iter().any(|s| s == "xbox360"))
        .map(|m| m.id.clone())
        .collect();
    resolve_emulator_roots(base, Some(&engine_homes), Some(&state), &xbox360_ids)
}

/// Pure, injectable root resolution helper (testable offline without touching
/// `$HOME` or global `Paths`).
pub(crate) fn resolve_emulator_roots(
    mut base: EmulatorRoots,
    engine_homes_dir: Option<&Path>,
    state: Option<&EngineState>,
    xbox360_engine_ids: &[String],
) -> EmulatorRoots {
    let mut xenia_dirs = Vec::new();

    if let Some(homes) = engine_homes_dir {
        for id in BUILTIN_XENIA_ENGINES
            .iter()
            .copied()
            .chain(xbox360_engine_ids.iter().map(String::as_str))
        {
            let home = homes.join(id);
            if home.is_dir() {
                push_from_root(&mut xenia_dirs, &home, false);
            }
        }
    }

    if let Some(state) = state {
        for (id, ext) in &state.external_portables {
            if !is_xbox360_engine(id, xbox360_engine_ids) {
                continue;
            }
            push_from_root(&mut xenia_dirs, &ext.dir, false);
            if let Some(prog_dir) = portable_dir_for_program(&ext.program)
                && prog_dir != ext.dir
            {
                push_from_root(&mut xenia_dirs, &prog_dir, true);
            }
        }

        for (id, installs) in &state.managed {
            if !is_xbox360_engine(id, xbox360_engine_ids) {
                continue;
            }
            for install in installs.iter().rev() {
                push_from_root(&mut xenia_dirs, &install.dir, true);
                if let Some(prog_dir) = portable_dir_for_program(&install.program)
                    && prog_dir != install.dir
                {
                    push_from_root(&mut xenia_dirs, &prog_dir, true);
                }
            }
        }

        for (id, program) in &state.custom {
            if !is_xbox360_engine(id, xbox360_engine_ids) && !path_looks_like_xenia(program) {
                continue;
            }
            if let Some(prog_dir) = portable_dir_for_program(program) {
                push_from_root(&mut xenia_dirs, &prog_dir, true);
            }
        }
    }

    for dir in base.xenia_content_dirs.drain(..) {
        push_unique(&mut xenia_dirs, dir);
    }
    base.xenia_content_dirs = xenia_dirs;
    base
}

fn is_xbox360_engine(id: &str, extra_ids: &[String]) -> bool {
    BUILTIN_XENIA_ENGINES.contains(&id) || extra_ids.iter().any(|x| x == id)
}

fn path_looks_like_xenia(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| name.to_ascii_lowercase().contains("xenia"))
}

fn portable_dir_for_program(program: &Path) -> Option<PathBuf> {
    if program.as_os_str().is_empty() {
        return None;
    }
    let is_mac_app = program
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("app"));
    if program.is_dir() && !is_mac_app {
        Some(program.to_path_buf())
    } else {
        program
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
    }
}

fn push_from_root(out: &mut Vec<PathBuf>, root: &Path, require_portable_or_content: bool) {
    for dir in xenia::content_dirs_for_root(root, require_portable_or_content) {
        push_unique(out, dir);
    }
}

fn push_unique(out: &mut Vec<PathBuf>, dir: PathBuf) {
    if !dir.as_os_str().is_empty() && !out.contains(&dir) {
        out.push(dir);
    }
}

/// Discover local emulator achievements for `entry` using `roots` (or
/// [`current_emulator_roots`] on the blocking pool when `None`), updating
/// `local_progress` on success and preserving previously recorded unlocks when
/// the local file is missing, empty, or damaged.
pub(crate) async fn discover_local_achievements(
    local_progress: &AchievementCache,
    entry: &RomEntry,
    roots: Option<EmulatorRoots>,
) -> Option<Vec<Achievement>> {
    let system = entry.system.clone();
    let path = entry.path.clone();
    let title = entry.title.clone();
    let live = irori_core::task::spawn_blocking(move || {
        let roots = roots.unwrap_or_else(current_emulator_roots);
        local_trophies::discover_for_game(&system, &path, &title, &roots)
            .map(|set| set.achievements)
    })
    .await
    .ok()
    .flatten();

    if let Some(list) = live
        && !list.is_empty()
    {
        local_progress
            .put(&entry.app_name, LOCAL_CACHE_VARIANT, &list)
            .await;
        return Some(list);
    }

    // Local file is missing, empty, or corrupt: preserve previously recorded
    // achievements/unlocks rather than overwriting totals with an empty list.
    local_progress
        .get(&entry.app_name, LOCAL_CACHE_VARIANT)
        .await
        .map(|cached| cached.list)
        .filter(|list| !list.is_empty())
}

/// Resolve watchable local achievement/trophy files for `entry` using `roots`
/// (or [`current_emulator_roots`] on the blocking pool when `None`).
pub(crate) async fn achievement_signal_with_roots(
    entry: &RomEntry,
    roots: Option<EmulatorRoots>,
) -> AchievementSignal {
    if entry.romm.as_ref().is_some_and(|r| !r.installed)
        || !is_local_achievement_system(&entry.system)
    {
        return AchievementSignal::None;
    }
    let system = entry.system.clone();
    let path = entry.path.clone();
    let title = entry.title.clone();
    let files = irori_core::task::spawn_blocking(move || {
        let roots = roots.unwrap_or_else(current_emulator_roots);
        local_trophies::watch_files_for_game(&system, &path, &title, &roots)
    })
    .await
    .unwrap_or_default();
    if files.is_empty() {
        AchievementSignal::None
    } else {
        AchievementSignal::Files(files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::AchievementSource;
    use irori_engines::state::{ExternalPortableInstall, ManagedInstall};

    fn utf16be_cstring(s: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity((s.len() + 1) * 2);
        for u in s.encode_utf16() {
            out.extend_from_slice(&u.to_be_bytes());
        }
        out.extend_from_slice(&0u16.to_be_bytes());
        out
    }

    fn build_gpd(title: &str, achievements: &[(u32, u32, bool, u64, &str, &str)]) -> Vec<u8> {
        let mut entries: Vec<(u16, u64, Vec<u8>)> = vec![(5, 0x8000, utf16be_cstring(title))];
        for &(id, score, unlocked, filetime, name, desc) in achievements {
            let mut payload = Vec::new();
            payload.extend_from_slice(&0x1Cu32.to_be_bytes());
            payload.extend_from_slice(&id.to_be_bytes());
            payload.extend_from_slice(&1u32.to_be_bytes());
            payload.extend_from_slice(&(score as i32).to_be_bytes());
            let flags = 0x0000_0008u32 | if unlocked { 0x0002_0000 } else { 0 };
            payload.extend_from_slice(&flags.to_be_bytes());
            payload.extend_from_slice(&filetime.to_be_bytes());
            payload.extend_from_slice(&utf16be_cstring(name));
            payload.extend_from_slice(&utf16be_cstring(desc));
            payload.extend_from_slice(&utf16be_cstring(desc));
            entries.push((1, u64::from(id), payload));
        }

        let count = entries.len() as u32;
        let mut buf = Vec::new();
        buf.extend_from_slice(b"XDBF");
        buf.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        buf.extend_from_slice(&count.to_be_bytes());
        buf.extend_from_slice(&count.to_be_bytes());
        buf.extend_from_slice(&0u32.to_be_bytes());
        buf.extend_from_slice(&0u32.to_be_bytes());

        let mut data = Vec::new();
        for (ns, id, payload) in entries {
            buf.extend_from_slice(&ns.to_be_bytes());
            buf.extend_from_slice(&id.to_be_bytes());
            buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
            buf.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            data.extend_from_slice(&payload);
        }
        buf.extend_from_slice(&data);
        buf
    }

    fn xbox360_entry(app_name: &str, title: &str, path: PathBuf) -> RomEntry {
        RomEntry {
            app_name: app_name.into(),
            system: "xbox360".into(),
            title: title.into(),
            tags: Vec::new(),
            path,
            discs: Vec::new(),
            size: 0,
            stem: title.into(),
            root: PathBuf::new(),
            exo: None,
            romm: None,
            scummvm: None,
        }
    }

    #[test]
    fn resolves_managed_adopted_and_custom_portable_xenia_roots() {
        let dir = tempfile::tempdir().unwrap();
        let homes = dir.path().join("engines/home");
        let managed_canary_home = homes.join("xenia-canary");
        std::fs::create_dir_all(managed_canary_home.join("content")).unwrap();

        let adopted_dir = dir.path().join("portable/xenia-edge");
        std::fs::create_dir_all(adopted_dir.join("content")).unwrap();

        let custom_dir = dir.path().join("user/my-xenia");
        std::fs::create_dir_all(&custom_dir).unwrap();
        std::fs::write(custom_dir.join("portable.txt"), b"").unwrap();
        let cfg_content = dir.path().join("external/xenia-saves");
        std::fs::write(
            custom_dir.join("xenia-canary.config.toml"),
            format!(
                "[Storage]\ncontent_root = \"{}\"\n",
                cfg_content.to_string_lossy().replace('\\', "\\\\")
            ),
        )
        .unwrap();

        let managed_ver = dir.path().join("engines/xenia-canary/v1");
        std::fs::create_dir_all(managed_ver.join("content")).unwrap();

        let mut state = EngineState::default();
        state.managed.insert(
            "xenia-canary".into(),
            vec![ManagedInstall {
                version: "v1".into(),
                dir: managed_ver.clone(),
                program: managed_ver.join("xenia_canary.AppImage"),
                size: 0,
                installed_at: String::new(),
                url: String::new(),
            }],
        );
        state.external_portables.insert(
            "xenia-edge".into(),
            ExternalPortableInstall {
                dir: adopted_dir.clone(),
                program: adopted_dir.join("xenia_edge.exe"),
                version: None,
                updated_at: String::new(),
                extra_preserve: Vec::new(),
            },
        );
        state
            .custom
            .insert("custom-xenia".into(), custom_dir.join("xenia_canary.exe"));

        let os_default = dir.path().join("os-default/content");
        let base = EmulatorRoots {
            xenia_content_dirs: vec![os_default.clone()],
            ..Default::default()
        };
        let resolved =
            resolve_emulator_roots(base, Some(&homes), Some(&state), &["custom-xenia".into()]);

        assert_eq!(
            resolved.xenia_content_dirs,
            vec![
                managed_canary_home.join("content"),
                adopted_dir.join("content"),
                managed_ver.join("content"),
                cfg_content,
                custom_dir.join("content"),
                os_default,
            ]
        );
    }

    #[tokio::test]
    async fn preserves_recorded_xenia_unlocks_when_gpd_becomes_missing_empty_or_corrupt() {
        let dir = tempfile::tempdir().unwrap();
        let content = dir.path().join("xenia/content");
        let profile = content.join("E0000123456789AB/FFFE07D1/00010000/E0000123456789AB");
        std::fs::create_dir_all(&profile).unwrap();

        let unlock_ft = 116_444_736_000_000_000u64 + 1_710_527_400u64 * 10_000_000u64;
        let gpd_path = profile.join("4D5307E6.gpd");
        std::fs::write(
            &gpd_path,
            build_gpd(
                "Halo 3",
                &[
                    (1, 20, true, unlock_ft, "Landfall", "Finish Mission 1"),
                    (2, 30, false, 0, "Holdout", "Finish Mission 2"),
                ],
            ),
        )
        .unwrap();

        let iso = dir.path().join("roms/xbox360/Halo 3 [4D5307E6].iso");
        std::fs::create_dir_all(iso.parent().unwrap()).unwrap();
        std::fs::write(&iso, b"iso").unwrap();
        let entry = xbox360_entry("xbox360:halo3", "Halo 3", iso);

        let retro = crate::retro::Retro::new(
            &dir.path().join("config"),
            &dir.path().join("cache"),
            irori_retroachievements_api::Endpoints::default(),
        );
        let roots = EmulatorRoots {
            xenia_content_dirs: vec![content],
            ..Default::default()
        };

        // 1. Live read succeeds and returns full Xbox 360 achievements + signal.
        let initial = retro
            .achievements_for_with_roots(&entry, None, Some(roots.clone()))
            .await
            .unwrap();
        assert_eq!(initial.len(), 2);
        assert_eq!(initial[0].source, Some(AchievementSource::Xbox));
        assert_eq!(initial[0].points, 20);
        assert!(initial[0].is_unlocked());
        assert!(!initial[1].is_unlocked());

        let signal = achievement_signal_with_roots(&entry, Some(roots.clone())).await;
        assert_eq!(signal, AchievementSignal::Files(vec![gpd_path.clone()]));

        // 2. Empty file -> no error, prior unlocks preserved.
        std::fs::write(&gpd_path, b"").unwrap();
        let after_empty = retro
            .achievements_for_with_roots(&entry, None, Some(roots.clone()))
            .await
            .unwrap();
        assert_eq!(after_empty, initial);

        // 3. Corrupt file -> no error, prior unlocks preserved even after forget().
        retro.forget(&entry.app_name).await;
        std::fs::write(&gpd_path, b"corrupt garbage").unwrap();
        let after_corrupt = retro
            .achievements_for_with_roots(&entry, None, Some(roots.clone()))
            .await
            .unwrap();
        assert_eq!(after_corrupt, initial);

        // 4. Missing file -> no error, prior unlocks preserved.
        std::fs::remove_file(&gpd_path).unwrap();
        let after_missing = retro
            .achievements_for_with_roots(&entry, None, Some(roots.clone()))
            .await
            .unwrap();
        assert_eq!(after_missing, initial);

        // 5. Never-played game returns empty list without error.
        let unplayed = xbox360_entry(
            "xbox360:forza4",
            "Forza Motorsport 4",
            dir.path().join("roms/xbox360/Forza Motorsport 4.iso"),
        );
        assert!(
            retro
                .achievements_for_with_roots(&unplayed, None, Some(roots))
                .await
                .unwrap()
                .is_empty()
        );
    }
}
