//! Cross-platform Windows sandbox firewall journal state machine for both
//! SID-scoped (`irori-sandbox`) and per-executable (`FWPM_CONDITION_ALE_APP_ID`)
//! WFP rules.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{GameId, SandboxProblem, SandboxUnavailable};
use irori_settings_schema::FirewallMode;

use super::app_block::normalize_app_exe_key;
use crate::config::valid_firewall_rule;
use crate::{
    AppFirewallRecord, SandboxSystem, read_firewall_journal, update_firewall_journal,
    valid_legacy_rules,
};

fn unavailable_provision(detail: impl Into<String>) -> anyhow::Error {
    anyhow::Error::from(SandboxUnavailable {
        problem: SandboxProblem::ProvisionFailed {
            detail: detail.into(),
        },
    })
}

fn exe_in_use_by_other(
    app_blocks: &BTreeMap<String, AppFirewallRecord>,
    exclude_game: &str,
    exe_key: &str,
) -> bool {
    app_blocks.iter().any(|(game, rec)| {
        game != exclude_game && normalize_app_exe_key(Path::new(&rec.exe)) == exe_key
    })
}

/// Prepare SID-scoped firewall state for a Windows `irori-sandbox` launch.
///
/// - When `no_network == true`: installs WFP filters if not yet active in the
///   requested `mode` (0 UAC when `Persistent` is already active and no legacy
///   rules remain), and records `id` in `blocked_games`.
/// - When `no_network == false`: if `sid_blocked` (or legacy rules exist),
///   checks `active_no_network_game`; refuses if another `noNetwork = true`
///   game is currently running in `irori-sandbox`, otherwise clears the SID
///   filter once.
pub(crate) fn prepare_firewall_for_launch(
    sys: &dyn SandboxSystem,
    journal_path: &Path,
    id: &GameId,
    no_network: bool,
    mode: FirewallMode,
    active_no_network_game: Option<&str>,
) -> Result<bool> {
    let current = read_firewall_journal(journal_path);
    let legacy = valid_legacy_rules(&current);

    if no_network {
        let persistent = mode == FirewallMode::Persistent;
        let needs_apply = !current.sid_blocked || current.mode != mode || !legacy.is_empty();
        if needs_apply {
            sys.firewall_block(persistent, &legacy)
                .map_err(|e| unavailable_provision(format!("{e:#}")))?;
        }
        update_firewall_journal(journal_path, |j| {
            j.sid_blocked = true;
            j.mode = mode;
            j.blocked_games.insert(id.key());
            j.rules.clear();
        })?;
        return Ok(true);
    }

    if current.sid_blocked || !legacy.is_empty() {
        if let Some(running_title) = active_no_network_game {
            bail!(
                "Cannot launch with network access while {running_title} is running in the Windows sandbox with network blocking enabled. Close {running_title} first."
            );
        }
        sys.firewall_clear(&legacy)
            .map_err(|e| unavailable_provision(format!("{e:#}")))?;
        update_firewall_journal(journal_path, |j| {
            j.sid_blocked = false;
            j.blocked_games.clear();
            j.rules.clear();
        })?;
    }
    Ok(false)
}

/// Prepare per-executable WFP network blocking for a game launching as the
/// normal Windows user (`noNetwork = true`, `noHome = false`).
///
/// In `Persistent` mode, repeat launches for the same executable require zero
/// UAC prompts. If the game previously blocked a different executable (for
/// example after changing `targetExe`), the stale rule is cleaned up when no
/// other game shares it.
pub(crate) fn prepare_app_firewall_for_launch(
    sys: &dyn SandboxSystem,
    journal_path: &Path,
    id: &GameId,
    exe: &Path,
    mode: FirewallMode,
) -> Result<()> {
    let persistent = mode == FirewallMode::Persistent;
    let game_key = id.key();
    let exe_str = exe.to_string_lossy().into_owned();
    let exe_key = normalize_app_exe_key(exe);

    let current = read_firewall_journal(journal_path);
    let existing = current.app_blocks.get(&game_key);
    let same_exe =
        existing.is_some_and(|rec| normalize_app_exe_key(Path::new(&rec.exe)) == exe_key);
    let already_applied = same_exe && existing.is_some_and(|rec| rec.persistent == persistent);

    let stale_old_exe = existing
        .filter(|_| !same_exe)
        .filter(|rec| {
            let old_key = normalize_app_exe_key(Path::new(&rec.exe));
            !exe_in_use_by_other(&current.app_blocks, &game_key, &old_key)
        })
        .map(|rec| PathBuf::from(&rec.exe));

    if !already_applied {
        sys.firewall_app_block(exe, persistent)
            .map_err(|e| unavailable_provision(format!("{e:#}")))?;
    }
    if let Some(old_exe) = stale_old_exe
        && let Err(e) = sys.firewall_app_clear(&[old_exe])
    {
        tracing::warn!("clearing replaced app firewall rule for {game_key}: {e:#}");
    }

    update_firewall_journal(journal_path, |j| {
        j.mode = mode;
        j.app_blocks.insert(
            game_key,
            AppFirewallRecord {
                exe: exe_str,
                persistent,
            },
        );
    })
}

/// Clear a persisted per-executable WFP rule when a game launches without
/// network blocking (for example a one-off unsandboxed launch) so a lingering
/// persistent rule does not keep blocking it.
pub(crate) fn clear_app_firewall_for_unblocked_launch(
    sys: &dyn SandboxSystem,
    journal_path: &Path,
    id: &GameId,
    exe: &Path,
    active_app_game: Option<&str>,
) -> Result<()> {
    if !journal_path.exists() {
        return Ok(());
    }
    let current = read_firewall_journal(journal_path);
    if current.app_blocks.is_empty() {
        return Ok(());
    }
    let game_key = id.key();
    let exe_key = normalize_app_exe_key(exe);
    let matched_games: Vec<String> = current
        .app_blocks
        .iter()
        .filter(|(k, rec)| {
            k.as_str() == game_key || normalize_app_exe_key(Path::new(&rec.exe)) == exe_key
        })
        .map(|(k, _)| k.clone())
        .collect();
    if matched_games.is_empty() {
        return Ok(());
    }
    if let Some(running_title) = active_app_game {
        bail!(
            "Cannot launch with network access while {running_title} is running with Windows firewall network blocking enabled. Close {running_title} first."
        );
    }

    let mut exes_to_clear: Vec<PathBuf> = Vec::new();
    let mut seen_keys = BTreeSet::new();
    for g in &matched_games {
        if let Some(rec) = current.app_blocks.get(g) {
            let k = normalize_app_exe_key(Path::new(&rec.exe));
            if seen_keys.insert(k) {
                exes_to_clear.push(PathBuf::from(&rec.exe));
            }
        }
    }
    if !exes_to_clear.is_empty() {
        sys.firewall_app_clear(&exes_to_clear)
            .map_err(|e| unavailable_provision(format!("{e:#}")))?;
    }
    update_firewall_journal(journal_path, |j| {
        for g in &matched_games {
            j.app_blocks.remove(g);
        }
    })
}

/// Release SID-scoped firewall state when a sandboxed game session ends.
///
/// In `Persistent` mode, keeps the WFP filters active (0 UAC on exit).
/// In `Temporary` mode, removes `game_key` from `blocked_games` and clears the
/// WFP filters only when no other `Temporary` `noNetwork = true` game remains.
pub(crate) fn release_firewall_on_exit(
    sys: &dyn SandboxSystem,
    journal_path: &Path,
    game_key: &str,
) -> Result<()> {
    let current = read_firewall_journal(journal_path);
    if current.mode == FirewallMode::Persistent {
        return Ok(());
    }
    let legacy = valid_legacy_rules(&current);
    let still_needed = current
        .blocked_games
        .iter()
        .any(|existing| existing != game_key);
    if !still_needed && (current.sid_blocked || !legacy.is_empty()) {
        sys.firewall_clear(&legacy)
            .context("Could not remove temporary sandbox firewall filters")?;
    }
    update_firewall_journal(journal_path, |j| {
        j.blocked_games.remove(game_key);
        if j.blocked_games.is_empty() {
            j.sid_blocked = false;
        }
        j.rules.clear();
    })
}

/// Release per-executable WFP firewall state when a normal-user network-blocked
/// game session ends.
///
/// In `Persistent` mode, keeps the per-executable WFP filters active (0 UAC on
/// exit). In `Temporary` mode, removes `game_key` from `app_blocks` and deletes
/// the executable's WFP filters only when no other entry shares that executable.
pub(crate) fn release_app_firewall_on_exit(
    sys: &dyn SandboxSystem,
    journal_path: &Path,
    game_key: &str,
    exe: &Path,
) -> Result<()> {
    let current = read_firewall_journal(journal_path);
    let keep_persistent = current.mode == FirewallMode::Persistent
        && current
            .app_blocks
            .get(game_key)
            .is_none_or(|r| r.persistent);
    if keep_persistent {
        return Ok(());
    }
    let exe_key = normalize_app_exe_key(exe);
    let still_needed = exe_in_use_by_other(&current.app_blocks, game_key, &exe_key);
    if !still_needed {
        sys.firewall_app_clear(&[exe.to_path_buf()])
            .context("Could not remove temporary app firewall filters")?;
    }
    update_firewall_journal(journal_path, |j| {
        j.app_blocks.remove(game_key);
    })
}

/// Startup recovery: clear temporary SID-scoped and per-executable WFP filters
/// left behind by a crash and migrate/remove any legacy `IroriSandbox-*`
/// `netsh` rules. Persistent WFP filters are preserved across restarts.
pub(crate) fn recover_firewall_state(sys: &dyn SandboxSystem, journal_path: &Path) -> Result<()> {
    let current = read_firewall_journal(journal_path);
    let legacy = valid_legacy_rules(&current);
    let had_invalid_legacy = current.rules.iter().any(|r| !valid_firewall_rule(&r.rule));

    match current.mode {
        FirewallMode::Temporary => {
            if current.sid_blocked || !legacy.is_empty() {
                sys.firewall_clear(&legacy)?;
                update_firewall_journal(journal_path, |j| {
                    j.sid_blocked = false;
                    j.blocked_games.clear();
                    j.rules.clear();
                })?;
            } else if had_invalid_legacy {
                update_firewall_journal(journal_path, |j| j.rules.clear())?;
            }
        }
        FirewallMode::Persistent => {
            if !legacy.is_empty() {
                if current.sid_blocked {
                    sys.firewall_block(true, &legacy)?;
                } else {
                    sys.firewall_clear(&legacy)?;
                }
                update_firewall_journal(journal_path, |j| j.rules.clear())?;
            } else if had_invalid_legacy {
                update_firewall_journal(journal_path, |j| j.rules.clear())?;
            }
        }
    }

    let persistent_exe_keys: BTreeSet<String> = if current.mode == FirewallMode::Temporary {
        BTreeSet::new()
    } else {
        current
            .app_blocks
            .values()
            .filter(|rec| rec.persistent)
            .map(|rec| normalize_app_exe_key(Path::new(&rec.exe)))
            .collect()
    };
    let mut temp_games = Vec::new();
    let mut exes_to_clear = Vec::new();
    let mut seen_clear = BTreeSet::new();
    for (game, rec) in &current.app_blocks {
        if current.mode == FirewallMode::Temporary || !rec.persistent {
            temp_games.push(game.clone());
            let key = normalize_app_exe_key(Path::new(&rec.exe));
            if !persistent_exe_keys.contains(&key) && seen_clear.insert(key) {
                exes_to_clear.push(PathBuf::from(&rec.exe));
            }
        }
    }
    if !exes_to_clear.is_empty() {
        sys.firewall_app_clear(&exes_to_clear)?;
    }
    if !temp_games.is_empty() {
        update_firewall_journal(journal_path, |j| {
            for game in &temp_games {
                j.app_blocks.remove(game);
            }
        })?;
    }
    Ok(())
}

/// Collect executable paths to remove from WFP when transitioning `current`
/// `app_blocks` down to `retained`.
fn exes_removed_from_app_blocks(
    current: &BTreeMap<String, AppFirewallRecord>,
    retained: &BTreeMap<String, AppFirewallRecord>,
) -> Vec<PathBuf> {
    let kept_keys: BTreeSet<String> = retained
        .values()
        .map(|rec| normalize_app_exe_key(Path::new(&rec.exe)))
        .collect();
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for (game, rec) in current {
        if retained.contains_key(game) {
            continue;
        }
        let key = normalize_app_exe_key(Path::new(&rec.exe));
        if !kept_keys.contains(&key) && seen.insert(key) {
            out.push(PathBuf::from(&rec.exe));
        }
    }
    out
}

/// Clean up persistent SID-scoped and per-executable firewall state when a game
/// is uninstalled, its `noNetwork` setting is turned off, or its `noHome`
/// isolation mode switches.
pub fn cleanup_for_removed_games(
    sys: &dyn SandboxSystem,
    journal_path: &Path,
    removed_games: &[String],
    active_no_network: bool,
) -> Result<()> {
    cleanup_for_removed_games_split(
        sys,
        journal_path,
        removed_games,
        active_no_network,
        active_no_network,
    )
}

/// Reconcile SID-scoped and per-executable firewall state independently when
/// games are uninstalled or disabled, using separate active-session flags for
/// SID-blocked (`noNetwork && noHome`) and app-blocked (`noNetwork && !noHome`)
/// sessions so one scope never stalls or orphans the other.
pub fn cleanup_for_removed_games_split(
    sys: &dyn SandboxSystem,
    journal_path: &Path,
    removed_games: &[String],
    active_sid_no_network: bool,
    active_app_no_network: bool,
) -> Result<()> {
    if !journal_path.exists() {
        return Ok(());
    }
    let current = read_firewall_journal(journal_path);
    let legacy = valid_legacy_rules(&current);
    let remaining_after: usize = current
        .blocked_games
        .iter()
        .filter(|g| !removed_games.iter().any(|r| r == *g))
        .count();

    let sid_should_clear = remaining_after == 0
        && !active_sid_no_network
        && (current.sid_blocked || !legacy.is_empty());
    if sid_should_clear {
        sys.firewall_clear(&legacy)?;
    }

    let retained_apps: BTreeMap<String, AppFirewallRecord> = current
        .app_blocks
        .iter()
        .filter(|(g, _)| !removed_games.iter().any(|r| r == *g))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let app_exes_to_clear = if active_app_no_network {
        Vec::new()
    } else {
        exes_removed_from_app_blocks(&current.app_blocks, &retained_apps)
    };
    if !app_exes_to_clear.is_empty() {
        sys.firewall_app_clear(&app_exes_to_clear)?;
    }

    let sid_changed = !active_sid_no_network
        && (removed_games
            .iter()
            .any(|g| current.blocked_games.contains(g))
            || sid_should_clear);
    let app_changed = !active_app_no_network && retained_apps.len() != current.app_blocks.len();
    if sid_changed || app_changed {
        update_firewall_journal(journal_path, |j| {
            if sid_changed {
                for g in removed_games {
                    j.blocked_games.remove(g);
                }
                if sid_should_clear {
                    j.sid_blocked = false;
                    j.rules.clear();
                }
            }
            if app_changed {
                for g in removed_games {
                    j.app_blocks.remove(g);
                }
            }
        })?;
    }
    Ok(())
}

/// Clean up persistent SID-scoped and per-executable firewall filters when
/// global/store sandbox settings change or `FirewallMode` switches to
/// `Temporary`.
pub fn cleanup_on_mode_or_global_change(
    sys: &dyn SandboxSystem,
    journal_path: &Path,
    new_mode: FirewallMode,
    retain_game: impl Fn(&str) -> bool,
    active_no_network: bool,
) -> Result<()> {
    cleanup_on_mode_or_global_change_split(
        sys,
        journal_path,
        new_mode,
        &retain_game,
        &retain_game,
        active_no_network,
        active_no_network,
    )
}

/// Reconcile SID-scoped (`noNetwork && noHome`) and per-executable
/// (`noNetwork && !noHome`) firewall filters independently when global/store
/// settings or `FirewallMode` change.
pub fn cleanup_on_mode_or_global_change_split(
    sys: &dyn SandboxSystem,
    journal_path: &Path,
    new_mode: FirewallMode,
    retain_sid_game: impl Fn(&str) -> bool,
    retain_app_game: impl Fn(&str) -> bool,
    active_sid_no_network: bool,
    active_app_no_network: bool,
) -> Result<()> {
    if !journal_path.exists() {
        return Ok(());
    }
    let current = read_firewall_journal(journal_path);
    let legacy = valid_legacy_rules(&current);

    let retained_sid: BTreeSet<String> = if new_mode == FirewallMode::Temporary {
        BTreeSet::new()
    } else {
        current
            .blocked_games
            .iter()
            .filter(|k| retain_sid_game(k))
            .cloned()
            .collect()
    };

    let should_clear_sid = retained_sid.is_empty()
        && !active_sid_no_network
        && (current.sid_blocked || !legacy.is_empty());
    if should_clear_sid {
        sys.firewall_clear(&legacy)?;
    }

    let retained_apps: BTreeMap<String, AppFirewallRecord> = if new_mode == FirewallMode::Temporary
    {
        BTreeMap::new()
    } else {
        current
            .app_blocks
            .iter()
            .filter(|(k, _)| retain_app_game(k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    };
    let app_exes_to_clear = if active_app_no_network {
        Vec::new()
    } else {
        exes_removed_from_app_blocks(&current.app_blocks, &retained_apps)
    };
    if !app_exes_to_clear.is_empty() {
        sys.firewall_app_clear(&app_exes_to_clear)?;
    }

    let app_changed = !active_app_no_network && current.app_blocks != retained_apps;
    if current.mode != new_mode
        || current.blocked_games != retained_sid
        || should_clear_sid
        || app_changed
    {
        update_firewall_journal(journal_path, |j| {
            j.mode = new_mode;
            j.blocked_games = retained_sid;
            if should_clear_sid {
                j.sid_blocked = false;
                j.rules.clear();
            }
            if !active_app_no_network {
                j.app_blocks = retained_apps;
            }
        })?;
    }
    Ok(())
}
