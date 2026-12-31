//! Flatpak host desktop-entry scanner and batched program presence probe.
//!
//! Uses strictly static (`&'static str`) POSIX `sh` scripts invoked via
//! `flatpak-spawn --host sh -c`, passing all dynamic arguments strictly through
//! `"$@"` (zero string interpolation), NUL-framed output records, per-file size
//! caps, and bounded wall-clock timeouts and stdout capture limits.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;

use crate::host;
use crate::process::{self, CommandSpec, RunOptions};

use super::{
    DesktopAppsHostState, InstalledDesktopApp, build_app_from_desktop, icons, parse,
    parse_current_desktops, sort_desktop_apps,
};

const HOST_SCAN_TIMEOUT: Duration = Duration::from_secs(15);
const HOST_PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const HOST_SCAN_CAPTURE_LIMIT: usize = 8 * 1024 * 1024;
const HOST_PROBE_CAPTURE_LIMIT: usize = 1024 * 1024;

/// Static script that enumerates host `.desktop` files under XDG application
/// directories (depth <= 8, size <= 256 KiB) as NUL-framed records.
const HOST_SCAN_SCRIPT: &str = r#"
printf 'H\0%s\0%s\0\n' "${XDG_CURRENT_DESKTOP:-}" "${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}"
data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
data_dirs="${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
scan_root() {
    root="$1"
    [ -d "$root" ] || return 0
    find -L "$root" -maxdepth 8 -type f -name '*.desktop' -size -262145c 2>/dev/null | sort | while IFS= read -r f; do
        rel="${f#"$root"/}"
        id=$(printf '%s' "$rel" | tr '/' '-')
        printf 'F\0%s\0%s\0\n' "$id" "$f"
        cat "$f" 2>/dev/null || true
        printf '\n\0END\0\n'
    done
}
scan_root "$data_home/applications"
old_ifs="$IFS"
IFS=':'
for d in $data_dirs; do
    IFS="$old_ifs"
    [ -n "$d" ] && scan_root "$d/applications"
    IFS=':'
done
IFS="$old_ifs"
"#;

/// Static script that probes candidate executables passed strictly via `"$@"`,
/// emitting one NUL-framed `P\0<query>\0<resolved_path>\0` line per present
/// program.
const HOST_PROBE_PROGRAMS_SCRIPT: &str = r#"
for p in "$@"; do
    case "$p" in
        */*)
            if [ -f "$p" ] && [ -x "$p" ]; then
                printf 'P\0%s\0%s\0\n' "$p" "$p"
            fi
            ;;
        *)
            found=$(command -v "$p" 2>/dev/null || true)
            case "$found" in
                /*) printf 'P\0%s\0%s\0\n' "$p" "$found" ;;
            esac
            ;;
    esac
done
"#;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct HostScanBundle {
    pub current_desktops: Vec<String>,
    pub locale: Option<String>,
    pub files: Vec<(String, PathBuf, String)>,
}

/// Parse NUL-framed output emitted by [`HOST_SCAN_SCRIPT`].
pub(crate) fn parse_host_scan_output(stdout: &str) -> HostScanBundle {
    let mut bundle = HostScanBundle::default();
    let mut current: Option<(String, PathBuf, String)> = None;

    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix("H\0") {
            let mut parts = rest.split('\0');
            let desktops = parts.next();
            let locale = parts
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != "C" && *s != "POSIX")
                .map(ToOwned::to_owned);
            bundle.current_desktops = parse_current_desktops(desktops);
            bundle.locale = locale;
            continue;
        }
        if line == "\0END\0" {
            if let Some(entry) = current.take() {
                bundle.files.push(entry);
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("F\0") {
            if let Some(prev) = current.take() {
                bundle.files.push(prev);
            }
            let mut parts = rest.split('\0');
            if let (Some(id), Some(path)) = (parts.next(), parts.next())
                && !id.is_empty()
                && !path.is_empty()
            {
                current = Some((id.to_string(), PathBuf::from(path), String::new()));
            }
            continue;
        }
        if let Some((_, _, body)) = &mut current {
            body.push_str(line);
            body.push('\n');
        }
    }
    if let Some(entry) = current {
        bundle.files.push(entry);
    }
    bundle
}

/// Parse NUL-framed output emitted by [`HOST_PROBE_PROGRAMS_SCRIPT`].
pub(crate) fn parse_host_program_probe(stdout: &str) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix("P\0") {
            let mut parts = rest.split('\0');
            if let (Some(query), Some(resolved)) = (parts.next(), parts.next())
                && !query.is_empty()
                && resolved.starts_with('/')
            {
                map.insert(query.to_string(), PathBuf::from(resolved));
            }
        }
    }
    map
}

/// Batch-probe a list of program names/paths on the host in a single
/// `flatpak-spawn --host` invocation. Returns `None` when host spawn is
/// unavailable or the probe fails/times out.
pub async fn probe_host_programs(programs: &[String]) -> Option<HashMap<String, PathBuf>> {
    if !cfg!(target_os = "linux") || programs.is_empty() {
        return Some(HashMap::new());
    }
    if host::is_flatpak() && !host::can_spawn_host().await {
        return None;
    }
    let mut unique = Vec::new();
    let mut seen = HashSet::new();
    for p in programs {
        if !p.is_empty() && !p.contains('\0') && seen.insert(p.as_str()) {
            unique.push(p.clone());
        }
    }
    if unique.is_empty() {
        return Some(HashMap::new());
    }
    let mut spec = CommandSpec::new("sh").args(["-c", HOST_PROBE_PROGRAMS_SCRIPT, "sh"]);
    for prog in &unique {
        spec = spec.arg(prog);
    }
    let wrapped = host::command(spec);
    let opts = RunOptions {
        capture_limit: Some(HOST_PROBE_CAPTURE_LIMIT),
        ..Default::default()
    };
    let (out, timed_out) = process::run_with_timeout(&wrapped, opts, HOST_PROBE_TIMEOUT)
        .await
        .ok()?;
    if timed_out || out.aborted || !out.success() {
        return None;
    }
    Some(parse_host_program_probe(&out.stdout))
}

/// Scan host `.desktop` entries from inside a Flatpak sandbox.
pub(crate) async fn scan_flatpak_host() -> Result<DesktopAppsHostState> {
    if !host::can_spawn_host().await {
        return Ok(DesktopAppsHostState::HostSpawnBlocked);
    }
    let spec = host::flatpak_spawn(
        CommandSpec::new("sh").args(["-c", HOST_SCAN_SCRIPT, "sh"]),
        false,
    );
    let opts = RunOptions {
        capture_limit: Some(HOST_SCAN_CAPTURE_LIMIT),
        ..Default::default()
    };
    let (out, timed_out) = process::run_with_timeout(&spec, opts, HOST_SCAN_TIMEOUT).await?;
    if timed_out {
        anyhow::bail!("Scanning host applications timed out");
    }
    if !out.success() {
        anyhow::bail!("{}", out.error_summary());
    }
    let bundle = parse_host_scan_output(&out.stdout);

    // Collect candidate programs in a first pass so we verify all of them in a
    // single batched host subprocess.
    let mut seen_ids = HashSet::new();
    let mut deduped: Vec<(String, PathBuf, String)> = Vec::new();
    let mut candidates = Vec::new();
    for (id, path, contents) in bundle.files {
        if !seen_ids.insert(id.clone()) {
            continue;
        }
        if let Some(raw) = parse::parse_desktop_entry(&contents, bundle.locale.as_deref()) {
            if let Some(te) = raw.try_exec {
                candidates.push(te);
            }
            if let Some(exec) = raw.exec.as_deref()
                && let Some((prog, args)) =
                    parse::parse_exec(exec, raw.name.as_deref().unwrap_or(""), None, Some(&path))
            {
                let (eff, _) = parse::effective_program(&prog, &args);
                candidates.push(eff.to_string());
                if eff.starts_with("/nix/store/")
                    && let Some(cmd) = Path::new(eff).file_name().and_then(|n| n.to_str())
                {
                    candidates.push(cmd.to_string());
                }
            }
        }
        deduped.push((id, path, contents));
    }

    let present = probe_host_programs(&candidates).await.unwrap_or_default();
    let icon_dirs = icons::xdg_icon_search_dirs();
    let flatpak_exports = crate::flatpak::flatpak_export_roots();
    let current_desktops = bundle.current_desktops;
    let locale = bundle.locale;

    let apps: Vec<InstalledDesktopApp> = irori_core::task::spawn_blocking(move || {
        let mut icon_cache = HashMap::new();
        let lookup = |name: &str| present.get(name).cloned();
        let ctx = super::ScanContext {
            flatpak_export_dirs: &flatpak_exports,
            current_desktops: &current_desktops,
            locale: locale.as_deref(),
            program_lookup: &lookup,
            icon_dirs: &icon_dirs,
        };
        let mut apps = Vec::new();
        for (id, path, contents) in deduped {
            if let Some(app) = build_app_from_desktop(&id, &path, &contents, &ctx, &mut icon_cache)
            {
                apps.push(app);
            }
        }
        sort_desktop_apps(&mut apps);
        apps
    })
    .await?;

    Ok(DesktopAppsHostState::Ready(apps))
}
