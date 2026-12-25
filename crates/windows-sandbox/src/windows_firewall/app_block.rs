//! Per-executable Windows Filtering Platform (WFP) network blocking
//! (`FWPM_CONDITION_ALE_APP_ID`) for Windows games running as the normal user
//! (`noNetwork = true`, `noHome = false`).

use std::path::Path;

#[cfg(any(windows, test))]
use super::{
    WFP_ACTION_BLOCK_CODE, WFP_FILTER_FLAG_PERSISTENT, WFP_HIGH_PRIORITY_WEIGHT, WfpAleLayer,
    WfpFilterSpec,
};
use crate::config::strip_verbatim_prefix;

#[cfg(windows)]
use {
    super::{
        IRORI_WFP_APP_SUBLAYER_KEY_U128, IRORI_WFP_PROVIDER_KEY_U128, OwnedWfpEngine,
        WFP_ERR_PROVIDER_NOT_FOUND, WFP_ERR_SUBLAYER_NOT_FOUND, WfpTransaction,
        check_wfp_delete_result, delete_provider_filters_on_sublayer, delete_wfp_filter_by_key,
        ensure_wfp_provider, ensure_wfp_sublayer,
    },
    crate::config::validate_firewall_exe,
    crate::windows::wide,
    anyhow::{Result, bail},
    std::path::PathBuf,
    windows_sys::Win32::Foundation::ERROR_SUCCESS,
    windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::{
        FWP_BYTE_BLOB, FWP_BYTE_BLOB_TYPE, FWP_CONDITION_VALUE0, FWP_CONDITION_VALUE0_0,
        FWP_MATCH_EQUAL, FWP_UINT8, FWP_VALUE0, FWP_VALUE0_0, FWPM_ACTION0,
        FWPM_CONDITION_ALE_APP_ID, FWPM_DISPLAY_DATA0, FWPM_FILTER_CONDITION0, FWPM_FILTER0,
        FwpmFilterAdd0, FwpmFreeMemory0, FwpmGetAppIdFromFileName0, FwpmProviderDeleteByKey0,
        FwpmSubLayerDeleteByKey0,
    },
    windows_sys::core::GUID,
};

/// Normalize an executable path for case-insensitive, slash-invariant matching
/// and deterministic per-executable WFP filter key derivation.
pub(crate) fn normalize_app_exe_key(exe: &Path) -> String {
    strip_verbatim_prefix(exe)
        .replace('/', r"\")
        .to_ascii_lowercase()
}

/// Deterministic 128-bit WFP filter key for `(exe, layer)`.
///
/// Uses domain-separated FNV-1a-128 with RFC 4122 version 5 / variant 2 bits
/// set, keeping per-app filter GUIDs strictly disjoint from the version-4
/// provider, sublayer, and SID-scoped filter GUIDs.
#[cfg(any(windows, test))]
pub(crate) fn app_wfp_filter_key(exe: &Path, layer: WfpAleLayer) -> u128 {
    const FNV_OFFSET_128: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const FNV_PRIME_128: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

    let layer_tag: u8 = match layer {
        WfpAleLayer::AuthConnectV4 => 1,
        WfpAleLayer::AuthConnectV6 => 2,
        WfpAleLayer::AuthRecvAcceptV4 => 3,
        WfpAleLayer::AuthRecvAcceptV6 => 4,
    };
    let normalized = normalize_app_exe_key(exe);
    let mut hash = FNV_OFFSET_128;
    for byte in b"irori-wfp-app-v1:"
        .iter()
        .copied()
        .chain(std::iter::once(layer_tag))
        .chain(std::iter::once(b':'))
        .chain(normalized.bytes())
    {
        hash ^= u128::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME_128);
    }
    // Set RFC 4122 version = 5 (bits 76..80) and variant = 10b (bits 62..64).
    hash = (hash & !(0xF_u128 << 76)) | (0x5_u128 << 76);
    hash = (hash & !(0x3_u128 << 62)) | (0x2_u128 << 62);
    hash
}

/// Build the 4 deterministic per-executable WFP filter specifications covering
/// outbound IPv4/IPv6 (`ALE_AUTH_CONNECT`) and inbound IPv4/IPv6
/// (`ALE_AUTH_RECV_ACCEPT`).
#[cfg(any(windows, test))]
pub(crate) fn build_app_wfp_filter_specs(exe: &Path, persistent: bool) -> [WfpFilterSpec; 4] {
    let flags = if persistent {
        WFP_FILTER_FLAG_PERSISTENT
    } else {
        0
    };
    [
        (WfpAleLayer::AuthConnectV4, "Irori App Block Outbound IPv4"),
        (WfpAleLayer::AuthConnectV6, "Irori App Block Outbound IPv6"),
        (
            WfpAleLayer::AuthRecvAcceptV4,
            "Irori App Block Inbound IPv4",
        ),
        (
            WfpAleLayer::AuthRecvAcceptV6,
            "Irori App Block Inbound IPv6",
        ),
    ]
    .map(|(layer, display_name)| WfpFilterSpec {
        filter_key: app_wfp_filter_key(exe, layer),
        layer,
        display_name,
        flags,
        action_type: WFP_ACTION_BLOCK_CODE,
        weight: WFP_HIGH_PRIORITY_WEIGHT,
    })
}

#[cfg(windows)]
struct OwnedAppId(*mut FWP_BYTE_BLOB);

#[cfg(windows)]
impl OwnedAppId {
    fn from_file_name(exe: &Path) -> Result<Self> {
        let clean = strip_verbatim_prefix(exe);
        let exe_wide = wide(&clean);
        let mut blob: *mut FWP_BYTE_BLOB = std::ptr::null_mut();
        // SAFETY: `exe_wide` is NUL-terminated; `blob` is freed via `FwpmFreeMemory0` on Drop.
        let err = unsafe { FwpmGetAppIdFromFileName0(exe_wide.as_ptr(), &mut blob) };
        if err != ERROR_SUCCESS || blob.is_null() {
            bail!(
                "FwpmGetAppIdFromFileName0 failed for {} (WFP error {err:#x})",
                exe.display()
            );
        }
        Ok(Self(blob))
    }

    fn as_ptr(&self) -> *mut FWP_BYTE_BLOB {
        self.0
    }
}

#[cfg(windows)]
impl Drop for OwnedAppId {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was allocated by `FwpmGetAppIdFromFileName0`.
            unsafe { FwpmFreeMemory0((&raw mut self.0).cast()) };
            self.0 = std::ptr::null_mut();
        }
    }
}

/// Install or refresh the 4 deterministic per-executable WFP block filters for
/// `exe` inside a single atomic transaction.
#[cfg(windows)]
pub(crate) fn helper_firewall_app_block(exe: &Path, persistent: bool) -> Result<()> {
    validate_firewall_exe(exe)?;
    let app_id = OwnedAppId::from_file_name(exe)?;

    let engine = OwnedWfpEngine::open()?;
    let txn = WfpTransaction::begin(&engine)?;

    let mut provider_key = ensure_wfp_provider(engine.0)?;
    let sublayer_key = ensure_wfp_sublayer(
        engine.0,
        &mut provider_key,
        IRORI_WFP_APP_SUBLAYER_KEY_U128,
        "Irori App Network Block Sublayer",
        "Blocks network traffic for network-blocked games running as the current user",
    )?;

    let mut condition = FWPM_FILTER_CONDITION0 {
        fieldKey: FWPM_CONDITION_ALE_APP_ID,
        matchType: FWP_MATCH_EQUAL,
        conditionValue: FWP_CONDITION_VALUE0 {
            r#type: FWP_BYTE_BLOB_TYPE,
            Anonymous: FWP_CONDITION_VALUE0_0 {
                byteBlob: app_id.as_ptr(),
            },
        },
    };
    let mut filter_desc = wide("Block network access for Irori game executable");

    for spec in build_app_wfp_filter_specs(exe, persistent) {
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
        // SAFETY: all pointers inside `filter` (`app_id`, `condition`, wide
        // strings, `provider_key`) live across `FwpmFilterAdd0`.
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

/// Remove per-executable WFP block filters for `exes` (or all filters on the
/// Irori app-block sublayer when `exes` is empty), then remove the sublayer
/// and provider if no filters remain.
#[cfg(windows)]
pub(crate) fn helper_firewall_app_clear(exes: &[PathBuf]) -> Result<()> {
    let engine = OwnedWfpEngine::open()?;
    let txn = WfpTransaction::begin(&engine)?;

    let mut provider_key = GUID::from_u128(IRORI_WFP_PROVIDER_KEY_U128);
    let sublayer_key = GUID::from_u128(IRORI_WFP_APP_SUBLAYER_KEY_U128);

    if exes.is_empty() {
        delete_provider_filters_on_sublayer(&engine, &mut provider_key, &sublayer_key)?;
    } else {
        for exe in exes {
            validate_firewall_exe(exe)?;
            for spec in build_app_wfp_filter_specs(exe, true) {
                delete_wfp_filter_by_key(engine.0, &GUID::from_u128(spec.filter_key))?;
            }
        }
    }

    // SAFETY: `sublayer_key` is a valid local GUID.
    let err = unsafe { FwpmSubLayerDeleteByKey0(engine.0, &sublayer_key) };
    check_wfp_delete_result("FwpmSubLayerDeleteByKey0", err, WFP_ERR_SUBLAYER_NOT_FOUND)?;

    // SAFETY: `provider_key` is a valid local GUID.
    let err = unsafe { FwpmProviderDeleteByKey0(engine.0, &provider_key) };
    check_wfp_delete_result("FwpmProviderDeleteByKey0", err, WFP_ERR_PROVIDER_NOT_FOUND)?;

    txn.commit()
}
