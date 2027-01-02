//! Multi-account switching inside a Windows Steam bottle: updates both
//! `<bottle_steam>/config/loginusers.vdf` and `<bottle>/user.reg`
//! (`[Software\\Valve\\Steam]` `"AutoLoginUser"="..."`) with `.irori-backup`
//! files and read-back verification.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core_io::{
    json_store,
    process::{self, RunOptions},
};
use irori_runtime::vdf::{self, Vdf};
use irori_settings_schema::{AppSettings, MacSteamBottleConfig};

use super::steam_dir_in_bottle;

const STEAM_REG_SECTION: &str = r"[Software\\Valve\\Steam";
const STEAM_HKCU_KEY: &str = r"HKCU\Software\Valve\Steam";
const LIVE_REG_TIMEOUT: Duration = Duration::from_secs(15);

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

#[derive(Debug, Default, Clone, Copy)]
struct RawAutoLoginState {
    target_found: bool,
    target_has_auto_login: bool,
    target_has_most_recent: bool,
    other_active: bool,
}

fn raw_vdf_field<'a>(entry: &'a Vdf, key: &str) -> &'a str {
    entry
        .get(key)
        .and_then(Vdf::as_str)
        .map(str::trim)
        .unwrap_or("")
}

fn inspect_raw_loginusers(text: &str, target_steamid: &str) -> RawAutoLoginState {
    let doc = vdf::parse(text);
    let Some(users) = doc.get("users").map(Vdf::entries) else {
        return RawAutoLoginState::default();
    };
    let mut state = RawAutoLoginState::default();
    for (steamid, entry) in users {
        let trimmed = steamid.trim();
        let has_auto_login = raw_vdf_field(entry, "AutoLogin") == "1";
        let has_most_recent = raw_vdf_field(entry, "MostRecent") == "1";
        if trimmed == target_steamid {
            state.target_found = true;
            state.target_has_auto_login = has_auto_login;
            state.target_has_most_recent = has_most_recent;
        } else if has_most_recent || has_auto_login {
            state.other_active = true;
        }
    }
    state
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

    let raw_vdf = std::fs::read_to_string(&vdf_file)
        .with_context(|| format!("Could not verify {}", vdf_file.display()))?;
    let raw_state = inspect_raw_loginusers(&raw_vdf, target_steamid);
    if !raw_state.target_found || !raw_state.target_has_auto_login || raw_state.other_active {
        bail!("Bottle loginusers.vdf read-back verification failed");
    }

    let users = crate::compat::login_switch::local_users(&steam_dir);
    let target = users.iter().find(|u| u.steamid == target_steamid);
    if !target.is_some_and(|u| u.most_recent) {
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

/// Parse the `AutoLoginUser` value from `reg.exe query` stdout.
pub fn parse_reg_query_auto_login_user(output: &str) -> Option<String> {
    for line in output.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed
            .get(..13)
            .filter(|p| p.eq_ignore_ascii_case("AutoLoginUser"))
            .and_then(|_| trimmed.get(13..))
        else {
            continue;
        };
        if !rest.starts_with(char::is_whitespace) {
            continue;
        }
        let after_key = rest.trim_start();
        let Some(after_type) = after_key
            .get(..6)
            .filter(|t| t.eq_ignore_ascii_case("REG_SZ"))
            .and_then(|_| after_key.get(6..))
        else {
            continue;
        };
        if !after_type.is_empty() && !after_type.starts_with(char::is_whitespace) {
            continue;
        }
        let value = after_type.trim();
        return (!value.is_empty()).then(|| value.to_string());
    }
    None
}

/// Synchronize `HKCU\Software\Valve\Steam\AutoLoginUser` through the bottle's
/// live `reg.exe` so the switch takes effect even if `wineserver` outlived the
/// idle check. Returns `Ok(false)` when the live value already matches
/// `account_name`, or `Ok(true)` after writing and verifying the update.
pub async fn sync_bottle_auto_login_live(
    config: &MacSteamBottleConfig,
    app: &AppSettings,
    account_name: &str,
) -> Result<bool> {
    if account_name.is_empty()
        || account_name.trim() != account_name
        || account_name.chars().any(char::is_control)
    {
        bail!("Invalid Steam account name for AutoLoginUser");
    }
    let runtime = super::ops::select_runtime_for_bottle_async(app, config).await?;
    let query_args = [
        "query".to_string(),
        STEAM_HKCU_KEY.to_string(),
        "/v".to_string(),
        "AutoLoginUser".to_string(),
    ];
    let query_cmd =
        super::ops::bottle_program_command(config, app, &runtime, "reg".into(), &query_args)?;
    let (query_res, query_timed_out) =
        process::run_with_timeout(&query_cmd, RunOptions::default(), LIVE_REG_TIMEOUT)
            .await
            .context("running reg query for AutoLoginUser failed")?;
    if query_timed_out {
        bail!("reg query for AutoLoginUser timed out");
    }
    if query_res.success()
        && parse_reg_query_auto_login_user(&query_res.stdout).as_deref() == Some(account_name)
    {
        return Ok(false);
    }

    let add_args = [
        "add".to_string(),
        STEAM_HKCU_KEY.to_string(),
        "/v".to_string(),
        "AutoLoginUser".to_string(),
        "/t".to_string(),
        "REG_SZ".to_string(),
        "/d".to_string(),
        account_name.to_string(),
        "/f".to_string(),
    ];
    let add_cmd =
        super::ops::bottle_program_command(config, app, &runtime, "reg".into(), &add_args)?;
    let (add_res, add_timed_out) =
        process::run_with_timeout(&add_cmd, RunOptions::default(), LIVE_REG_TIMEOUT)
            .await
            .context("running reg add for AutoLoginUser failed")?;
    if add_timed_out {
        bail!("reg add for AutoLoginUser timed out");
    }
    if !add_res.success() {
        bail!("reg add for AutoLoginUser exited with {:?}", add_res.code);
    }

    let (verify_res, verify_timed_out) =
        process::run_with_timeout(&query_cmd, RunOptions::default(), LIVE_REG_TIMEOUT)
            .await
            .context("verifying live AutoLoginUser via reg query failed")?;
    if verify_timed_out {
        bail!("reg query verification for AutoLoginUser timed out");
    }
    if !verify_res.success()
        || parse_reg_query_auto_login_user(&verify_res.stdout).as_deref() != Some(account_name)
    {
        bail!("live registry read-back verification for AutoLoginUser failed");
    }
    Ok(true)
}

/// Prepare a Windows Steam bottle to launch a game as `target_steamid`:
/// if the target account is remembered in the bottle's `loginusers.vdf` and is
/// not already active, shuts down ONLY the bottle's Windows Steam (never native
/// macOS Steam), waits for the bottle's `wineserver` to drain, updates both
/// `loginusers.vdf` and `user.reg`, and syncs `AutoLoginUser` via live `reg.exe`.
pub async fn prepare_bottle_account_for_launch(
    config: &MacSteamBottleConfig,
    app: &AppSettings,
    target_steamid: &str,
    other_game_running: bool,
) -> Result<bool> {
    let prefix = config.expanded_prefix_path();
    let target_id = target_steamid.to_string();
    let lookup_prefix = prefix.clone();
    let (users, raw_state, current_reg_user) = irori_core::task::spawn_blocking(move || {
        let steam_dir = steam_dir_in_bottle(&lookup_prefix);
        let users = steam_dir
            .as_deref()
            .map(crate::compat::login_switch::local_users)
            .unwrap_or_default();
        let raw_state = steam_dir
            .as_deref()
            .and_then(|dir| std::fs::read_to_string(dir.join("config").join("loginusers.vdf")).ok())
            .map(|text| inspect_raw_loginusers(&text, &target_id))
            .unwrap_or_default();
        let reg_user = std::fs::read_to_string(user_reg_file(&lookup_prefix))
            .ok()
            .and_then(|text| read_auto_login_user(&text));
        (users, raw_state, reg_user)
    })
    .await?;

    let Some(target_user) = users.iter().find(|u| u.steamid == target_steamid) else {
        bail!(
            "Sign in to this account once inside the Windows Steam bottle with “Remember my password” enabled to switch to it automatically."
        );
    };
    let other_active = users
        .iter()
        .any(|u| u.steamid != target_steamid && u.most_recent)
        || raw_state.other_active;
    let reg_matches = target_user.account_name.is_empty()
        || current_reg_user.as_deref() == Some(target_user.account_name.as_str());
    if target_user.most_recent
        && !other_active
        && reg_matches
        && (!target_user.remember_password
            || (target_user.allow_auto_login && raw_state.target_has_auto_login))
    {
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

    // `user.reg` is cached in memory by `wineserver`: edits made while it is
    // alive are invisible to the next Steam startup and can be overwritten on
    // flush, so drain the bottle before touching `user.reg` on disk.
    match super::ops::wait_bottle_idle(config, app, super::ops::BOTTLE_IDLE_TIMEOUT).await {
        Ok(true) => tracing::debug!(
            "bottle {} idle; switching registry on disk",
            config.display_label()
        ),
        Ok(false) => tracing::warn!(
            "could not confirm bottle {} idle (no Wine runtime or wineserver); user.reg edit may wait for wineserver exit",
            config.display_label()
        ),
        Err(e) => return Err(e),
    }

    let now = irori_core::util::unix_now();
    let target_id = target_user.steamid.clone();
    let mut changed =
        irori_core::task::spawn_blocking(move || switch_bottle_account(&prefix, &target_id, now))
            .await??;

    // Also sync `AutoLoginUser` through live `reg.exe` when a runtime resolves,
    // fail-open so the verified on-disk edit stands if `reg.exe` is unavailable.
    if !target_user.account_name.is_empty()
        && super::ops::select_runtime_for_bottle_async(app, config)
            .await
            .is_ok()
    {
        match sync_bottle_auto_login_live(config, app, &target_user.account_name).await {
            Ok(changed_live) => changed = changed || changed_live,
            Err(e) => tracing::warn!("live registry sync failed ({e:#}); file edit stands"),
        }
    }

    if changed {
        tracing::info!(
            "Switched Windows Steam bottle {} to {}",
            config.display_label(),
            target_user.steamid
        );
    }
    Ok(changed)
}
