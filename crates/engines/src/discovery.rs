//! Finding the installs of an engine on this computer: versions Irori
//! manages, Flatpaks, programs on `PATH`, macOS app bundles, known Windows
//! locations and the program the user picked. Discovery only looks at the
//! filesystem (no `flatpak` or registry calls) and is blocking; run it on
//! the blocking pool.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::host::Os;
use crate::manifest::{EngineManifest, Source};
use crate::state::EngineState;

/// Where an installation came from. Irori updates and removes only
/// [`Origin::Managed`] ones; the others are labelled and used as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Managed,
    /// User-adopted external portable folder updated in-place while preserving
    /// BIOS, saves, configs, and portable folders.
    ExternalPortable,
    Flatpak,
    /// On `PATH` (a distribution package or a manual install).
    System,
    /// A macOS app bundle in an Applications folder.
    App,
    /// A known Windows install location.
    Windows,
    /// A program the user chose.
    Custom,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Managed => "managed",
            Origin::ExternalPortable => "external-portable",
            Origin::Flatpak => "flatpak",
            Origin::System => "system",
            Origin::App => "app",
            Origin::Windows => "windows",
            Origin::Custom => "custom",
        }
    }
}

/// One usable install of an engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installation {
    pub engine: String,
    pub origin: Origin,
    /// Known for managed installs.
    pub version: Option<String>,
    /// The program to run: an executable, or an `.app` bundle on macOS.
    pub program: PathBuf,
    /// The Flatpak application id, for [`Origin::Flatpak`].
    pub flatpak: Option<String>,
    /// The managed install folder.
    pub dir: Option<PathBuf>,
    /// Size on disk of a managed install.
    pub size: u64,
}

impl Installation {
    /// Stable id stored in settings: `managed:<version>` or the origin.
    pub fn id(&self) -> String {
        match (&self.origin, &self.version) {
            (Origin::Managed, Some(v)) => format!("managed:{v}"),
            (origin, _) => origin.as_str().to_string(),
        }
    }
}

/// Every installation of `manifest`, best first: managed versions newest
/// first, then the other sources in manifest order, then the custom path.
pub fn find(manifest: &EngineManifest, state: &EngineState) -> Vec<Installation> {
    find_with(manifest, state, &Probe::system())
}

/// The places discovery looks, so tests can point it elsewhere.
pub(crate) struct Probe {
    pub flatpak_roots: Vec<PathBuf>,
    pub applications: Vec<PathBuf>,
    pub path: Option<std::ffi::OsString>,
    pub os: Os,
}

impl Probe {
    fn system() -> Self {
        let home = dirs::home_dir().unwrap_or_default();
        Self {
            flatpak_roots: vec![
                home.join(".local/share/flatpak/app"),
                PathBuf::from("/var/lib/flatpak/app"),
            ],
            applications: vec![PathBuf::from("/Applications"), home.join("Applications")],
            path: std::env::var_os("PATH"),
            os: Os::current(),
        }
    }
}

pub(crate) fn find_with(
    manifest: &EngineManifest,
    state: &EngineState,
    probe: &Probe,
) -> Vec<Installation> {
    let mut out = Vec::new();
    let base = |origin, program: PathBuf| Installation {
        engine: manifest.id.clone(),
        origin,
        version: None,
        program,
        flatpak: None,
        dir: None,
        size: 0,
    };
    let mut managed: Vec<_> = state
        .managed_versions(&manifest.id)
        .iter()
        .filter(|m| m.program.exists())
        .collect();
    irori_core::util::sort_by(&mut managed, |a, b| {
        crate::releases::compare_versions(&b.version, &a.version)
    });
    for m in managed {
        out.push(Installation {
            version: Some(m.version.clone()),
            dir: Some(m.dir.clone()),
            size: m.size,
            ..base(Origin::Managed, m.program.clone())
        });
    }
    if let Some(ext) = state.external_portables.get(&manifest.id)
        && ext.program.exists()
    {
        out.push(Installation {
            version: ext.version.clone(),
            dir: Some(ext.dir.clone()),
            ..base(Origin::ExternalPortable, ext.program.clone())
        });
    }
    let mut probe_buf = PathBuf::with_capacity(128);
    for source in &manifest.sources {
        match source {
            Source::Flatpak { id }
                if probe.os == Os::Linux
                    && probe.flatpak_roots.iter().any(|root| {
                        probe_buf.clear();
                        probe_buf.push(root);
                        probe_buf.push(id);
                        probe_buf.push("current");
                        probe_buf.exists()
                    }) =>
            {
                out.push(Installation {
                    flatpak: Some(id.clone()),
                    ..base(Origin::Flatpak, PathBuf::from("flatpak"))
                });
            }
            Source::Path { names } => {
                if let Some(program) = find_on_path(names, probe.path.as_deref(), &mut probe_buf) {
                    out.push(base(Origin::System, program));
                }
            }
            Source::MacApp { bundle } if probe.os == Os::Macos => {
                if let Some(app) = probe.applications.iter().find_map(|dir| {
                    probe_buf.clear();
                    probe_buf.push(dir);
                    probe_buf.push(bundle);
                    probe_buf.push("Contents/Info.plist");
                    if probe_buf.exists() {
                        probe_buf.pop();
                        probe_buf.pop();
                        Some(probe_buf.clone())
                    } else {
                        None
                    }
                }) {
                    out.push(base(Origin::App, app));
                }
            }
            Source::Windows { paths } if probe.os == Os::Windows => {
                if let Some(program) = paths.iter().map(|p| expand_env(p)).find(|p| p.is_file()) {
                    out.push(base(Origin::Windows, program));
                }
            }
            _ => {}
        }
    }
    if let Some(custom) = state.custom.get(&manifest.id)
        && custom.exists()
    {
        out.push(base(Origin::Custom, custom.clone()));
    }
    out
}

/// Probe `names` in order across `path_env`, reusing `buf` to avoid
/// per-candidate `Path::join` heap allocations on Unix.
fn find_on_path(
    names: &[String],
    path_env: Option<&std::ffi::OsStr>,
    buf: &mut PathBuf,
) -> Option<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        let path_env = path_env?;
        let dirs: Vec<PathBuf> = std::env::split_paths(path_env)
            .filter(|dir| !dir.as_os_str().is_empty() && !is_flatpak_export_dir(dir))
            .collect();
        for name in names {
            if name.is_empty() {
                continue;
            }
            for dir in &dirs {
                buf.clear();
                buf.push(dir);
                buf.push(name);
                if let Ok(meta) = std::fs::metadata(buf.as_path())
                    && meta.is_file()
                    && (meta.permissions().mode() & 0o111) != 0
                {
                    return Some(buf.clone());
                }
            }
        }
        None
    }
    #[cfg(not(unix))]
    {
        let _ = buf;
        let cwd = std::env::current_dir().unwrap_or_default();
        names.iter().find_map(|n| {
            which::which_in(n, path_env, &cwd)
                .ok()
                .filter(|p| !is_flatpak_export(p))
        })
    }
}

/// Flatpak's exported launchers (`…/flatpak/exports/bin/<id>`) are found as
/// Flatpaks already.
#[cfg(unix)]
fn is_flatpak_export_dir(dir: &Path) -> bool {
    let s = dir.to_string_lossy();
    let trimmed = s.trim_end_matches('/');
    trimmed.ends_with("/flatpak/exports/bin") || trimmed.contains("/flatpak/exports/bin/")
}

#[cfg(not(unix))]
fn is_flatpak_export(path: &Path) -> bool {
    path.to_string_lossy().contains("/flatpak/exports/bin/")
}

/// Expand `%VAR%` references.
pub fn expand_env(path: &str) -> PathBuf {
    expand_env_with(path, |name| std::env::var(name).ok())
}

fn expand_env_with(path: &str, lookup: impl Fn(&str) -> Option<String>) -> PathBuf {
    let mut out = String::new();
    let mut rest = path;
    while let Some(start) = rest.find('%') {
        if let Some(before) = rest.get(..start) {
            out.push_str(before);
        }
        let after = rest.get(start + 1..).unwrap_or("");
        match after.find('%') {
            Some(end) => {
                let name = after.get(..end).unwrap_or("");
                match lookup(name) {
                    Some(v) => out.push_str(&v),
                    None => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = after.get(end + 1..).unwrap_or("");
            }
            None => {
                if let Some(tail) = rest.get(start..) {
                    out.push_str(tail);
                }
                rest = "";
            }
        }
    }
    out.push_str(rest);
    PathBuf::from(out)
}

/// Find the program named by `names` inside a managed install folder (two
/// levels deep). A name may contain one `*` and may be an `.app` bundle.
pub fn locate_program(dir: &Path, names: &[String]) -> Option<PathBuf> {
    fn matches(pattern: &str, name: &str) -> bool {
        match pattern.split_once('*') {
            Some((pre, post)) => {
                name.len() >= pre.len() + post.len()
                    && name.starts_with(pre)
                    && name.ends_with(post)
            }
            None => pattern.eq_ignore_ascii_case(name),
        }
    }
    fn walk(dir: &Path, pattern: &str, depth: usize) -> Option<PathBuf> {
        let mut entries: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().collect();
        irori_core::util::sort_by_key(&mut entries, |e| e.file_name());
        for e in &entries {
            let path = e.path();
            if path.is_dir()
                && path
                    .extension()
                    .is_none_or(|x| !x.eq_ignore_ascii_case("app"))
            {
                continue;
            }
            let name = e.file_name();
            if matches(pattern, &name.to_string_lossy()) {
                return Some(path);
            }
        }
        if depth == 0 {
            return None;
        }
        entries
            .iter()
            .filter(|e| e.path().is_dir() && e.path().extension().is_none_or(|x| x != "app"))
            .find_map(|e| walk(&e.path(), pattern, depth - 1))
    }
    if let Some(found) = names.iter().find_map(|n| walk(dir, n, 2)) {
        return Some(found);
    }
    if names.is_empty() {
        return locate_fallback_program(dir);
    }
    None
}

/// Deterministic executable fallback when a user-added remote manifest omits
/// explicit `binaries`: looks for an `.app` bundle (macOS), `.AppImage` / `+x`
/// binary (Linux), or non-helper `.exe` (Windows) up to two levels deep.
fn locate_fallback_program(dir: &Path) -> Option<PathBuf> {
    fn is_helper_exe(lower: &str) -> bool {
        lower.starts_with("unins")
            || lower.contains("crashpad")
            || lower.contains("vc_redist")
            || lower.contains("updater")
            || lower.contains("dxsetup")
    }
    fn collect(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = rd.flatten().collect();
        irori_core::util::sort_by_key(&mut entries, |e| e.file_name());
        for e in &entries {
            let path = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            let lower = name.to_ascii_lowercase();
            if cfg!(target_os = "macos") && path.is_dir() && lower.ends_with(".app") {
                out.push(path);
                continue;
            }
            if path.is_dir() {
                if depth > 0 && !lower.ends_with(".app") {
                    collect(&path, depth - 1, out);
                }
                continue;
            }
            if cfg!(windows) {
                if lower.ends_with(".exe") && !is_helper_exe(&lower) {
                    out.push(path);
                }
            } else if cfg!(target_os = "linux") {
                if lower.ends_with(".appimage") {
                    out.push(path);
                } else {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt as _;
                        let is_exec = path
                            .metadata()
                            .is_ok_and(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0);
                        let skip_ext = lower.ends_with(".so")
                            || lower.contains(".so.")
                            || lower.ends_with(".sh")
                            || lower.ends_with(".txt")
                            || lower.ends_with(".md");
                        if is_exec && !skip_ext {
                            out.push(path);
                        }
                    }
                }
            }
        }
    }
    let mut candidates = Vec::new();
    collect(dir, 2, &mut candidates);
    // Prefer AppImage on Linux, then shallower depth, then lexicographic order.
    irori_core::util::sort_by_key(&mut candidates, |p| {
        let is_appimage = p.file_name().is_some_and(|n| {
            n.to_string_lossy()
                .to_ascii_lowercase()
                .ends_with(".appimage")
        });
        let depth = p.components().count();
        (!is_appimage, depth, p.clone())
    });
    candidates.into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::state::ManagedInstall;

    #[cfg(unix)]
    fn manifest() -> EngineManifest {
        EngineManifest::parse(
            &serde_json::json!({
                "id": "emu", "name": "Emu", "license": "MIT", "systems": ["nes"],
                "sources": [
                    {"type": "flatpak", "id": "org.example.Emu"},
                    {"type": "path", "names": ["emu"]},
                    {"type": "macApp", "bundle": "Emu.app"}
                ]
            })
            .to_string(),
        )
        .unwrap()
    }

    // Flatpaks and `PATH` lookups of extensionless programs are Unix things.
    #[cfg(unix)]
    #[test]
    fn finds_managed_flatpak_path_and_custom_installs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("flatpak/org.example.Emu/current")).unwrap();
        std::fs::create_dir_all(root.join("bin")).unwrap();
        let bin = root.join("bin/emu");
        std::fs::write(&bin, b"#!/bin/sh").unwrap();
        crate::archive::make_executable(&bin).unwrap();
        let v1 = root.join("managed/1.0/emu");
        let v2 = root.join("managed/1.10/emu");
        for p in [&v1, &v2] {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        }
        let custom = root.join("custom-emu");
        std::fs::write(&custom, b"x").unwrap();
        let mut state = EngineState::default();
        state.managed.insert(
            "emu".into(),
            ["1.0", "1.10", "2.0"]
                .iter()
                .map(|v| ManagedInstall {
                    version: v.to_string(),
                    dir: root.join("managed").join(v),
                    program: root.join("managed").join(v).join("emu"),
                    size: 1,
                    installed_at: String::new(),
                    url: String::new(),
                })
                .collect(),
        );
        state.custom.insert("emu".into(), custom.clone());
        let probe = Probe {
            flatpak_roots: vec![root.join("flatpak")],
            applications: vec![],
            path: Some(root.join("bin").into_os_string()),
            os: Os::Linux,
        };
        let found = find_with(&manifest(), &state, &probe);
        let ids: Vec<String> = found.iter().map(Installation::id).collect();
        // 2.0's program is missing, so it is not offered.
        assert_eq!(
            ids,
            ["managed:1.10", "managed:1.0", "flatpak", "system", "custom"]
        );
        assert_eq!(found[2].flatpak.as_deref(), Some("org.example.Emu"));
        assert_eq!(found[3].program, bin);
    }

    #[test]
    fn locates_programs_by_name_and_wildcard() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("Dolphin-x64")).unwrap();
        std::fs::write(dir.path().join("Dolphin-x64/Dolphin.exe"), b"MZ").unwrap();
        std::fs::write(
            dir.path().join("PPSSPP-v1.20-anylinux-x86_64.AppImage"),
            b"x",
        )
        .unwrap();
        assert_eq!(
            locate_program(dir.path(), &["Dolphin.exe".into()]).unwrap(),
            dir.path().join("Dolphin-x64/Dolphin.exe")
        );
        assert!(locate_program(dir.path(), &["PPSSPP-*.AppImage".into()]).is_some());
        assert!(locate_program(dir.path(), &["nothing".into()]).is_none());

        // A directory sharing the executable's name (`bigpemu/bigpemu`) must be
        // descended into rather than returned as the program, while `.app`
        // bundles are still matched as directories.
        std::fs::create_dir_all(dir.path().join("bigpemu")).unwrap();
        std::fs::write(dir.path().join("bigpemu/bigpemu"), b"ELF").unwrap();
        assert_eq!(
            locate_program(dir.path(), &["bigpemu".into()]).unwrap(),
            dir.path().join("bigpemu/bigpemu")
        );
        std::fs::create_dir_all(dir.path().join("SameBoy.app/Contents")).unwrap();
        assert_eq!(
            locate_program(dir.path(), &["SameBoy.app".into()]).unwrap(),
            dir.path().join("SameBoy.app")
        );
    }

    #[test]
    fn expands_windows_variables() {
        let lookup = |name: &str| (name == "IRORI_TEST_DIR").then(|| "C:\\Games".to_string());
        assert_eq!(
            expand_env_with("%IRORI_TEST_DIR%\\Emu\\emu.exe", lookup),
            PathBuf::from("C:\\Games\\Emu\\emu.exe")
        );
        assert_eq!(
            expand_env_with("%NOPE_X%\\a", lookup),
            PathBuf::from("%NOPE_X%\\a")
        );
    }
}
