// SPDX-License-Identifier: GPL-3.0-or-later
//! Protobuf definitions and read/write helpers for Battle.net `product.db`
//! (Agent database) and per-folder `.product.db` installation records.

use std::path::Path;

use prost::Message as _;

use crate::compat;
use crate::error::{Error, Result};

/// Maximum size accepted when reading a `product.db` / `.product.db` file (4 MiB).
const PRODUCT_DB_MAX_BYTES: u64 = 4 * 1024 * 1024;

/// Battle.net Agent `product.db` database containing all managed installations.
#[derive(Clone, PartialEq, prost::Message)]
pub struct AgentDatabase {
    #[prost(message, repeated, tag = "1")]
    pub product_installs: Vec<ProductInstall>,
}

/// Single product installation record (both an entry in Agent's `product.db`
/// and the standalone message stored in a game folder's `.product.db`).
#[derive(Clone, PartialEq, prost::Message)]
pub struct ProductInstall {
    #[prost(string, tag = "1")]
    pub uid: String,
    #[prost(string, tag = "2")]
    pub product_code: String,
    #[prost(message, optional, tag = "3")]
    pub settings: Option<UserSettings>,
    #[prost(message, optional, tag = "4")]
    pub cached_product_state: Option<CachedProductState>,
}

/// User-level installation settings stored inside `ProductInstall`.
#[derive(Clone, PartialEq, prost::Message)]
pub struct UserSettings {
    #[prost(string, tag = "1")]
    pub install_path: String,
    #[prost(string, tag = "2")]
    pub play_region: String,
    #[prost(uint32, tag = "5")]
    pub language_setting_type: u32,
    #[prost(string, tag = "6")]
    pub selected_text_language: String,
    #[prost(string, tag = "7")]
    pub selected_speech_language: String,
    #[prost(message, repeated, tag = "8")]
    pub languages: Vec<LanguageSetting>,
    #[prost(string, tag = "13")]
    pub branch: String,
}

/// Installed language entry inside `UserSettings`.
#[derive(Clone, PartialEq, prost::Message)]
pub struct LanguageSetting {
    #[prost(string, tag = "1")]
    pub language: String,
    /// Bitmask: 1 = text, 2 = speech, 3 = both.
    #[prost(uint32, tag = "2")]
    pub option: u32,
}

/// Cached installation state inside `ProductInstall`.
#[derive(Clone, PartialEq, prost::Message)]
pub struct CachedProductState {
    #[prost(message, optional, tag = "1")]
    pub base_product_state: Option<BaseProductState>,
}

/// Core version and completion fields inside `CachedProductState`.
#[derive(Clone, PartialEq, prost::Message)]
pub struct BaseProductState {
    #[prost(bool, tag = "1")]
    pub installed: bool,
    #[prost(bool, tag = "2")]
    pub playable: bool,
    #[prost(bool, tag = "3")]
    pub update_complete: bool,
    #[prost(string, tag = "7")]
    pub current_version_str: String,
    #[prost(string, tag = "12")]
    pub active_build_key: String,
    #[prost(string, tag = "14")]
    pub installed_build_key: String,
    #[prost(string, tag = "17")]
    pub active_tag_string: String,
}

/// Input parameters for constructing a compatible per-folder `.product.db` record.
#[derive(Debug, Clone)]
pub struct LocalProductRecord<'a> {
    pub product_code: &'a str,
    pub install_path: &'a str,
    pub region: &'a str,
    pub locale: &'a str,
    pub version: &'a str,
    pub build_key: &'a str,
    pub tags: &'a str,
    pub subfolder: &'a str,
}

/// Decode a Battle.net Agent `product.db` database from raw bytes.
pub fn decode_agent_db(bytes: &[u8]) -> Result<AgentDatabase> {
    AgentDatabase::decode(bytes).map_err(|err| {
        Error::format(
            "product.db",
            format!("invalid Battle.net Agent database protobuf: {err}"),
        )
    })
}

/// Decode a per-folder `.product.db` single `ProductInstall` message.
pub fn decode_local_record(bytes: &[u8]) -> Result<ProductInstall> {
    ProductInstall::decode(bytes).map_err(|err| {
        Error::format(
            ".product.db",
            format!("invalid local product record protobuf: {err}"),
        )
    })
}

/// Build and encode a Battle.net-compatible per-folder `.product.db` record.
pub fn encode_local_record(info: &LocalProductRecord<'_>) -> Vec<u8> {
    let languages = if info.locale.is_empty() {
        Vec::new()
    } else {
        vec![LanguageSetting {
            language: info.locale.to_owned(),
            option: 3,
        }]
    };
    let install = ProductInstall {
        uid: compat::install_uid(info.product_code),
        product_code: info.product_code.to_owned(),
        settings: Some(UserSettings {
            install_path: info.install_path.to_owned(),
            play_region: info.region.to_owned(),
            language_setting_type: if info.locale.is_empty() { 0 } else { 3 },
            selected_text_language: info.locale.to_owned(),
            selected_speech_language: info.locale.to_owned(),
            languages,
            branch: info.subfolder.to_owned(),
        }),
        cached_product_state: Some(CachedProductState {
            base_product_state: Some(BaseProductState {
                installed: true,
                playable: true,
                update_complete: true,
                current_version_str: info.version.to_owned(),
                active_build_key: info.build_key.to_owned(),
                installed_build_key: info.build_key.to_owned(),
                active_tag_string: info.tags.to_owned(),
            }),
        }),
    };
    install.encode_to_vec()
}

/// Returns `true` when `bytes` matches our minimal 4-field `.product.db` layout
/// (fields `[1, 2, 3, 4]` at the top level and only field `[1]` inside
/// `cached_product_state`).
///
/// Official Battle.net Agent writes additional fields (progress, update state,
/// extra settings) so this guard prevents overwriting an official `.product.db`.
pub fn is_minimal_record(bytes: &[u8]) -> bool {
    let Some(top) = parse_len_delimited_fields(bytes) else {
        return false;
    };
    let top_tags: Vec<u64> = top.iter().map(|(tag, _)| *tag).collect();
    if top_tags != [1, 2, 3, 4] {
        return false;
    }
    let Some((_, state_bytes)) = top.get(3) else {
        return false;
    };
    let Some(state_fields) = parse_len_delimited_fields(state_bytes) else {
        return false;
    };
    state_fields.len() == 1 && state_fields[0].0 == 1
}

fn parse_len_delimited_fields(mut rest: &[u8]) -> Option<Vec<(u64, &[u8])>> {
    let mut out = Vec::new();
    while !rest.is_empty() {
        let key = take_varint(&mut rest)?;
        if key & 7 != 2 {
            return None;
        }
        let len = usize::try_from(take_varint(&mut rest)?).ok()?;
        let (value, after) = rest.split_at_checked(len)?;
        out.push((key >> 3, value));
        rest = after;
    }
    Some(out)
}

fn take_varint(rest: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let (&byte, after) = rest.split_first()?;
        *rest = after;
        value |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

/// Read a bounded `product.db` file from disk.
pub(crate) fn read_bounded_file(path: &Path) -> Result<Vec<u8>> {
    let meta = std::fs::metadata(path).map_err(|e| Error::io(path, e))?;
    if meta.len() > PRODUCT_DB_MAX_BYTES {
        return Err(Error::ResponseTooLarge {
            context: "product.db",
            limit: PRODUCT_DB_MAX_BYTES,
        });
    }
    std::fs::read(path).map_err(|e| Error::io(path, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_product_record_round_trips() {
        let encoded = encode_local_record(&LocalProductRecord {
            product_code: "hsb",
            install_path: "/games/Hearthstone",
            region: "us",
            locale: "enUS",
            version: "31.0.0.1",
            build_key: "0123456789abcdef0123456789abcdef",
            tags: "Windows x86_64 US? enUS speech?:Windows x86_64 US? enUS text?",
            subfolder: "",
        });
        let decoded = decode_local_record(&encoded).expect("decode local record");
        assert_eq!(decoded.uid, "hs_beta");
        assert_eq!(decoded.product_code, "hsb");
        let settings = decoded.settings.expect("settings");
        assert_eq!(settings.install_path, "/games/Hearthstone");
        assert_eq!(settings.play_region, "us");
        assert_eq!(settings.selected_text_language, "enUS");
        let base = decoded
            .cached_product_state
            .and_then(|s| s.base_product_state)
            .expect("base state");
        assert!(base.installed && base.playable && base.update_complete);
        assert_eq!(base.current_version_str, "31.0.0.1");
        assert_eq!(base.installed_build_key, "0123456789abcdef0123456789abcdef");
        assert!(is_minimal_record(&encoded));

        // Extra top-level field (as written by official Battle.net Agent) is preserved.
        let mut official = encoded.clone();
        official.extend_from_slice(&[7 << 3, 1]);
        assert!(!is_minimal_record(&official));
        assert!(!is_minimal_record(&[]));
        assert!(!is_minimal_record(&[0xff]));
    }
}
