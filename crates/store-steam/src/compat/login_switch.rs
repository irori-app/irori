//! Safe Steam client account switching via `config/loginusers.vdf`.
//!
//! Steam reads `config/loginusers.vdf` at startup to decide which remembered
//! account logs in automatically (`MostRecent` + `AllowAutoLogin`). Splicing
//! only those keys while Steam is closed, backed up as
//! `loginusers.vdf.irori-backup`, lets Irori launch a game under the right
//! Steam account without touching passwords, tokens, or other accounts.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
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
        bail!(
            "Sign in to this account once in the Steam client with “Remember my password” enabled to switch to it automatically."
        );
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
        bail!(
            "This Steam account does not have “Remember my password” enabled in Steam. Sign in to it in Steam with “Remember my password” checked to enable automatic switching."
        );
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

/// Prepare the local Steam client to launch a game as `target_steamid`.
///
/// Returns `Ok(false)` if `target_steamid` is already Steam's `MostRecent`
/// account, or `Ok(true)` if Steam was switched to `target_steamid`.
pub(crate) async fn prepare_account_for_launch(
    steam_dir: &Path,
    target_steamid: &str,
    other_steam_game_running: bool,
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
        bail!(
            "Sign in to this account once in the Steam client with “Remember my password” enabled to switch to it automatically."
        );
    };
    if target_user.most_recent {
        return Ok(false);
    }
    if !target_user.remember_password {
        bail!(
            "“{}” does not have “Remember my password” enabled in Steam. Sign in to it in Steam with “Remember my password” checked to enable automatic switching.",
            if target_user.persona_name.is_empty() {
                target_user.steamid.as_str()
            } else {
                target_user.persona_name.as_str()
            }
        );
    }
    if other_steam_game_running {
        bail!("Another Steam game is currently running. Close it before switching Steam accounts.");
    }
    if irori_core::platform::in_steam_gamepad_ui() {
        bail!(
            "Steam runs this session (Game Mode), so Irori can't switch Steam accounts automatically."
        );
    }

    if steam_running().await? {
        tracing::info!(
            "Closing Steam to switch active account to {}",
            target_user.steamid
        );
        close_steam(steam_dir).await?;
    }

    let file = loginusers_file(steam_dir);
    let backup = loginusers_backup(steam_dir);
    let target_id = target_user.steamid.clone();
    let now = irori_core::util::unix_now();
    let changed = tokio::task::spawn_blocking(move || {
        edit_file(&file, &backup, |text| {
            set_most_recent_user(text, &target_id, now)
        })
    })
    .await??;

    #[cfg(windows)]
    if changed && !target_user.account_name.is_empty() {
        set_windows_auto_login_user(&target_user.account_name).await;
    }

    if changed {
        tracing::info!(
            "Switched local Steam loginusers.vdf to {}",
            target_user.steamid
        );
    }
    Ok(changed)
}

#[cfg(windows)]
async fn set_windows_auto_login_user(account_name: &str) {
    let mut cmd = tokio::process::Command::new("reg");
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
    ]);
    if let Err(e) = cmd.output().await {
        tracing::warn!("updating Windows Steam AutoLoginUser registry key: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_VDF: &str = r#""users"
{
	"76561198000000001"
	{
		"AccountName"		"alice_main"
		"PersonaName"		"Alice"
		"RememberPassword"		"1"
		"WantsOfflineMode"		"0"
		"AllowAutoLogin"		"1"
		"MostRecent"		"1"
		"Timestamp"		"1700000000"
	}
	"76561198000000002"
	{
		"AccountName"		"bob_alt"
		"PersonaName"		"Bob"
		"RememberPassword"		"1"
		"MostRecent"		"0"
		"Timestamp"		"1690000000"
	}
	"76561198000000003"
	{
		"AccountName"		"charlie_noremem"
		"PersonaName"		"Charlie"
		"RememberPassword"		"0"
		"MostRecent"		"0"
		"Timestamp"		"1680000000"
	}
}
"#;

    #[test]
    fn parses_local_users_and_remembered_flags() {
        let users = parse_local_users(SAMPLE_VDF);
        assert_eq!(users.len(), 3);
        assert!(users[0].most_recent);
        assert!(users[0].remember_password);
        assert_eq!(users[1].account_name, "bob_alt");
        assert!(users[1].remember_password);
        assert!(!users[1].most_recent);
        assert!(!users[2].remember_password);
    }

    #[test]
    fn switches_most_recent_and_preserves_other_fields() {
        let edited = set_most_recent_user(SAMPLE_VDF, "76561198000000002", 1800000000).unwrap();
        let users = parse_local_users(&edited);
        let alice = users
            .iter()
            .find(|u| u.steamid == "76561198000000001")
            .unwrap();
        let bob = users
            .iter()
            .find(|u| u.steamid == "76561198000000002")
            .unwrap();
        let charlie = users
            .iter()
            .find(|u| u.steamid == "76561198000000003")
            .unwrap();
        assert!(!alice.most_recent);
        assert!(bob.most_recent);
        assert!(bob.allow_auto_login);
        assert!(!charlie.most_recent);
        assert!(edited.contains("\"WantsOfflineMode\"\t\t\"0\""));
        assert!(edited.contains("\"1800000000\""));
    }

    #[test]
    fn refuses_account_without_remember_password_or_missing_account() {
        let err = set_most_recent_user(SAMPLE_VDF, "76561198000000003", 1800000000).unwrap_err();
        assert!(err.to_string().contains("Remember my password"));

        let err2 = set_most_recent_user(SAMPLE_VDF, "76561198999999999", 1800000000).unwrap_err();
        assert!(err2.to_string().contains("Remember my password"));
    }

    #[test]
    fn edit_file_writes_backup_on_switch() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("config");
        std::fs::create_dir_all(&cfg).unwrap();
        let file = cfg.join("loginusers.vdf");
        let backup = cfg.join("loginusers.vdf.irori-backup");
        std::fs::write(&file, SAMPLE_VDF).unwrap();

        let changed = edit_file(&file, &backup, |text| {
            set_most_recent_user(text, "76561198000000002", 1800000000)
        })
        .unwrap();
        assert!(changed);
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), SAMPLE_VDF);
        let updated = parse_local_users(&std::fs::read_to_string(&file).unwrap());
        assert!(
            updated
                .iter()
                .find(|u| u.steamid == "76561198000000002")
                .unwrap()
                .most_recent
        );
    }
}
