//! Windows Filtering Platform (WFP) SID-scoped firewall isolation for
//! `irori-sandbox`, plus unprivileged state tracking in
//! `<data>/state/sandbox-firewall.json` and legacy `netsh` rule cleanup.

#![cfg_attr(windows, expect(unsafe_code, reason = "Win32 firewall FFI"))]
use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_core::{FirewallMode, GameId, SandboxProblem, SandboxUnavailable};

use super::config::valid_firewall_rule;
use super::{SandboxSystem, read_firewall_journal, update_firewall_journal, valid_legacy_rules};

#[cfg(windows)]
use {
    super::SANDBOX_USERNAME,
    super::windows::wide,
    super::windows_acl::lookup_account_sid,
    anyhow::anyhow,
    windows_sys::Win32::Foundation::{
        ERROR_SUCCESS, FWP_E_ALREADY_EXISTS, FWP_E_FILTER_NOT_FOUND, FWP_E_IN_USE, FWP_E_NOT_FOUND,
        FWP_E_PROVIDER_NOT_FOUND, FWP_E_SUBLAYER_NOT_FOUND, HANDLE,
    },
    windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::{
        FWP_ACTION_BLOCK, FWP_ACTRL_MATCH_FILTER, FWP_BYTE_BLOB, FWP_CONDITION_VALUE0,
        FWP_CONDITION_VALUE0_0, FWP_FILTER_ENUM_FLAG_INCLUDE_DISABLED, FWP_FILTER_ENUM_OVERLAPPING,
        FWP_MATCH_EQUAL, FWP_SECURITY_DESCRIPTOR_TYPE, FWP_UINT8, FWP_VALUE0, FWP_VALUE0_0,
        FWPM_ACTION0, FWPM_CONDITION_ALE_USER_ID, FWPM_DISPLAY_DATA0, FWPM_FILTER_CONDITION0,
        FWPM_FILTER_ENUM_TEMPLATE0, FWPM_FILTER_FLAG_PERSISTENT, FWPM_FILTER0,
        FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWPM_LAYER_ALE_AUTH_CONNECT_V6,
        FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4, FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6,
        FWPM_PROVIDER_FLAG_PERSISTENT, FWPM_PROVIDER0, FWPM_SESSION0,
        FWPM_SUBLAYER_FLAG_PERSISTENT, FWPM_SUBLAYER0, FwpmEngineClose0, FwpmEngineOpen0,
        FwpmFilterAdd0, FwpmFilterCreateEnumHandle0, FwpmFilterDeleteById0, FwpmFilterDeleteByKey0,
        FwpmFilterDestroyEnumHandle0, FwpmFilterEnum0, FwpmFreeMemory0, FwpmProviderAdd0,
        FwpmProviderDeleteByKey0, FwpmSubLayerAdd0, FwpmSubLayerDeleteByKey0,
        FwpmTransactionAbort0, FwpmTransactionBegin0, FwpmTransactionCommit0,
    },
    windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACL, ACL_REVISION, AddAccessAllowedAce, GetLengthSid, InitializeAcl,
        InitializeSecurityDescriptor, MakeSelfRelativeSD, PSID, SECURITY_DESCRIPTOR,
        SetSecurityDescriptorDacl,
    },
    windows_sys::Win32::System::Rpc::RPC_C_AUTHN_WINNT,
    windows_sys::Win32::System::SystemServices::SECURITY_DESCRIPTOR_REVISION,
    windows_sys::core::GUID,
};

#[cfg(any(windows, test))]
mod wfp_consts {
    pub(crate) const IRORI_WFP_PROVIDER_KEY_U128: u128 = 0x6f2a_3a9e_4b1c_4e8d_9c2f_1a7b_5d4e_8001;
    pub(crate) const IRORI_WFP_SUBLAYER_KEY_U128: u128 = 0x6f2a_3a9e_4b1c_4e8d_9c2f_1a7b_5d4e_8002;
    pub(crate) const IRORI_WFP_FILTER_CONNECT_V4_U128: u128 =
        0x6f2a_3a9e_4b1c_4e8d_9c2f_1a7b_5d4e_8011;
    pub(crate) const IRORI_WFP_FILTER_CONNECT_V6_U128: u128 =
        0x6f2a_3a9e_4b1c_4e8d_9c2f_1a7b_5d4e_8012;
    pub(crate) const IRORI_WFP_FILTER_RECV_ACCEPT_V4_U128: u128 =
        0x6f2a_3a9e_4b1c_4e8d_9c2f_1a7b_5d4e_8013;
    pub(crate) const IRORI_WFP_FILTER_RECV_ACCEPT_V6_U128: u128 =
        0x6f2a_3a9e_4b1c_4e8d_9c2f_1a7b_5d4e_8014;
    pub(crate) const WFP_FILTER_FLAG_PERSISTENT: u32 = 1;
    pub(crate) const WFP_ACTION_BLOCK_CODE: u32 = 4097;
    pub(crate) const WFP_HIGH_PRIORITY_WEIGHT: u8 = 15;
    pub(crate) const WFP_ERR_FILTER_NOT_FOUND: u32 = 0x8032_0003;
    pub(crate) const WFP_ERR_PROVIDER_NOT_FOUND: u32 = 0x8032_0005;
    pub(crate) const WFP_ERR_SUBLAYER_NOT_FOUND: u32 = 0x8032_0007;
    pub(crate) const WFP_ERR_NOT_FOUND: u32 = 0x8032_0008;

    pub(crate) fn is_wfp_not_found(err: u32, specific: u32) -> bool {
        err == specific || err == WFP_ERR_NOT_FOUND
    }
}
#[cfg(any(windows, test))]
pub(crate) use wfp_consts::*;

#[cfg(windows)]
const _: () = {
    assert!(WFP_FILTER_FLAG_PERSISTENT == FWPM_FILTER_FLAG_PERSISTENT);
    assert!(WFP_ACTION_BLOCK_CODE == FWP_ACTION_BLOCK);
    assert!(WFP_ERR_FILTER_NOT_FOUND == FWP_E_FILTER_NOT_FOUND as u32);
    assert!(WFP_ERR_PROVIDER_NOT_FOUND == FWP_E_PROVIDER_NOT_FOUND as u32);
    assert!(WFP_ERR_SUBLAYER_NOT_FOUND == FWP_E_SUBLAYER_NOT_FOUND as u32);
    assert!(WFP_ERR_NOT_FOUND == FWP_E_NOT_FOUND as u32);
};

/// ALE layer targeted by one of the four SID-scoped WFP filters.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WfpAleLayer {
    AuthConnectV4,
    AuthConnectV6,
    AuthRecvAcceptV4,
    AuthRecvAcceptV6,
}

/// Cross-platform specification of one SID-scoped WFP block filter.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WfpFilterSpec {
    pub filter_key: u128,
    pub layer: WfpAleLayer,
    pub display_name: &'static str,
    pub flags: u32,
    pub action_type: u32,
    pub weight: u8,
}

/// Build the 4 deterministic SID-scoped WFP filter specifications covering
/// outbound IPv4/IPv6 (`ALE_AUTH_CONNECT`) and inbound IPv4/IPv6
/// (`ALE_AUTH_RECV_ACCEPT`).
#[cfg(any(windows, test))]
pub(crate) fn build_wfp_filter_specs(persistent: bool) -> [WfpFilterSpec; 4] {
    let flags = if persistent {
        WFP_FILTER_FLAG_PERSISTENT
    } else {
        0
    };
    [
        (
            IRORI_WFP_FILTER_CONNECT_V4_U128,
            WfpAleLayer::AuthConnectV4,
            "Irori Sandbox Block Outbound IPv4",
        ),
        (
            IRORI_WFP_FILTER_CONNECT_V6_U128,
            WfpAleLayer::AuthConnectV6,
            "Irori Sandbox Block Outbound IPv6",
        ),
        (
            IRORI_WFP_FILTER_RECV_ACCEPT_V4_U128,
            WfpAleLayer::AuthRecvAcceptV4,
            "Irori Sandbox Block Inbound IPv4",
        ),
        (
            IRORI_WFP_FILTER_RECV_ACCEPT_V6_U128,
            WfpAleLayer::AuthRecvAcceptV6,
            "Irori Sandbox Block Inbound IPv6",
        ),
    ]
    .map(|(filter_key, layer, display_name)| WfpFilterSpec {
        filter_key,
        layer,
        display_name,
        flags,
        action_type: WFP_ACTION_BLOCK_CODE,
        weight: WFP_HIGH_PRIORITY_WEIGHT,
    })
}

fn unavailable_provision(detail: impl Into<String>) -> anyhow::Error {
    anyhow::Error::from(SandboxUnavailable {
        problem: SandboxProblem::ProvisionFailed {
            detail: detail.into(),
        },
    })
}

/// Prepare SID-scoped firewall state for a Windows sandbox launch.
///
/// - When `no_network == true`: installs WFP filters if not yet active in the
///   requested `mode` (0 UAC when `Persistent` is already active and no legacy
///   rules remain), and records `id` in `blocked_games`.
/// - When `no_network == false`: if `sid_blocked` (or legacy rules exist),
///   checks `active_no_network_game`; refuses if another `noNetwork = true`
///   game is currently running in `irori-sandbox`, otherwise clears the SID
///   filter once.
pub(super) fn prepare_firewall_for_launch(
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

/// Release firewall state when a sandboxed game session ends.
///
/// In `Persistent` mode, keeps the WFP filters active (0 UAC on exit).
/// In `Temporary` mode, removes `game_key` from `blocked_games` and clears the
/// WFP filters only when no other `Temporary` `noNetwork = true` game remains.
pub(super) fn release_firewall_on_exit(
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

/// Startup recovery: clear temporary WFP filters left behind by a crash and
/// migrate/remove any legacy `IroriSandbox-*` `netsh` rules. Persistent WFP
/// filters are intentionally preserved across restarts.
pub(super) fn recover_firewall_state(sys: &dyn SandboxSystem, journal_path: &Path) -> Result<()> {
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
    Ok(())
}

/// Clean up persistent firewall state when a game is uninstalled or its
/// `noNetwork` setting is turned off.
pub(crate) fn cleanup_for_removed_games(
    sys: &dyn SandboxSystem,
    journal_path: &Path,
    removed_games: &[String],
    active_no_network: bool,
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

    let should_clear =
        remaining_after == 0 && !active_no_network && (current.sid_blocked || !legacy.is_empty());
    if should_clear {
        sys.firewall_clear(&legacy)?;
    }

    let changed = removed_games
        .iter()
        .any(|g| current.blocked_games.contains(g))
        || should_clear;
    if changed {
        update_firewall_journal(journal_path, |j| {
            for g in removed_games {
                j.blocked_games.remove(g);
            }
            if should_clear {
                j.sid_blocked = false;
                j.rules.clear();
            }
        })?;
    }
    Ok(())
}

/// Clean up all persistent firewall filters when global `noNetwork` is turned off
/// (clearing any games whose effective sandbox no longer blocks the network) or
/// when `FirewallMode` switches from `Persistent` to `Temporary`.
pub(crate) fn cleanup_on_mode_or_global_change(
    sys: &dyn SandboxSystem,
    journal_path: &Path,
    new_mode: FirewallMode,
    retain_game: impl Fn(&str) -> bool,
    active_no_network: bool,
) -> Result<()> {
    if !journal_path.exists() {
        return Ok(());
    }
    let current = read_firewall_journal(journal_path);
    let legacy = valid_legacy_rules(&current);

    let retained: BTreeSet<String> = if new_mode == FirewallMode::Temporary {
        BTreeSet::new()
    } else {
        current
            .blocked_games
            .iter()
            .filter(|k| retain_game(k))
            .cloned()
            .collect()
    };

    let should_clear =
        retained.is_empty() && !active_no_network && (current.sid_blocked || !legacy.is_empty());
    if should_clear {
        sys.firewall_clear(&legacy)?;
    }

    if current.mode != new_mode || current.blocked_games != retained || should_clear {
        update_firewall_journal(journal_path, |j| {
            j.mode = new_mode;
            j.blocked_games = retained;
            if should_clear {
                j.sid_blocked = false;
                j.rules.clear();
            }
        })?;
    }
    Ok(())
}

#[cfg(windows)]
struct OwnedWfpEngine(HANDLE);

#[cfg(windows)]
impl OwnedWfpEngine {
    fn open() -> Result<Self> {
        let mut engine: HANDLE = std::ptr::null_mut();
        let session = FWPM_SESSION0::default();
        // SAFETY: `session` and `engine` are live locals; opens a local BFE engine session.
        let err = unsafe {
            FwpmEngineOpen0(
                std::ptr::null(),
                RPC_C_AUTHN_WINNT,
                std::ptr::null(),
                &session,
                &mut engine,
            )
        };
        if err != ERROR_SUCCESS || engine.is_null() {
            bail!("FwpmEngineOpen0 failed (WFP error {err:#x})");
        }
        Ok(Self(engine))
    }
}

#[cfg(windows)]
impl Drop for OwnedWfpEngine {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was opened by `FwpmEngineOpen0`.
            unsafe { FwpmEngineClose0(self.0) };
            self.0 = std::ptr::null_mut();
        }
    }
}

#[cfg(windows)]
struct WfpTransaction<'a> {
    engine: &'a OwnedWfpEngine,
    committed: bool,
}

#[cfg(windows)]
impl<'a> WfpTransaction<'a> {
    fn begin(engine: &'a OwnedWfpEngine) -> Result<Self> {
        // SAFETY: `engine.0` is an open WFP engine handle.
        let err = unsafe { FwpmTransactionBegin0(engine.0, 0) };
        if err != ERROR_SUCCESS {
            bail!("FwpmTransactionBegin0 failed (WFP error {err:#x})");
        }
        Ok(Self {
            engine,
            committed: false,
        })
    }

    fn commit(mut self) -> Result<()> {
        // SAFETY: `self.engine.0` holds an active WFP write transaction.
        let err = unsafe { FwpmTransactionCommit0(self.engine.0) };
        self.committed = true;
        if err != ERROR_SUCCESS {
            bail!("FwpmTransactionCommit0 failed (WFP error {err:#x})");
        }
        Ok(())
    }
}

#[cfg(windows)]
impl Drop for WfpTransaction<'_> {
    fn drop(&mut self) {
        if !self.committed {
            // SAFETY: aborts uncommitted WFP transaction on early return or error.
            unsafe { FwpmTransactionAbort0(self.engine.0) };
        }
    }
}

#[cfg(windows)]
struct EnumHandleGuard<'a> {
    engine: &'a OwnedWfpEngine,
    handle: HANDLE,
}

#[cfg(windows)]
impl Drop for EnumHandleGuard<'_> {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: `self.handle` was created by `FwpmFilterCreateEnumHandle0`.
            unsafe { FwpmFilterDestroyEnumHandle0(self.engine.0, self.handle) };
            self.handle = std::ptr::null_mut();
        }
    }
}

#[cfg(windows)]
impl WfpFilterSpec {
    fn layer_guid(self) -> GUID {
        match self.layer {
            WfpAleLayer::AuthConnectV4 => FWPM_LAYER_ALE_AUTH_CONNECT_V4,
            WfpAleLayer::AuthConnectV6 => FWPM_LAYER_ALE_AUTH_CONNECT_V6,
            WfpAleLayer::AuthRecvAcceptV4 => FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4,
            WfpAleLayer::AuthRecvAcceptV6 => FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6,
        }
    }
}

/// Build a 4-byte-aligned self-relative `SECURITY_DESCRIPTOR` granting
/// `FWP_ACTRL_MATCH_FILTER` to `sid`, required by `FWPM_CONDITION_ALE_USER_ID`
/// with `FWP_SECURITY_DESCRIPTOR_TYPE`.
#[cfg(windows)]
fn build_sid_security_descriptor(sid: PSID) -> Result<(Vec<u32>, u32)> {
    // SAFETY: `sid` is a valid Win32 SID returned by `LookupAccountNameW`.
    let sid_len = unsafe { GetLengthSid(sid) };
    if sid_len == 0 {
        bail!("Invalid irori-sandbox SID length");
    }
    let raw_acl_len =
        size_of::<ACL>() + size_of::<ACCESS_ALLOWED_ACE>() - size_of::<u32>() + sid_len as usize;
    let acl_len = (raw_acl_len + 3) & !3;
    let mut acl_words = vec![0u32; acl_len / 4];
    let acl_ptr: *mut ACL = acl_words.as_mut_ptr().cast();

    // SAFETY: `acl_ptr` points to a 4-byte-aligned zeroed buffer of `acl_len` bytes.
    if unsafe { InitializeAcl(acl_ptr, acl_len as u32, ACL_REVISION) } == 0 {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("InitializeAcl failed for WFP SID condition");
    }
    // SAFETY: `acl_ptr` is initialized and `sid` fits within `acl_len`.
    if unsafe { AddAccessAllowedAce(acl_ptr, ACL_REVISION, FWP_ACTRL_MATCH_FILTER, sid) } == 0 {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("AddAccessAllowedAce failed for WFP SID condition");
    }

    let mut abs_sd = SECURITY_DESCRIPTOR::default();
    // SAFETY: `abs_sd` is a live local `SECURITY_DESCRIPTOR`.
    if unsafe {
        InitializeSecurityDescriptor((&raw mut abs_sd).cast(), SECURITY_DESCRIPTOR_REVISION)
    } == 0
    {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("InitializeSecurityDescriptor failed for WFP SID condition");
    }
    // SAFETY: `abs_sd` and `acl_ptr` remain live until `MakeSelfRelativeSD` finishes.
    if unsafe { SetSecurityDescriptorDacl((&raw mut abs_sd).cast(), 1, acl_ptr, 0) } == 0 {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("SetSecurityDescriptorDacl failed for WFP SID condition");
    }

    let mut rel_len = 0u32;
    // SAFETY: probing required size for the self-relative security descriptor.
    let _ =
        unsafe { MakeSelfRelativeSD((&raw mut abs_sd).cast(), std::ptr::null_mut(), &mut rel_len) };
    if rel_len == 0 {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not size self-relative security descriptor for WFP");
    }
    let mut rel_words = vec![0u32; (rel_len as usize).div_ceil(4)];
    // SAFETY: `rel_words` is 4-byte aligned and sized to `rel_len`.
    if unsafe {
        MakeSelfRelativeSD(
            (&raw mut abs_sd).cast(),
            rel_words.as_mut_ptr().cast(),
            &mut rel_len,
        )
    } == 0
    {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("MakeSelfRelativeSD failed for WFP SID condition");
    }
    Ok((rel_words, rel_len))
}

#[cfg(windows)]
fn delete_wfp_filter_by_key(engine: HANDLE, filter_key: &GUID) -> Result<()> {
    // SAFETY: `engine` is an open WFP engine handle and `filter_key` is a valid GUID.
    let err = unsafe { FwpmFilterDeleteByKey0(engine, filter_key) };
    if err != ERROR_SUCCESS && !is_wfp_not_found(err, WFP_ERR_FILTER_NOT_FOUND) {
        bail!("FwpmFilterDeleteByKey0 failed (WFP error {err:#x})");
    }
    Ok(())
}

#[cfg(windows)]
fn check_wfp_delete_result(op: &str, err: u32, not_found: u32) -> Result<()> {
    if err != ERROR_SUCCESS && !is_wfp_not_found(err, not_found) && err != FWP_E_IN_USE as u32 {
        bail!("{op} failed (WFP error {err:#x})");
    }
    Ok(())
}

#[cfg(windows)]
fn install_wfp_filters(persistent: bool) -> Result<()> {
    let mut sid = lookup_account_sid(SANDBOX_USERNAME)?;
    let (mut sd_words, sd_len) = build_sid_security_descriptor(sid.as_mut_ptr().cast())?;
    let mut sd_blob = FWP_BYTE_BLOB {
        size: sd_len,
        data: sd_words.as_mut_ptr().cast(),
    };

    let engine = OwnedWfpEngine::open()?;
    let txn = WfpTransaction::begin(&engine)?;

    let mut provider_key = GUID::from_u128(IRORI_WFP_PROVIDER_KEY_U128);
    let mut provider_name = wide("Irori Sandbox");
    let mut provider_desc = wide("Irori restricted local account network isolation");
    let provider = FWPM_PROVIDER0 {
        providerKey: provider_key,
        displayData: FWPM_DISPLAY_DATA0 {
            name: provider_name.as_mut_ptr(),
            description: provider_desc.as_mut_ptr(),
        },
        flags: FWPM_PROVIDER_FLAG_PERSISTENT,
        ..Default::default()
    };
    // SAFETY: `provider` and its wide strings remain live across `FwpmProviderAdd0`.
    let err = unsafe { FwpmProviderAdd0(engine.0, &provider, std::ptr::null_mut()) };
    if err != ERROR_SUCCESS && err != FWP_E_ALREADY_EXISTS as u32 {
        bail!("FwpmProviderAdd0 failed (WFP error {err:#x})");
    }

    let sublayer_key = GUID::from_u128(IRORI_WFP_SUBLAYER_KEY_U128);
    let mut sublayer_name = wide("Irori Sandbox Sublayer");
    let mut sublayer_desc = wide("Blocks all network traffic for the irori-sandbox SID");
    let sublayer = FWPM_SUBLAYER0 {
        subLayerKey: sublayer_key,
        displayData: FWPM_DISPLAY_DATA0 {
            name: sublayer_name.as_mut_ptr(),
            description: sublayer_desc.as_mut_ptr(),
        },
        flags: FWPM_SUBLAYER_FLAG_PERSISTENT,
        providerKey: &raw mut provider_key,
        weight: u16::MAX,
        ..Default::default()
    };
    // SAFETY: `sublayer`, `provider_key`, and wide strings remain live across `FwpmSubLayerAdd0`.
    let err = unsafe { FwpmSubLayerAdd0(engine.0, &sublayer, std::ptr::null_mut()) };
    if err != ERROR_SUCCESS && err != FWP_E_ALREADY_EXISTS as u32 {
        bail!("FwpmSubLayerAdd0 failed (WFP error {err:#x})");
    }

    let mut condition = FWPM_FILTER_CONDITION0 {
        fieldKey: FWPM_CONDITION_ALE_USER_ID,
        matchType: FWP_MATCH_EQUAL,
        conditionValue: FWP_CONDITION_VALUE0 {
            r#type: FWP_SECURITY_DESCRIPTOR_TYPE,
            Anonymous: FWP_CONDITION_VALUE0_0 {
                sd: &raw mut sd_blob,
            },
        },
    };
    let mut filter_desc = wide("Block network access for irori-sandbox");

    for spec in build_wfp_filter_specs(persistent) {
        let filter_key = GUID::from_u128(spec.filter_key);
        delete_wfp_filter_by_key(engine.0, &filter_key)?;

        let mut filter_name = wide(spec.display_name);
        let filter = FWPM_FILTER0 {
            filterKey: filter_key,
            displayData: FWPM_DISPLAY_DATA0 {
                name: filter_name.as_mut_ptr(),
                description: filter_desc.as_mut_ptr(),
            },
            flags: spec.flags,
            providerKey: &raw mut provider_key,
            layerKey: spec.layer_guid(),
            subLayerKey: sublayer_key,
            weight: FWP_VALUE0 {
                r#type: FWP_UINT8,
                Anonymous: FWP_VALUE0_0 { uint8: spec.weight },
            },
            numFilterConditions: 1,
            filterCondition: &raw mut condition,
            action: FWPM_ACTION0 {
                r#type: spec.action_type,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut filter_id = 0u64;
        // SAFETY: all pointers inside `filter` (`sd_blob`, `sd_words`, `condition`,
        // wide strings, `provider_key`) live across `FwpmFilterAdd0`.
        let err =
            unsafe { FwpmFilterAdd0(engine.0, &filter, std::ptr::null_mut(), &mut filter_id) };
        if err != ERROR_SUCCESS {
            bail!(
                "FwpmFilterAdd0 failed for {} (WFP error {err:#x})",
                spec.display_name
            );
        }
    }

    txn.commit()
}

#[cfg(windows)]
fn clear_wfp_filters() -> Result<()> {
    let engine = OwnedWfpEngine::open()?;
    let txn = WfpTransaction::begin(&engine)?;

    for spec in build_wfp_filter_specs(true) {
        delete_wfp_filter_by_key(engine.0, &GUID::from_u128(spec.filter_key))?;
    }

    // Enumerate any lingering filters belonging to Irori's provider across each layer.
    let mut provider_key = GUID::from_u128(IRORI_WFP_PROVIDER_KEY_U128);
    for spec in build_wfp_filter_specs(true) {
        let template = FWPM_FILTER_ENUM_TEMPLATE0 {
            providerKey: &raw mut provider_key,
            layerKey: spec.layer_guid(),
            enumType: FWP_FILTER_ENUM_OVERLAPPING,
            flags: FWP_FILTER_ENUM_FLAG_INCLUDE_DISABLED,
            actionMask: u32::MAX,
            ..Default::default()
        };
        let mut enum_handle: HANDLE = std::ptr::null_mut();
        // SAFETY: `template` and `enum_handle` are live locals.
        let err = unsafe { FwpmFilterCreateEnumHandle0(engine.0, &template, &mut enum_handle) };
        if err != ERROR_SUCCESS {
            bail!("FwpmFilterCreateEnumHandle0 failed (WFP error {err:#x})");
        }
        let guard = EnumHandleGuard {
            engine: &engine,
            handle: enum_handle,
        };
        loop {
            let mut entries: *mut *mut FWPM_FILTER0 = std::ptr::null_mut();
            let mut count = 0u32;
            // SAFETY: `guard.handle` is open; `entries` is freed via `FwpmFreeMemory0`.
            let err =
                unsafe { FwpmFilterEnum0(engine.0, guard.handle, 64, &mut entries, &mut count) };
            if err != ERROR_SUCCESS {
                if !entries.is_null() {
                    // SAFETY: frees any buffer returned by `FwpmFilterEnum0`.
                    unsafe { FwpmFreeMemory0((&raw mut entries).cast()) };
                }
                bail!("FwpmFilterEnum0 failed (WFP error {err:#x})");
            }
            for idx in 0..count as usize {
                // SAFETY: `idx < count` within the array returned by `FwpmFilterEnum0`.
                let item = unsafe { *entries.add(idx) };
                if !item.is_null() {
                    // SAFETY: `item` is a valid non-null `FWPM_FILTER0` entry.
                    let filter_id = unsafe { (*item).filterId };
                    // SAFETY: deletes the enumerated filter by id inside the active transaction.
                    let del_err = unsafe { FwpmFilterDeleteById0(engine.0, filter_id) };
                    if del_err != ERROR_SUCCESS
                        && !is_wfp_not_found(del_err, WFP_ERR_FILTER_NOT_FOUND)
                    {
                        // SAFETY: frees `entries` before returning error.
                        unsafe { FwpmFreeMemory0((&raw mut entries).cast()) };
                        bail!("FwpmFilterDeleteById0 failed (WFP error {del_err:#x})");
                    }
                }
            }
            if !entries.is_null() {
                // SAFETY: `entries` was allocated by `FwpmFilterEnum0`.
                unsafe { FwpmFreeMemory0((&raw mut entries).cast()) };
            }
            if count < 64 {
                break;
            }
        }
    }

    let sublayer_key = GUID::from_u128(IRORI_WFP_SUBLAYER_KEY_U128);
    // SAFETY: `sublayer_key` is a valid local GUID.
    let err = unsafe { FwpmSubLayerDeleteByKey0(engine.0, &sublayer_key) };
    check_wfp_delete_result("FwpmSubLayerDeleteByKey0", err, WFP_ERR_SUBLAYER_NOT_FOUND)?;

    // SAFETY: `provider_key` is a valid local GUID.
    let err = unsafe { FwpmProviderDeleteByKey0(engine.0, &provider_key) };
    check_wfp_delete_result("FwpmProviderDeleteByKey0", err, WFP_ERR_PROVIDER_NOT_FOUND)?;

    txn.commit()
}

#[cfg(windows)]
fn netsh_exe() -> std::path::PathBuf {
    let root = std::env::var_os("SystemRoot").map_or_else(
        || std::path::PathBuf::from(r"C:\Windows"),
        std::path::PathBuf::from,
    );
    root.join("System32").join("netsh.exe")
}

#[cfg(windows)]
fn run_netsh_firewall(args: &[&str]) -> Result<std::process::ExitStatus> {
    let mut cmd = std::process::Command::new(netsh_exe());
    irori_core::process::hide_console(&mut cmd);
    cmd.args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .context("Could not execute netsh.exe")
}

#[cfg(windows)]
fn firewall_clear_netsh(rule: &str) -> Result<()> {
    if !valid_firewall_rule(rule) {
        bail!("invalid legacy firewall rule name");
    }
    let name_arg = format!("name={rule}");
    if run_netsh_firewall(&["advfirewall", "firewall", "delete", "rule", &name_arg])?.success()
        || !run_netsh_firewall(&["advfirewall", "firewall", "show", "rule", &name_arg])?.success()
    {
        return Ok(());
    }
    bail!("netsh firewall delete rule failed for {rule}");
}

#[cfg(windows)]
pub(super) fn clear_legacy_netsh_rules(rules: &[String]) {
    for rule in rules {
        if let Err(e) = firewall_clear_netsh(rule) {
            tracing::warn!("clearing legacy sandbox firewall rule {rule}: {e:#}");
        }
    }
}

#[cfg(windows)]
pub(super) fn helper_firewall_block(persistent: bool, legacy_rules: &[String]) -> Result<()> {
    clear_legacy_netsh_rules(legacy_rules);
    install_wfp_filters(persistent)
}

#[cfg(windows)]
pub(super) fn helper_firewall_clear(legacy_rules: &[String]) -> Result<()> {
    clear_legacy_netsh_rules(legacy_rules);
    clear_wfp_filters()
}
