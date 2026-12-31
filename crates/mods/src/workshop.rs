//! Steam Workshop adapter backed by the optional external `aurelia` CLI.
//!
//! Strictly opt-in: callers must verify `iroriSteamUseAurelia` is enabled
//! before invoking these helpers. Never passes Steam credentials in CLI
//! arguments or environment variables.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use irori_core::{
    AureliaAuthRequired, Paths,
    cmd_spec::{CancellationToken, CommandSpec},
};
use irori_core_io::{
    host,
    process::{self, RunOptions},
};
use irori_settings_schema::AppSettings;
use serde::Deserialize;
use serde_json::Value;

use crate::provider::ModSort;

const QUERY_TIMEOUT: Duration = Duration::from_secs(45);
const INSTALL_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const CAPTURE_LIMIT_BYTES: usize = 4 * 1024 * 1024;
const AUTH_REQUIRED_EXIT_CODE: i32 = 77;

/// A located `aurelia` binary for Workshop commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AureliaBinary {
    pub path: PathBuf,
    pub on_host: bool,
}

/// One Steam Workshop item returned by `aurelia --json workshop {browse,list,info}`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct WorkshopItem {
    pub id: u64,
    pub app_id: u32,
    pub title: String,
    pub file_size: u64,
    pub time_updated: i64,
    pub preview_url: String,
    pub short_description: String,
    pub tags: Vec<String>,
    pub creator_name: String,
    pub subscriptions: u32,
    pub lifetime_subscriptions: u32,
    pub favorited: u32,
    pub votes_up: u32,
}

/// Paginated browse response from `aurelia --json workshop browse <app_id>`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct WorkshopBrowsePage {
    pub app_id: u32,
    pub total: u32,
    pub next_cursor: String,
    pub items: Vec<WorkshopItem>,
}

/// Installed vs subscribed state for one Workshop item.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct WorkshopStatusItem {
    pub id: u64,
    pub title: String,
    pub installed: bool,
    pub subscribed: bool,
    pub update_available: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct StatusResponse {
    items: Vec<WorkshopStatusItem>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SubscribedResponse {
    subscribed: Vec<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct UnsubscribedResponse {
    unsubscribed: Vec<u64>,
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        path.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

fn managed_binary() -> PathBuf {
    let bin = if cfg!(windows) {
        "aurelia.exe"
    } else {
        "aurelia"
    };
    Paths::get().tools_dir().join("aurelia").join(bin)
}

/// Locate the configured/managed/PATH `aurelia` binary when `iroriSteamUseAurelia`
/// is enabled. Returns `None` while disabled so zero probes happen when off.
pub async fn locate_aurelia(settings: &AppSettings) -> Option<AureliaBinary> {
    if !settings.steam_use_aurelia {
        return None;
    }
    if let Some(custom) = settings
        .aurelia_path
        .as_ref()
        .filter(|p| !p.as_os_str().is_empty())
    {
        let expanded = irori_core::paths::expand_home(&custom.to_string_lossy());
        if is_executable(&expanded) {
            return Some(AureliaBinary {
                path: expanded,
                on_host: false,
            });
        }
    }
    let managed = managed_binary();
    if is_executable(&managed) {
        return Some(AureliaBinary {
            path: managed,
            on_host: false,
        });
    }
    if cfg!(target_os = "linux") && host::is_flatpak() {
        return host::find_program("aurelia")
            .await
            .map(|path| AureliaBinary {
                path,
                on_host: true,
            });
    }
    irori_core::task::spawn_blocking(|| {
        which::which("aurelia")
            .ok()
            .filter(|p| is_executable(p))
            .map(|path| AureliaBinary {
                path,
                on_host: false,
            })
    })
    .await
    .ok()
    .flatten()
}

fn build_spec(bin: &AureliaBinary, args: impl IntoIterator<Item = OsString>) -> CommandSpec {
    let spec = CommandSpec::new(&bin.path).arg("--json").args(args);
    if bin.on_host {
        host::flatpak_spawn(spec, true)
    } else {
        spec
    }
}

fn sort_arg(sort: ModSort) -> &'static str {
    match sort {
        ModSort::Popular => "trend",
        ModSort::Updated => "recent",
        ModSort::Downloads => "subscriptions",
        ModSort::Endorsements => "vote",
    }
}

fn extract_error(stdout: &str, stderr: &str, code: Option<i32>) -> anyhow::Error {
    for stream in [stderr, stdout] {
        for line in stream.lines().rev() {
            let trimmed = line.trim();
            if trimmed.starts_with('{')
                && let Ok(v) = irori_core_io::json_store::from_str::<Value>(trimmed)
                && let Some(msg) = v
                    .get("error")
                    .or_else(|| v.get("message"))
                    .and_then(Value::as_str)
            {
                let error_type = v.get("type").and_then(Value::as_str);
                let hint = v.get("hint").and_then(Value::as_str).map(str::to_string);
                if error_type == Some("auth_required") || code == Some(AUTH_REQUIRED_EXIT_CODE) {
                    return AureliaAuthRequired::new(format!("Aurelia: {msg}"), hint).into();
                }
                return anyhow!("Aurelia: {msg}");
            }
        }
    }
    if code == Some(AUTH_REQUIRED_EXIT_CODE) {
        let plain = stderr.trim();
        let msg = if plain.is_empty() {
            "Aurelia: not logged in".to_string()
        } else {
            format!("Aurelia: {plain}")
        };
        return AureliaAuthRequired::new(msg, Some("run `aurelia login`".into())).into();
    }
    let code_label = code.map_or_else(|| "signal".to_string(), |c| c.to_string());
    let plain = stderr.trim();
    if !plain.is_empty() {
        return anyhow!("Aurelia failed (exit {code_label}): {plain}");
    }
    anyhow!("Aurelia exited with status {code_label}")
}

async fn run_json<T: serde::de::DeserializeOwned>(
    bin: &AureliaBinary,
    args: Vec<OsString>,
    timeout: Duration,
    cancel: Option<CancellationToken>,
    what: &str,
) -> Result<T> {
    let spec = build_spec(bin, args);
    let mut opts = RunOptions {
        capture_limit: Some(CAPTURE_LIMIT_BYTES),
        ..Default::default()
    };
    if let Some(token) = cancel {
        opts = opts.cancel(token);
    }
    let (output, timed_out) = process::run_with_timeout(&spec, opts, timeout)
        .await
        .with_context(|| format!("Running Aurelia ({what}) failed"))?;
    if timed_out {
        bail!("Workshop operation ({what}) timed out");
    }
    if output.aborted {
        bail!("Workshop operation cancelled");
    }
    if output.code != Some(0) {
        return Err(extract_error(&output.stdout, &output.stderr, output.code));
    }
    irori_core_io::json_store::from_str(output.stdout.trim())
        .with_context(|| format!("Couldn't parse Aurelia JSON output for {what}"))
}

/// Browse/search Steam Workshop items for `app_id`.
pub async fn browse(
    bin: &AureliaBinary,
    app_id: u32,
    query: &str,
    sort: ModSort,
    count: u32,
    cursor: &str,
) -> Result<WorkshopBrowsePage> {
    let mut args = vec![
        OsString::from("workshop"),
        OsString::from("browse"),
        OsString::from(app_id.to_string()),
        OsString::from("--sort"),
        OsString::from(sort_arg(sort)),
        OsString::from("--count"),
        OsString::from(count.clamp(1, 100).to_string()),
        OsString::from("--cursor"),
        OsString::from(if cursor.is_empty() { "*" } else { cursor }),
    ];
    let q = query.trim();
    if !q.is_empty() {
        args.push(OsString::from("--search"));
        args.push(OsString::from(q));
    }
    run_json(bin, args, QUERY_TIMEOUT, None, "workshop browse").await
}

/// List subscribed Steam Workshop items for `app_id`.
pub async fn list(bin: &AureliaBinary, app_id: u32) -> Result<Vec<WorkshopItem>> {
    let args = vec![
        OsString::from("workshop"),
        OsString::from("list"),
        OsString::from(app_id.to_string()),
    ];
    run_json(bin, args, QUERY_TIMEOUT, None, "workshop list").await
}

/// Installed vs subscribed Workshop items for `app_id`.
pub async fn status(bin: &AureliaBinary, app_id: u32) -> Result<Vec<WorkshopStatusItem>> {
    let args = vec![
        OsString::from("workshop"),
        OsString::from("status"),
        OsString::from(app_id.to_string()),
    ];
    let resp: StatusResponse = run_json(bin, args, QUERY_TIMEOUT, None, "workshop status").await?;
    Ok(resp.items)
}

/// 1-click "Subscribe & Install": calls `aurelia --json workshop subscribe --install <id>`.
pub async fn subscribe_and_install(
    bin: &AureliaBinary,
    published_file_id: u64,
    cancel: Option<CancellationToken>,
) -> Result<Vec<u64>> {
    let args = vec![
        OsString::from("workshop"),
        OsString::from("subscribe"),
        OsString::from("--install"),
        OsString::from(published_file_id.to_string()),
    ];
    let resp: SubscribedResponse =
        run_json(bin, args, INSTALL_TIMEOUT, cancel, "workshop subscribe").await?;
    Ok(resp.subscribed)
}

/// Unsubscribe from a Workshop item and remove its local files if installed.
pub async fn unsubscribe(bin: &AureliaBinary, published_file_id: u64) -> Result<Vec<u64>> {
    let args = vec![
        OsString::from("workshop"),
        OsString::from("unsubscribe"),
        OsString::from(published_file_id.to_string()),
    ];
    let resp: UnsubscribedResponse =
        run_json(bin, args, QUERY_TIMEOUT, None, "workshop unsubscribe").await?;
    // Best-effort uninstall of local workshop payload; unsubscribe already succeeded.
    let uninstall_args = vec![
        OsString::from("workshop"),
        OsString::from("uninstall"),
        OsString::from(published_file_id.to_string()),
    ];
    let spec = build_spec(bin, uninstall_args);
    let _ = process::run_with_timeout(&spec, RunOptions::default(), QUERY_TIMEOUT).await;
    Ok(resp.unsubscribed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn write_mock(dir: &Path) -> PathBuf {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let p = dir.join("aurelia");
            std::fs::write(
                &p,
                r#"#!/bin/sh
if [ "$1" = "--json" ]; then shift; fi
case "$2" in
  browse)
    printf '{"app_id":620,"total":1,"next_cursor":"*","items":[{"id":777,"app_id":620,"title":"Portal Mod","file_size":2048,"creator_name":"GLaDOS","subscriptions":42,"votes_up":10}]}\n'
    ;;
  status)
    printf '{"app_id":620,"items":[{"id":777,"title":"Portal Mod","installed":true,"subscribed":true,"update_available":false}]}\n'
    ;;
  subscribe)
    printf '{"subscribed":[777],"installed":true}\n'
    ;;
  unsubscribe)
    printf '{"unsubscribed":[777]}\n'
    ;;
  uninstall)
    printf '{"uninstalled":[777]}\n'
    ;;
  *)
    exit 1
    ;;
esac
"#,
            )
            .unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        }
        #[cfg(windows)]
        {
            let p = dir.join("aurelia.cmd");
            std::fs::write(
                &p,
                "@echo off\r\nif \"%1\"==\"--json\" shift\r\nif \"%2\"==\"browse\" (echo {\"app_id\":620,\"total\":1,\"next_cursor\":\"*\",\"items\":[{\"id\":777,\"app_id\":620,\"title\":\"Portal Mod\",\"file_size\":2048,\"creator_name\":\"GLaDOS\",\"subscriptions\":42,\"votes_up\":10}]} & exit /b 0)\r\nif \"%2\"==\"status\" (echo {\"app_id\":620,\"items\":[{\"id\":777,\"title\":\"Portal Mod\",\"installed\":true,\"subscribed\":true,\"update_available\":false}]} & exit /b 0)\r\nif \"%2\"==\"subscribe\" (echo {\"subscribed\":[777],\"installed\":true} & exit /b 0)\r\nif \"%2\"==\"unsubscribe\" (echo {\"unsubscribed\":[777]} & exit /b 0)\r\nif \"%2\"==\"uninstall\" (echo {\"uninstalled\":[777]} & exit /b 0)\r\nexit /b 1\r\n",
            )
            .unwrap();
            p
        }
    }

    #[tokio::test]
    async fn workshop_adapter_roundtrips_browse_status_subscribe_and_unsubscribe() {
        let dir = TempDir::new().unwrap();
        let bin = AureliaBinary {
            path: write_mock(dir.path()),
            on_host: false,
        };
        let page = browse(&bin, 620, "Portal", ModSort::Popular, 20, "*")
            .await
            .unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.items[0].id, 777);
        assert_eq!(page.items[0].title, "Portal Mod");

        let st = status(&bin, 620).await.unwrap();
        assert_eq!(st.len(), 1);
        assert!(st[0].installed && st[0].subscribed);

        assert_eq!(
            subscribe_and_install(&bin, 777, None).await.unwrap(),
            vec![777]
        );
        assert_eq!(unsubscribe(&bin, 777).await.unwrap(), vec![777]);
    }

    #[tokio::test]
    async fn locate_returns_none_when_aurelia_disabled() {
        let settings = AppSettings::default();
        assert!(!settings.steam_use_aurelia);
        assert!(locate_aurelia(&settings).await.is_none());
    }

    #[test]
    fn extract_error_preserves_auth_required_type_and_exit_77() {
        let err = extract_error(
            r#"{"error":"not logged in","type":"auth_required","hint":"run `aurelia login`"}"#,
            "",
            Some(77),
        );
        let auth = AureliaAuthRequired::of(&err).expect("expected AureliaAuthRequired");
        assert_eq!(auth.message, "Aurelia: not logged in");
        assert_eq!(auth.hint.as_deref(), Some("run `aurelia login`"));

        let err_code_only = extract_error("", "not logged in", Some(77));
        assert!(AureliaAuthRequired::of(&err_code_only).is_some());

        let err_other = extract_error(
            r#"{"error":"network timeout","type":"timeout"}"#,
            "",
            Some(82),
        );
        assert!(AureliaAuthRequired::of(&err_other).is_none());
    }
}
