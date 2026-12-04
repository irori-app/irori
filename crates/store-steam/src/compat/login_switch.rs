//! Safe Steam client account switching via `config/loginusers.vdf` and
//! `registry.vdf` (or the Windows registry `AutoLoginUser` key).
//!
//! Steam reads both `config/loginusers.vdf` (`MostRecent` + `AllowAutoLogin`)
//! and `AutoLoginUser` (`registry.vdf` on macOS/Linux, `HKCU\Software\Valve\Steam`
//! on Windows) at startup to decide which remembered account logs in
//! automatically. Splicing only those keys while Steam is closed, with
//! `.irori-backup` copies and read-back verification, lets Irori launch a game
//! under the right Steam account without touching passwords, tokens, or other
//! accounts.

#[cfg(any(not(windows), test))]
mod registry;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::SteamAutoLoginRequired;
use irori_runtime::vdf::{self, Vdf};

use super::mapping::{Node, Splice, Value, find, insert_before_close, leaf, parse_strict, quote};
use super::{close_steam, edit_file, steam_running};

const MIN_STEAMID64: u64 = 76_561_197_960_265_728;

/// One local Steam account entry from `config/loginusers.vdf`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalSteamUser {
    pub steamid: String,
    pub account_name: String,
    pub persona_name: String,
    pub remember_password: bool,
    pub allow_auto_login: bool,
    pub most_recent: bool,
}

fn loginusers_file(steam_dir: &Path) -> PathBuf {
    steam_dir.join("config").join("loginusers.vdf")
}

fn loginusers_backup(steam_dir: &Path) -> PathBuf {
    steam_dir.join("config").join("loginusers.vdf.irori-backup")
}

/// Parse all valid local users from `loginusers.vdf` text.
pub(crate) fn parse_local_users(text: &str) -> Vec<LocalSteamUser> {
    let doc = vdf::parse(text);
    let Some(users) = doc.get("users").map(Vdf::entries) else {
        return Vec::new();
    };
    users
        .iter()
        .filter_map(|(steamid, entry)| {
            let trimmed = steamid.trim();
            let parsed = trimmed.parse::<u64>().ok()?;
            if parsed < MIN_STEAMID64 {
                return None;
            }
            let get = |k: &str| {
                entry
                    .get(k)
                    .and_then(Vdf::as_str)
                    .map(str::trim)
                    .unwrap_or("")
            };
            Some(LocalSteamUser {
                steamid: trimmed.to_string(),
                account_name: get("AccountName").to_string(),
                persona_name: get("PersonaName").to_string(),
                remember_password: get("RememberPassword") == "1",
                allow_auto_login: get("AllowAutoLogin") == "1",
                most_recent: get("MostRecent") == "1",
            })
        })
        .collect()
}

/// Read all local Steam accounts from `config/loginusers.vdf`. Blocking.
pub(crate) fn local_users(steam_dir: &Path) -> Vec<LocalSteamUser> {
    let Ok(text) = std::fs::read_to_string(loginusers_file(steam_dir)) else {
        return Vec::new();
    };
    parse_local_users(&text)
}

/// Rewrite `loginusers.vdf` so `target_steamid` is `MostRecent = "1"`,
/// `AllowAutoLogin = "1"`, and has an updated `Timestamp`, while every other
/// user has `MostRecent = "0"`. Leaves all other keys, comments, and spacing
/// intact.
pub(crate) fn set_most_recent_user(
    text: &str,
    target_steamid: &str,
    timestamp: u64,
) -> Result<String> {
    if target_steamid.is_empty() || !target_steamid.bytes().all(|b| b.is_ascii_digit()) {
        bail!("“{target_steamid}” is not a valid SteamID64");
    }
    let root = parse_strict(text).context("Steam's loginusers.vdf could not be read")?;
    let Some(users_node) = find(&root, "users") else {
        bail!("Steam's loginusers.vdf has no users section");
    };
    let Value::Obj {
        children: user_entries,
        ..
    } = &users_node.value
    else {
        bail!("Steam's loginusers.vdf has an unexpected layout");
    };

    let Some(target_node) = find(user_entries, target_steamid) else {
        return Err(SteamAutoLoginRequired::new(None).into());
    };
    let Value::Obj {
        children: target_fields,
        ..
    } = &target_node.value
    else {
        bail!("Steam's loginusers.vdf has an unexpected layout for {target_steamid}");
    };
    let remembered = find(target_fields, "RememberPassword")
        .is_some_and(|n| matches!(&n.value, Value::Str { text, .. } if text.trim() == "1"));
    if !remembered {
        let display = find(target_fields, "PersonaName")
            .and_then(|n| match &n.value {
                Value::Str { text, .. } if !text.trim().is_empty() => Some(text.trim().to_string()),
                _ => None,
            })
            .unwrap_or_else(|| target_steamid.to_string());
        return Err(SteamAutoLoginRequired::new(Some(display)).into());
    }

    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let ts = timestamp.to_string();
    let mut splices: Vec<Splice> = Vec::new();

    for entry in user_entries {
        let Value::Obj {
            children: fields,
            close,
            ..
        } = &entry.value
        else {
            continue;
        };
        if entry.key == target_steamid {
            let mut insertions = String::new();
            for (key, desired) in [
                ("MostRecent", "1"),
                ("AllowAutoLogin", "1"),
                ("Timestamp", ts.as_str()),
            ] {
                match find(fields, key) {
                    Some(Node {
                        value:
                            Value::Str {
                                start,
                                end,
                                text: current,
                            },
                        ..
                    }) if current != desired => {
                        splices.push(Splice {
                            start: *start,
                            end: *end,
                            with: quote(desired),
                        });
                    }
                    None => {
                        insertions.push_str(&leaf(key, desired, 2, nl));
                    }
                    _ => {}
                }
            }
            if !insertions.is_empty() {
                splices.push(insert_before_close(text, *close, insertions, 2, nl));
            }
        } else if let Some(Node {
            value:
                Value::Str {
                    start,
                    end,
                    text: current,
                },
            ..
        }) = find(fields, "MostRecent")
            && current != "0"
        {
            splices.push(Splice {
                start: *start,
                end: *end,
                with: quote("0"),
            });
        }
    }

    if splices.is_empty() {
        return Ok(text.to_string());
    }

    // Apply from highest byte offset to lowest so earlier offsets stay valid.
    splices.sort_by_key(|b| std::cmp::Reverse(b.start));
    let mut edited = text.to_string();
    for splice in splices {
        edited = splice.apply(&edited);
    }

    verify_switched(&edited, target_steamid)?;
    Ok(edited)
}

fn verify_switched(edited: &str, target_steamid: &str) -> Result<()> {
    let users = parse_local_users(edited);
    let Some(target) = users.iter().find(|u| u.steamid == target_steamid) else {
        bail!("Steam's loginusers.vdf lost the target account after editing");
    };
    if !target.most_recent || !target.allow_auto_login {
        bail!("Steam's loginusers.vdf did not record the switched account");
    }
    if users
        .iter()
        .any(|u| u.steamid != target_steamid && u.most_recent)
    {
        bail!("Steam's loginusers.vdf still marked another account as most recent");
    }
    Ok(())
}

trait SwitchHost {
    async fn is_steam_running(&self) -> Result<bool>;
    async fn shutdown_steam(&self, steam_dir: &Path) -> Result<()>;
    async fn current_auto_login_user(&self, steam_dir: &Path) -> Result<Option<String>>;
    async fn apply_auto_login_user(&self, steam_dir: &Path, account_name: &str) -> Result<bool>;
}

struct SystemHost;

impl SwitchHost for SystemHost {
    async fn is_steam_running(&self) -> Result<bool> {
        steam_running().await
    }

    async fn shutdown_steam(&self, steam_dir: &Path) -> Result<()> {
        close_steam(steam_dir).await
    }

    async fn current_auto_login_user(&self, steam_dir: &Path) -> Result<Option<String>> {
        #[cfg(windows)]
        {
            let _ = steam_dir;
            Ok(query_windows_auto_login_user().await)
        }
        #[cfg(not(windows))]
        {
            let dir = steam_dir.to_path_buf();
            Ok(
                tokio::task::spawn_blocking(move || registry::read_registry_auto_login_user(&dir))
                    .await?,
            )
        }
    }

    async fn apply_auto_login_user(&self, steam_dir: &Path, account_name: &str) -> Result<bool> {
        #[cfg(windows)]
        {
            let _ = steam_dir;
            Ok(set_windows_auto_login_user(account_name).await)
        }
        #[cfg(not(windows))]
        {
            let dir = steam_dir.to_path_buf();
            let account = account_name.to_string();
            tokio::task::spawn_blocking(move || {
                registry::write_registry_auto_login_user(&dir, &account)
            })
            .await?
        }
    }
}

/// Prepare the local Steam client to launch a game or run a client action as
/// `target_steamid`.
///
/// Returns `Ok(false)` when both `loginusers.vdf` (`MostRecent == "1"`) and
/// `AutoLoginUser` (`registry.vdf` on macOS/Linux, Windows registry on Windows)
/// already match `target_steamid`, or `Ok(true)` when Steam's files were
/// updated to switch accounts.
pub(crate) async fn prepare_account_for_launch(
    steam_dir: &Path,
    target_steamid: &str,
    other_steam_game_running: bool,
) -> Result<bool> {
    prepare_account_for_launch_with(
        steam_dir,
        target_steamid,
        other_steam_game_running,
        irori_core::platform::in_steam_gamepad_ui(),
        irori_core::util::unix_now(),
        &SystemHost,
    )
    .await
}

async fn prepare_account_for_launch_with<H: SwitchHost>(
    steam_dir: &Path,
    target_steamid: &str,
    other_steam_game_running: bool,
    in_gamepad_ui: bool,
    now: u64,
    host: &H,
) -> Result<bool> {
    let dir = steam_dir.to_path_buf();
    let target_id = target_steamid.to_string();
    let target_user = tokio::task::spawn_blocking(move || {
        local_users(&dir)
            .into_iter()
            .find(|u| u.steamid == target_id)
    })
    .await?;

    let Some(target_user) = target_user else {
        return Err(SteamAutoLoginRequired::new(None).into());
    };

    let auto_login_matches = if target_user.account_name.is_empty() {
        true
    } else {
        host.current_auto_login_user(steam_dir).await?.as_deref()
            == Some(target_user.account_name.as_str())
    };
    if target_user.most_recent
        && auto_login_matches
        && (!target_user.remember_password || target_user.allow_auto_login)
    {
        return Ok(false);
    }

    if !target_user.remember_password {
        let display = if target_user.persona_name.is_empty() {
            target_user.steamid.clone()
        } else {
            target_user.persona_name.clone()
        };
        return Err(SteamAutoLoginRequired::new(Some(display)).into());
    }
    if other_steam_game_running {
        bail!("Another Steam game is currently running. Close it before switching Steam accounts.");
    }
    if in_gamepad_ui {
        bail!(
            "Steam runs this session (Game Mode), so Irori can't switch Steam accounts automatically."
        );
    }

    if host.is_steam_running().await? {
        tracing::info!(
            "Closing Steam to switch active account to {}",
            target_user.steamid
        );
        host.shutdown_steam(steam_dir).await?;
    }

    let file = loginusers_file(steam_dir);
    let backup = loginusers_backup(steam_dir);
    let target_id = target_user.steamid.clone();
    let login_changed = tokio::task::spawn_blocking(move || {
        edit_file(&file, &backup, |text| {
            set_most_recent_user(text, &target_id, now)
        })
    })
    .await??;

    let registry_changed = if !target_user.account_name.is_empty() {
        host.apply_auto_login_user(steam_dir, &target_user.account_name)
            .await?
    } else {
        false
    };

    let changed = login_changed || registry_changed;
    if changed {
        tracing::info!(
            "Switched local Steam account to {} (loginusers={}, auto_login={})",
            target_user.steamid,
            login_changed,
            registry_changed
        );
    }
    Ok(changed)
}

#[cfg(any(windows, test))]
fn parse_reg_query_auto_login_user(stdout: &str) -> Option<String> {
    for line in stdout.lines() {
        let trimmed = line.trim();
        let Some(name) = trimmed.split_whitespace().next() else {
            continue;
        };
        if !name.eq_ignore_ascii_case("AutoLoginUser") {
            continue;
        }
        let rest = trimmed[name.len()..].trim_start();
        let Some(ty) = rest.split_whitespace().next() else {
            continue;
        };
        if !ty.eq_ignore_ascii_case("REG_SZ") {
            continue;
        }
        let value = rest[ty.len()..].trim();
        if !value.is_empty() {
            return Some(value.to_string());
        }
    }
    None
}

#[cfg(windows)]
const REG_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

#[cfg(windows)]
async fn query_windows_auto_login_user() -> Option<String> {
    let mut cmd = tokio::process::Command::new("reg.exe");
    cmd.args(["query", r"HKCU\Software\Valve\Steam", "/v", "AutoLoginUser"])
        .kill_on_drop(true);
    irori_core::process::hide_console(cmd.as_std_mut());
    match tokio::time::timeout(REG_TIMEOUT, cmd.output()).await {
        Ok(Ok(output)) if output.status.success() => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            parse_reg_query_auto_login_user(&stdout)
        }
        Ok(Ok(output)) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            tracing::debug!(
                status = %output.status,
                stderr = stderr.trim(),
                "reading Windows Steam AutoLoginUser registry key returned non-zero"
            );
            None
        }
        Ok(Err(e)) => {
            tracing::warn!("reading Windows Steam AutoLoginUser registry key: {e}");
            None
        }
        Err(_) => {
            tracing::warn!("timed out reading Windows Steam AutoLoginUser registry key");
            None
        }
    }
}

#[cfg(windows)]
async fn set_windows_auto_login_user(account_name: &str) -> bool {
    let mut cmd = tokio::process::Command::new("reg.exe");
    cmd.args([
        "add",
        r"HKCU\Software\Valve\Steam",
        "/v",
        "AutoLoginUser",
        "/t",
        "REG_SZ",
        "/d",
        account_name,
        "/f",
    ])
    .kill_on_drop(true);
    irori_core::process::hide_console(cmd.as_std_mut());
    match tokio::time::timeout(REG_TIMEOUT, cmd.output()).await {
        Ok(Ok(output)) if output.status.success() => true,
        Ok(Ok(output)) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            tracing::warn!(
                status = %output.status,
                stderr = stderr.trim(),
                "updating Windows Steam AutoLoginUser registry key failed"
            );
            false
        }
        Ok(Err(e)) => {
            tracing::warn!("updating Windows Steam AutoLoginUser registry key: {e}");
            false
        }
        Err(_) => {
            tracing::warn!("timed out updating Windows Steam AutoLoginUser registry key");
            false
        }
    }
}
