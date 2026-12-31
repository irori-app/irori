//! Windows Filtering Platform (WFP) firewall isolation for both SID-scoped
//! (`irori-sandbox`) and per-executable (`FWPM_CONDITION_ALE_APP_ID`) network
//! blocking, plus unprivileged state tracking in
//! `<data>/state/sandbox-firewall.json` and legacy `netsh` rule cleanup.

#![cfg_attr(windows, expect(unsafe_code, reason = "Win32 firewall FFI"))]

mod app_block;
mod state;

#[cfg(test)]
pub(crate) use app_block::{app_wfp_filter_key, build_app_wfp_filter_specs, normalize_app_exe_key};
#[cfg(windows)]
pub(crate) use app_block::{helper_firewall_app_block, helper_firewall_app_clear};
pub use state::{
    cleanup_for_removed_games, cleanup_for_removed_games_split, cleanup_on_mode_or_global_change,
    cleanup_on_mode_or_global_change_split,
};
pub(super) use state::{
    clear_app_firewall_for_unblocked_launch, prepare_app_firewall_for_launch,
    prepare_firewall_for_launch, recover_firewall_state, release_app_firewall_on_exit,
    release_firewall_on_exit,
};

#[cfg(windows)]
use {
    super::SANDBOX_USERNAME,
    super::config::valid_firewall_rule,
    super::windows::wide,
    super::windows_acl::lookup_account_sid,
    anyhow::{Context as _, Result, anyhow, bail},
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
    pub(crate) const IRORI_WFP_APP_SUBLAYER_KEY_U128: u128 =
        0x6f2a_3a9e_4b1c_4e8d_9c2f_1a7b_5d4e_8003;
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

/// ALE layer targeted by one of the four WFP block filters.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WfpAleLayer {
    AuthConnectV4,
    AuthConnectV6,
    AuthRecvAcceptV4,
    AuthRecvAcceptV6,
}

/// Cross-platform specification of one WFP block filter.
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

#[cfg(windows)]
pub(super) struct OwnedWfpEngine(pub(super) HANDLE);

#[cfg(windows)]
impl OwnedWfpEngine {
    pub(super) fn open() -> Result<Self> {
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
pub(super) struct WfpTransaction<'a> {
    engine: &'a OwnedWfpEngine,
    committed: bool,
}

#[cfg(windows)]
impl<'a> WfpTransaction<'a> {
    pub(super) fn begin(engine: &'a OwnedWfpEngine) -> Result<Self> {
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

    pub(super) fn commit(mut self) -> Result<()> {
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
    pub(super) fn layer_guid(self) -> GUID {
        match self.layer {
            WfpAleLayer::AuthConnectV4 => FWPM_LAYER_ALE_AUTH_CONNECT_V4,
            WfpAleLayer::AuthConnectV6 => FWPM_LAYER_ALE_AUTH_CONNECT_V6,
            WfpAleLayer::AuthRecvAcceptV4 => FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4,
            WfpAleLayer::AuthRecvAcceptV6 => FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6,
        }
    }
}

#[cfg(windows)]
fn guid_eq(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

#[cfg(windows)]
pub(super) fn ensure_wfp_provider(engine: HANDLE) -> Result<GUID> {
    let provider_key = GUID::from_u128(IRORI_WFP_PROVIDER_KEY_U128);
    let mut provider_name = wide("Irori Sandbox");
    let mut provider_desc = wide("Irori game network isolation");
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
    let err = unsafe { FwpmProviderAdd0(engine, &provider, std::ptr::null_mut()) };
    if err != ERROR_SUCCESS && err != FWP_E_ALREADY_EXISTS as u32 {
        bail!("FwpmProviderAdd0 failed (WFP error {err:#x})");
    }
    Ok(provider_key)
}

#[cfg(windows)]
pub(super) fn ensure_wfp_sublayer(
    engine: HANDLE,
    provider_key: &mut GUID,
    sublayer_u128: u128,
    name: &str,
    description: &str,
) -> Result<GUID> {
    let sublayer_key = GUID::from_u128(sublayer_u128);
    let mut sublayer_name = wide(name);
    let mut sublayer_desc = wide(description);
    let sublayer = FWPM_SUBLAYER0 {
        subLayerKey: sublayer_key,
        displayData: FWPM_DISPLAY_DATA0 {
            name: sublayer_name.as_mut_ptr(),
            description: sublayer_desc.as_mut_ptr(),
        },
        flags: FWPM_SUBLAYER_FLAG_PERSISTENT,
        providerKey: provider_key,
        weight: u16::MAX,
        ..Default::default()
    };
    // SAFETY: `sublayer`, `provider_key`, and wide strings remain live across `FwpmSubLayerAdd0`.
    let err = unsafe { FwpmSubLayerAdd0(engine, &sublayer, std::ptr::null_mut()) };
    if err != ERROR_SUCCESS && err != FWP_E_ALREADY_EXISTS as u32 {
        bail!("FwpmSubLayerAdd0 failed (WFP error {err:#x})");
    }
    Ok(sublayer_key)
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
pub(super) fn delete_wfp_filter_by_key(engine: HANDLE, filter_key: &GUID) -> Result<()> {
    // SAFETY: `engine` is an open WFP engine handle and `filter_key` is a valid GUID.
    let err = unsafe { FwpmFilterDeleteByKey0(engine, filter_key) };
    if err != ERROR_SUCCESS && !is_wfp_not_found(err, WFP_ERR_FILTER_NOT_FOUND) {
        bail!("FwpmFilterDeleteByKey0 failed (WFP error {err:#x})");
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn check_wfp_delete_result(op: &str, err: u32, not_found: u32) -> Result<()> {
    if err != ERROR_SUCCESS && !is_wfp_not_found(err, not_found) && err != FWP_E_IN_USE as u32 {
        bail!("{op} failed (WFP error {err:#x})");
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn delete_provider_filters_on_sublayer(
    engine: &OwnedWfpEngine,
    provider_key: &mut GUID,
    sublayer_key: &GUID,
) -> Result<()> {
    for spec in build_wfp_filter_specs(true) {
        let template = FWPM_FILTER_ENUM_TEMPLATE0 {
            providerKey: provider_key,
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
            engine,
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
                    let (item_sublayer, filter_id) =
                        unsafe { ((*item).subLayerKey, (*item).filterId) };
                    if !guid_eq(&item_sublayer, sublayer_key) {
                        continue;
                    }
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

    let mut provider_key = ensure_wfp_provider(engine.0)?;
    let sublayer_key = ensure_wfp_sublayer(
        engine.0,
        &mut provider_key,
        IRORI_WFP_SUBLAYER_KEY_U128,
        "Irori Sandbox Sublayer",
        "Blocks all network traffic for the irori-sandbox SID",
    )?;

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

    let mut provider_key = GUID::from_u128(IRORI_WFP_PROVIDER_KEY_U128);
    let sublayer_key = GUID::from_u128(IRORI_WFP_SUBLAYER_KEY_U128);
    delete_provider_filters_on_sublayer(&engine, &mut provider_key, &sublayer_key)?;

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
    irori_core::cmd_spec::hide_console(&mut cmd);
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
