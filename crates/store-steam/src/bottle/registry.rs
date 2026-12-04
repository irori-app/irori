//! Multi-account switching inside a Windows Steam bottle: updates both
//! `<bottle_steam>/config/loginusers.vdf` and `<bottle>/user.reg`
//! (`[Software\\Valve\\Steam]` `"AutoLoginUser"="..."`) with `.irori-backup`
//! files and read-back verification.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{AppSettings, MacSteamBottleConfig, json_store};

use super::steam_dir_in_bottle;

const STEAM_REG_SECTION: &str = r"[Software\\Valve\\Steam";

fn user_reg_file(bottle_prefix: &Path) -> PathBuf {
    bottle_prefix.join("user.reg")
}

fn user_reg_backup(bottle_prefix: &Path) -> PathBuf {
    bottle_prefix.join("user.reg.irori-backup")
}

fn is_steam_section_header(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.starts_with('[')
        && trimmed
            .split(']')
            .next()
            .is_some_and(|h| h.eq_ignore_ascii_case(STEAM_REG_SECTION))
}

fn escape_reg_str(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => out.push_str(r"\\"),
            '"' => out.push_str(r#"\""#),
            other => out.push(other),
        }
    }
    out
}

fn unescape_reg_str(raw: &str) -> Option<String> {
    let inner = raw.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    Some(out)
}

/// Read `"AutoLoginUser"` under `[Software\\Valve\\Steam]` from Wine `user.reg`.
pub fn read_auto_login_user(user_reg: &str) -> Option<String> {
    let mut in_section = false;
    for line in user_reg.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_section = is_steam_section_header(trimmed);
            continue;
        }
        if in_section
            && let Some((key, val)) = trimmed.split_once('=')
            && key.trim().eq_ignore_ascii_case("\"AutoLoginUser\"")
        {
            return unescape_reg_str(val.trim());
        }
    }
    None
}

/// Return a copy of `user_reg` with `[Software\\Valve\\Steam]` `"AutoLoginUser"`
/// set to `account_name`, preserving all other sections, timestamps, and keys.
pub fn set_auto_login_user_text(user_reg: &str, account_name: &str) -> Result<String> {
    if account_name.is_empty()
        || account_name.trim() != account_name
        || account_name.chars().any(char::is_control)
    {
        bail!("Invalid Steam account name for AutoLoginUser");
    }

    let nl = if user_reg.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let desired_line = format!("\"AutoLoginUser\"=\"{}\"", escape_reg_str(account_name));

    let lines: Vec<&str> = user_reg.lines().collect();
    let mut section_start = None;
    let mut section_end = lines.len();
    let mut key_line = None;

    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            if section_start.is_some() {
                section_end = idx;
                break;
            }
            if is_steam_section_header(trimmed) {
                section_start = Some(idx);
            }
            continue;
        }
        if section_start.is_some()
            && let Some((key, _)) = trimmed.split_once('=')
            && key.trim().eq_ignore_ascii_case("\"AutoLoginUser\"")
        {
            key_line = Some(idx);
            break;
        }
    }

    let mut out_lines: Vec<String> = lines.iter().map(|l| (*l).to_string()).collect();

    match (section_start, key_line) {
        (Some(_), Some(idx)) => {
            if let Some(slot) = out_lines.get_mut(idx) {
                *slot = desired_line;
            }
        }
        (Some(start), None) => {
            // Insert after `#time=...` / `#str=...` header metadata lines so Wine
            // preserves its section metadata intact.
            let mut insert_at = start + 1;
            while insert_at < section_end
                && out_lines
                    .get(insert_at)
                    .is_some_and(|l| l.trim().starts_with('#'))
            {
                insert_at += 1;
            }
            out_lines.insert(insert_at, desired_line);
        }
        (None, _) => {
            if out_lines.last().is_some_and(|l| !l.trim().is_empty()) {
                out_lines.push(String::new());
            }
            let ts = irori_core::util::unix_now();
            out_lines.push(format!("[Software\\\\Valve\\\\Steam] {ts}"));
            out_lines.push(desired_line);
        }
    }

    let mut edited = out_lines.join(nl);
    if user_reg.ends_with('\n') || user_reg.is_empty() || section_start.is_none() {
        edited.push_str(nl);
    }

    if read_auto_login_user(&edited).as_deref() != Some(account_name) {
        bail!("Bottle user.reg did not record the updated AutoLoginUser value");
    }
    Ok(edited)
}

/// Update `<bottle>/user.reg` with backup (`user.reg.irori-backup`) and
/// read-back verification. Returns `Ok(false)` when already set to
/// `account_name`. Blocking.
pub fn write_auto_login_user(bottle_prefix: &Path, account_name: &str) -> Result<bool> {
    let file = user_reg_file(bottle_prefix);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            bail!(
                "Bottle registry {} does not exist yet. Start Steam in the bottle once and try again.",
                file.display()
            );
        }
        Err(e) => return Err(e).with_context(|| format!("Could not read {}", file.display())),
    };
    let edited = set_auto_login_user_text(&text, account_name)?;
    if edited == text {
        return Ok(false);
    }
    let backup = user_reg_backup(bottle_prefix);
    json_store::write_bytes(&backup, text.as_bytes())
        .with_context(|| format!("Could not keep a backup of {}", file.display()))?;
    json_store::write_bytes(&file, edited.as_bytes())
        .with_context(|| format!("Could not save {}", file.display()))?;

    let verified = std::fs::read_to_string(&file)
        .with_context(|| format!("Could not verify {}", file.display()))?;
    if read_auto_login_user(&verified).as_deref() != Some(account_name) {
        bail!("Bottle user.reg read-back verification failed");
    }
    Ok(true)
}

/// Switch the active Windows Steam account inside `bottle_prefix` by updating
/// both `<bottle_steam>/config/loginusers.vdf` and `<bottle>/user.reg` with
/// backups and read-back verification. Blocking.
pub fn switch_bottle_account(bottle_prefix: &Path, target_steamid: &str, now: u64) -> Result<bool> {
    let steam_dir = steam_dir_in_bottle(bottle_prefix).with_context(|| {
        format!(
            "Windows Steam was not found inside {}",
            bottle_prefix.display()
        )
    })?;
    let vdf_file = steam_dir.join("config").join("loginusers.vdf");
    let vdf_backup = steam_dir.join("config").join("loginusers.vdf.irori-backup");
    let vdf_changed = crate::compat::edit_file(&vdf_file, &vdf_backup, |text| {
        crate::compat::login_switch::set_most_recent_user(text, target_steamid, now)
    })?;

    let users = crate::compat::login_switch::local_users(&steam_dir);
    let target = users.iter().find(|u| u.steamid == target_steamid);
    if vdf_changed && !target.is_some_and(|u| u.most_recent) {
        bail!("Bottle loginusers.vdf read-back verification failed");
    }
    let reg_changed = if let Some(user) = target
        && !user.account_name.is_empty()
        && user_reg_file(bottle_prefix).is_file()
    {
        write_auto_login_user(bottle_prefix, &user.account_name)?
    } else {
        false
    };

    Ok(vdf_changed || reg_changed)
}

/// Prepare a Windows Steam bottle to launch a game as `target_steamid`:
/// if the target account is remembered in the bottle's `loginusers.vdf` and is
/// not already active, shuts down ONLY the bottle's Windows Steam (never native
/// macOS Steam) and updates both `loginusers.vdf` and `user.reg`.
pub async fn prepare_bottle_account_for_launch(
    config: &MacSteamBottleConfig,
    app: &AppSettings,
    target_steamid: &str,
    other_game_running: bool,
) -> Result<bool> {
    let prefix = config.expanded_prefix_path();
    let target_id = target_steamid.to_string();
    let lookup_prefix = prefix.clone();
    let (target_user, current_reg_user) = tokio::task::spawn_blocking(move || {
        let user = steam_dir_in_bottle(&lookup_prefix).and_then(|dir| {
            crate::compat::login_switch::local_users(&dir)
                .into_iter()
                .find(|u| u.steamid == target_id)
        });
        let reg_user = std::fs::read_to_string(user_reg_file(&lookup_prefix))
            .ok()
            .and_then(|text| read_auto_login_user(&text));
        (user, reg_user)
    })
    .await?;

    let Some(target_user) = target_user else {
        bail!(
            "Sign in to this account once inside the Windows Steam bottle with “Remember my password” enabled to switch to it automatically."
        );
    };
    let reg_matches = target_user.account_name.is_empty()
        || current_reg_user.as_deref() == Some(target_user.account_name.as_str());
    if target_user.most_recent && reg_matches {
        return Ok(false);
    }
    if !target_user.remember_password {
        let name = if target_user.persona_name.is_empty() {
            target_user.steamid.as_str()
        } else {
            target_user.persona_name.as_str()
        };
        bail!(
            "“{name}” does not have “Remember my password” enabled in the Windows Steam bottle. Sign in to it there with “Remember my password” checked to enable automatic switching."
        );
    }
    if other_game_running {
        bail!("Another Steam game is currently running. Close it before switching Steam accounts.");
    }

    if super::ops::is_bottle_steam_running(config).await? {
        tracing::info!(
            "Closing Windows Steam in bottle {} to switch active account to {}",
            config.display_label(),
            target_user.steamid
        );
        super::ops::shutdown_bottle_steam(config, app).await?;
    }

    let now = irori_core::util::unix_now();
    let target_id = target_user.steamid.clone();
    let changed =
        tokio::task::spawn_blocking(move || switch_bottle_account(&prefix, &target_id, now))
            .await??;

    if changed {
        tracing::info!(
            "Switched Windows Steam bottle {} to {}",
            config.display_label(),
            target_user.steamid
        );
    }
    Ok(changed)
}
