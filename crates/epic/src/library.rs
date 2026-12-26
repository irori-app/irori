//! The account's games: builds per platform plus store metadata.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use anyhow::Result;
use futures::StreamExt as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::api::{Asset, Client, Session, Sidecar};

/// Key-image kinds Irori renders; other catalog images are discarded on load.
const KEPT_IMAGE_KINDS: &[&str] = &[
    "DieselGameBox",
    "OfferImageWide",
    "DieselGameBoxTall",
    "OfferImageTall",
    "DieselStoreFrontTall",
    "DieselGameBoxLogo",
];

/// Custom-attribute keys Irori reads from Epic catalog items.
fn is_kept_custom_attr(key: &str) -> bool {
    matches!(
        key,
        "ThirdPartyManagedApp"
            | "ThirdPartyManagedProvider"
            | "partnerLinkType"
            | "partnerLinkId"
            | "GameID"
            | "RegistryPath"
            | "RegistryKey"
            | "CanRunOffline"
            | "OwnershipToken"
            | "FolderName"
            | "AdditionalCommandLine"
            | "AdditionalCommandline"
            | "CloudSaveFolder"
            | "CloudSaveFolder_MAC"
            | "CloudIncludeList"
            | "CloudExcludeList"
    ) || key.starts_with("extraLaunchOption_")
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Category {
    pub path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyImage {
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ReleaseInfo {
    pub app_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MainGameItem {
    pub id: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub release_info: Vec<ReleaseInfo>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DlcItem {
    pub title: String,
    pub entitlement_name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub release_info: Vec<ReleaseInfo>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomAttribute {
    pub value: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AgeGating {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rating_system: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_rating: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub age_control: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub descriptor: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub descriptors: Vec<String>,
}

fn de_key_images<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<KeyImage>, D::Error> {
    let mut images = Vec::<KeyImage>::deserialize(d)?;
    images.retain(|img| !img.url.is_empty() && KEPT_IMAGE_KINDS.contains(&img.kind.as_str()));
    Ok(images)
}

fn de_custom_attributes<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, CustomAttribute>, D::Error> {
    let raw = Option::<BTreeMap<String, Value>>::deserialize(d)?.unwrap_or_default();
    let mut out = BTreeMap::new();
    for (k, v) in raw {
        if !is_kept_custom_attr(&k) {
            continue;
        }
        if let Some(val) = v.get("value").and_then(Value::as_str) {
            out.insert(
                k,
                CustomAttribute {
                    value: val.to_string(),
                },
            );
        }
    }
    Ok(out)
}

fn parse_age_gating_value(key: Option<String>, v: &Value) -> Option<AgeGating> {
    if !v.is_object() {
        return None;
    }
    let text = |field: &str| match v.get(field) {
        Some(Value::String(s)) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    };
    let key = key.or_else(|| text("key"));
    let rating_system = text("ratingSystem");
    let game_rating = text("gameRating").or_else(|| text("rating"));
    let age_control = v
        .get("ageControl")
        .and_then(|a| a.as_u64().or_else(|| a.as_str()?.trim().parse().ok()))
        .and_then(|a| u8::try_from(a).ok());
    let (descriptor, descriptors) = match v.get("descriptor").or_else(|| v.get("descriptors")) {
        Some(Value::String(s)) => (Some(s.clone()), Vec::new()),
        Some(Value::Array(list)) => (
            None,
            list.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect(),
        ),
        _ => (None, Vec::new()),
    };
    Some(AgeGating {
        key,
        rating_system,
        game_rating,
        age_control,
        descriptor,
        descriptors,
    })
}

fn de_age_gatings<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<AgeGating>, D::Error> {
    let raw = Option::<Value>::deserialize(d)?.unwrap_or(Value::Null);
    let out = match raw {
        Value::Object(map) => map
            .into_iter()
            .filter_map(|(k, v)| parse_age_gating_value(Some(k), &v))
            .collect(),
        Value::Array(list) => list
            .into_iter()
            .filter_map(|v| parse_age_gating_value(None, &v))
            .collect(),
        _ => Vec::new(),
    };
    Ok(out)
}

/// Compact typed subset of an Epic catalog item; drops unused fields and raw
/// `serde_json::Value` trees on load.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CatalogMetadata {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub namespace: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub short_description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub developer: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<Category>,
    #[serde(
        deserialize_with = "de_key_images",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub key_images: Vec<KeyImage>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub release_info: Vec<ReleaseInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main_game_item: Option<MainGameItem>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dlc_item_list: Vec<DlcItem>,
    #[serde(
        deserialize_with = "de_custom_attributes",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub custom_attributes: BTreeMap<String, CustomAttribute>,
    #[serde(
        deserialize_with = "de_age_gatings",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub age_gatings: Vec<AgeGating>,
}

impl CatalogMetadata {
    /// Parse a catalog JSON value into its compact typed form.
    pub fn from_value(value: Value) -> Self {
        serde_json::from_value(value).unwrap_or_default()
    }

    /// Whether no catalog metadata has been loaded for this record yet.
    pub fn is_empty(&self) -> bool {
        self.id.is_empty()
            && self.namespace.is_empty()
            && self.title.is_empty()
            && self.release_info.is_empty()
            && self.main_game_item.is_none()
            && self.custom_attributes.is_empty()
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.custom_attributes.get(name).map(|a| a.value.as_str())
    }
}

/// One app of the account. Irori's own catalogue format.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameRecord {
    pub app_name: String,
    pub app_title: String,
    /// Build per platform (`Windows`, `Win32`, `Mac`); empty for games
    /// installed through another store (EA app, Ubisoft Connect).
    pub asset_infos: BTreeMap<String, Asset>,
    /// Typed subset of the store API catalog item (no raw JSON trees kept).
    pub metadata: CatalogMetadata,
    pub sidecar: Option<Sidecar>,
}

impl GameRecord {
    fn attr(&self, name: &str) -> Option<&str> {
        self.metadata.attr(name)
    }

    pub fn namespace(&self) -> &str {
        &self.metadata.namespace
    }

    pub fn catalog_item_id(&self) -> &str {
        &self.metadata.id
    }

    pub fn is_dlc(&self) -> bool {
        self.metadata.main_game_item.is_some()
    }

    /// Catalog id of the base game of a DLC.
    pub fn main_game_id(&self) -> Option<&str> {
        self.metadata
            .main_game_item
            .as_ref()
            .map(|m| m.id.as_str())
            .filter(|id| !id.is_empty())
    }

    /// App name of the base game of a DLC.
    pub fn main_game_app(&self) -> Option<&str> {
        self.metadata
            .main_game_item
            .as_ref()?
            .release_info
            .first()
            .map(|r| r.app_id.as_str())
            .filter(|id| !id.is_empty())
    }

    pub fn is_launchable_addon(&self) -> bool {
        self.metadata
            .categories
            .iter()
            .any(|c| c.path == "addons/launchable")
    }

    pub fn third_party_store(&self) -> Option<&str> {
        self.attr("ThirdPartyManagedApp")
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.attr("ThirdPartyManagedProvider")
                    .filter(|s| !s.is_empty())
            })
    }

    pub fn is_origin_game(&self) -> bool {
        self.third_party_store().is_some_and(|s| {
            s.eq_ignore_ascii_case("origin") || s.eq_ignore_ascii_case("the ea app")
        })
    }

    pub fn is_ubisoft_game(&self) -> bool {
        self.third_party_store().is_some_and(|s| {
            let norm: String = s
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .map(|c| c.to_ascii_lowercase())
                .collect();
            matches!(norm.as_str(), "ubisoftconnect" | "uplay")
        })
    }

    pub fn partner_link_type(&self) -> Option<&str> {
        self.attr("partnerLinkType")
    }

    pub fn partner_link_id(&self) -> Option<&str> {
        self.attr("partnerLinkId")
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn registry_path(&self) -> Option<&str> {
        self.attr("RegistryPath")
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    /// Numeric Ubisoft Connect product ID from `GameID`, falling back to the
    /// trailing numeric segment of `RegistryPath` (for example
    /// `SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs\410`).
    pub fn ubisoft_game_id(&self) -> Option<&str> {
        if let Some(id) = self
            .attr("GameID")
            .map(str::trim)
            .filter(|s| is_ubisoft_product_id(s))
        {
            return Some(id);
        }
        self.registry_path().and_then(ubisoft_id_from_registry_path)
    }

    pub fn can_run_offline(&self) -> bool {
        self.attr("CanRunOffline").unwrap_or("true") == "true"
    }

    pub fn requires_ownership_token(&self) -> bool {
        self.attr("OwnershipToken")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"))
    }

    pub fn folder_name(&self) -> &str {
        self.attr("FolderName")
            .filter(|f| !f.trim().is_empty())
            .unwrap_or(&self.app_name)
    }

    pub fn additional_command_line(&self) -> Option<&str> {
        self.attr("AdditionalCommandLine")
            .or_else(|| self.attr("AdditionalCommandline"))
            .filter(|s| !s.trim().is_empty())
    }

    /// Cloud-save folder template for the platform (`Mac` or Windows).
    pub fn cloud_save_folder(&self, platform: &str) -> Option<&str> {
        let key = if platform == "Mac" {
            "CloudSaveFolder_MAC"
        } else {
            "CloudSaveFolder"
        };
        self.attr(key).filter(|s| !s.is_empty())
    }

    /// Include/exclude patterns of cloud saves.
    pub fn cloud_filters(&self) -> (Option<Vec<String>>, Option<Vec<String>>) {
        let split = |s: &str| s.split(',').map(|p| p.trim().to_string()).collect();
        (
            self.attr("CloudIncludeList").map(split),
            self.attr("CloudExcludeList").map(split),
        )
    }

    /// `extraLaunchOption_NNN_Name/Args` pairs, sorted by name.
    pub fn launch_options(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for i in 1.. {
            let (Some(name), Some(args)) = (
                self.attr(&format!("extraLaunchOption_{i:03}_Name")),
                self.attr(&format!("extraLaunchOption_{i:03}_Args")),
            ) else {
                break;
            };
            out.push((name.to_string(), args.to_string()));
        }
        out.sort();
        out
    }

    /// DLCs of the catalog entry: (title, entitlement name, app name if it
    /// has its own build).
    pub fn dlc_items(&self) -> Vec<(String, String, Option<String>)> {
        self.metadata
            .dlc_item_list
            .iter()
            .map(|d| {
                let app = d
                    .release_info
                    .first()
                    .map(|r| r.app_id.clone())
                    .filter(|s| !s.is_empty());
                (d.title.clone(), d.entitlement_name.clone(), app)
            })
            .collect()
    }

    pub fn version(&self, platform: &str) -> Option<&str> {
        self.asset_infos
            .get(platform)
            .map(|a| a.build_version.as_str())
    }

    /// The sidecar's `deploymentId` (EOS deployment passed to games).
    pub fn deployment_id(&self) -> Option<&str> {
        self.sidecar.as_ref()?.config.get("deploymentId")?.as_str()
    }
}

fn is_ubisoft_product_id(s: &str) -> bool {
    !s.is_empty()
        && s.bytes().all(|b| b.is_ascii_digit())
        && s.parse::<u32>().is_ok_and(|id| id > 0)
}

fn ubisoft_id_from_registry_path(path: &str) -> Option<&str> {
    let mut segments = path
        .split(['\\', '/'])
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let mut last = segments.next_back()?;
    if last.eq_ignore_ascii_case("InstallDir") {
        last = segments.next_back()?;
    }
    if !is_ubisoft_product_id(last) {
        return None;
    }
    let prev_is_installs = segments
        .next_back()
        .is_some_and(|s| s.eq_ignore_ascii_case("Installs"));
    let lower = path.to_ascii_lowercase();
    if prev_is_installs || lower.contains("ubisoft") || lower.contains("uplay") {
        Some(last)
    } else {
        None
    }
}

/// Bring `known` (app name → record) up to date: fetch the builds for
/// `platforms` and the metadata of new or changed apps, plus the library
/// entries without builds. Returns the full list for the account, reusing
/// unchanged [`Arc<GameRecord>`] entries without cloning their metadata.
pub async fn sync(
    client: &Client,
    session: &Session,
    platforms: &BTreeSet<String>,
    known: &HashMap<String, Arc<GameRecord>>,
    force: bool,
) -> Result<Vec<Arc<GameRecord>>> {
    let mut assets: BTreeMap<String, BTreeMap<String, Asset>> = BTreeMap::new();
    for platform in platforms {
        for asset in client.assets(session, platform).await? {
            assets
                .entry(asset.app_name.clone())
                .or_default()
                .insert(platform.clone(), asset);
        }
    }

    let mut out: Vec<Arc<GameRecord>> = Vec::new();
    let mut fetch: Vec<(String, BTreeMap<String, Asset>, bool)> = Vec::new();
    for (app, infos) in assets {
        if infos.values().any(|a| a.namespace == "ue") {
            continue;
        }
        let windows_rvn = infos.get("Windows").map_or(0, |a| a.sidecar_rvn);
        match known.get(&app) {
            Some(rec) if !force => {
                let build_changed = infos
                    .iter()
                    .any(|(p, a)| rec.version(p) != Some(a.build_version.as_str()));
                let sidecar_changed =
                    windows_rvn > 0 && rec.sidecar.as_ref().map(|s| s.rev) != Some(windows_rvn);
                if build_changed || sidecar_changed || rec.metadata.is_empty() {
                    fetch.push((app, infos, sidecar_changed));
                } else if rec.asset_infos == infos {
                    out.push(Arc::clone(rec));
                } else {
                    out.push(Arc::new(GameRecord {
                        asset_infos: infos,
                        ..(**rec).clone()
                    }));
                }
            }
            _ => fetch.push((app, infos, windows_rvn > 0)),
        }
    }

    let fetched: Vec<Result<Arc<GameRecord>>> = futures::stream::iter(fetch)
        .map(|(app, infos, sidecar)| async move {
            let first = infos.values().next().cloned().unwrap_or_default();
            let raw_metadata = client
                .catalog_item(session, &first.namespace, &first.catalog_item_id)
                .await?;
            let metadata = raw_metadata.map_or_else(
                || CatalogMetadata {
                    title: "Unknown".into(),
                    ..Default::default()
                },
                CatalogMetadata::from_value,
            );
            let sidecar = if sidecar {
                client
                    .manifest_info(
                        session,
                        &first.namespace,
                        &first.catalog_item_id,
                        &app,
                        "Windows",
                    )
                    .await
                    .ok()
                    .and_then(|i| i.sidecar)
            } else {
                known.get(&app).and_then(|r| r.sidecar.clone())
            };
            Ok(Arc::new(GameRecord {
                app_title: metadata.title.clone(),
                app_name: app,
                asset_infos: infos,
                metadata,
                sidecar,
            }))
        })
        .buffer_unordered(16)
        .collect()
        .await;
    for r in fetched {
        out.push(r?);
    }

    // Games owned through Epic but installed through another store.
    let with_builds: BTreeSet<String> = out.iter().map(|r| r.app_name.clone()).collect();
    let items = client.library_items(session).await?;
    let extra: Vec<(String, String, String)> = items
        .into_iter()
        .filter(|i| i.namespace != "ue" && i.sandbox_type != "PRIVATE")
        .filter_map(|i| Some((i.app_name?, i.namespace, i.catalog_item_id)))
        .filter(|(app, _, _)| app != "1" && !with_builds.contains(app))
        .collect();
    let fetched: Vec<Result<Option<Arc<GameRecord>>>> = futures::stream::iter(extra)
        .map(|(app, ns, cat)| async move {
            if let Some(rec) = known.get(&app).filter(|r| !force && !r.metadata.is_empty()) {
                if rec.asset_infos.is_empty() {
                    return Ok(Some(Arc::clone(rec)));
                }
                return Ok(Some(Arc::new(GameRecord {
                    asset_infos: BTreeMap::new(),
                    ..(**rec).clone()
                })));
            }
            let Some(raw_metadata) = client.catalog_item(session, &ns, &cat).await? else {
                return Ok(None);
            };
            let metadata = CatalogMetadata::from_value(raw_metadata);
            Ok(Some(Arc::new(GameRecord {
                app_title: metadata.title.clone(),
                app_name: app,
                asset_infos: BTreeMap::new(),
                metadata,
                sidecar: None,
            })))
        })
        .buffer_unordered(16)
        .collect()
        .await;
    for r in fetched {
        out.extend(r?);
    }
    out.sort_by(|a, b| a.app_name.cmp(&b.app_name));
    out.dedup_by(|a, b| a.app_name == b.app_name);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use irori_depot::test_server::{Resp, TestServer};
    use serde_json::json;

    use super::*;
    use crate::api::tests::{endpoints, session};

    #[test]
    fn reads_custom_attributes() {
        let rec = GameRecord {
            app_name: "Sugar".into(),
            metadata: CatalogMetadata::from_value(json!({
                "id": "cat", "namespace": "ns",
                "categories": [{"path": "addons/launchable"}],
                "mainGameItem": {"id": "base", "releaseInfo": [{"appId": "Base"}]},
                "customAttributes": {
                    "CanRunOffline": {"value": "false"},
                    "OwnershipToken": {"value": "True"},
                    "FolderName": {"value": "SugarDir"},
                    "CloudSaveFolder": {"value": "{AppData}/S"},
                    "CloudIncludeList": {"value": "a.sav, b/"},
                    "extraLaunchOption_001_Name": {"value": "Zed"},
                    "extraLaunchOption_001_Args": {"value": "-z"},
                    "extraLaunchOption_002_Name": {"value": "Alpha"},
                    "extraLaunchOption_002_Args": {"value": "-a"},
                    "ThirdPartyManagedApp": {"value": "Origin"},
                    "UnusedHugeBlob": {"value": "discarded"}
                },
                "dlcItemList": [{"title": "D", "entitlementName": "E", "releaseInfo": [{"appId": "DlcApp"}]},
                                {"title": "Cosmetic", "entitlementName": "C"}]
            })),
            sidecar: Some(Sidecar {
                config: json!({"deploymentId": "dep"}),
                rev: 1,
            }),
            ..Default::default()
        };
        assert_eq!((rec.namespace(), rec.catalog_item_id()), ("ns", "cat"));
        assert!(rec.is_dlc() && rec.is_launchable_addon() && rec.is_origin_game());
        assert_eq!(rec.main_game_app(), Some("Base"));
        assert!(!rec.can_run_offline() && rec.requires_ownership_token());
        assert_eq!(rec.folder_name(), "SugarDir");
        assert_eq!(rec.cloud_save_folder("Windows"), Some("{AppData}/S"));
        assert_eq!(rec.cloud_save_folder("Mac"), None);
        assert_eq!(rec.cloud_filters().0.unwrap(), ["a.sav", "b/"]);
        assert_eq!(
            rec.launch_options(),
            [("Alpha".into(), "-a".into()), ("Zed".into(), "-z".into())]
        );
        assert_eq!(
            rec.dlc_items()[0],
            ("D".into(), "E".into(), Some("DlcApp".into()))
        );
        assert_eq!(rec.dlc_items()[1].2, None);
        assert_eq!(rec.deployment_id(), Some("dep"));
        assert!(
            !rec.metadata
                .custom_attributes
                .contains_key("UnusedHugeBlob")
        );
    }

    #[tokio::test]
    async fn syncs_the_library() {
        let server = TestServer::start(|req| {
            let p = req.path.as_str();
            if p.starts_with("/launcher/api/public/assets/Windows") {
                Resp::json(json!([
                    {"appName": "Sugar", "buildVersion": "2", "catalogItemId": "c1", "namespace": "ns"},
                    {"appName": "Same", "buildVersion": "1", "catalogItemId": "c2", "namespace": "ns"},
                    {"appName": "Asset", "buildVersion": "1", "catalogItemId": "c3", "namespace": "ue"}]))
            } else if p.starts_with("/catalog/api/shared/namespace/ns/bulk/items?id=c1") {
                Resp::json(json!({"c1": {"id": "c1", "title": "Sugar"}}))
            } else if p.starts_with("/catalog/api/shared/namespace/ea/bulk/items?id=c9") {
                Resp::json(json!({"c9": {"id": "c9", "title": "EA Game"}}))
            } else if p.starts_with("/library/api/public/items") {
                Resp::json(json!({"records": [
                    {"appName": "EaGame", "namespace": "ea", "catalogItemId": "c9", "sandboxType": "PUBLIC"},
                    {"appName": "Sugar", "namespace": "ns", "catalogItemId": "c1"},
                    {"appName": "Hidden", "namespace": "x", "catalogItemId": "c0", "sandboxType": "PRIVATE"}
                ], "responseMetadata": {}}))
            } else {
                Resp::status(404)
            }
        });
        let client =
            Client::with_endpoints(crate::Identity::default(), endpoints(&server)).unwrap();
        let mut known: HashMap<String, Arc<GameRecord>> = HashMap::new();
        let mut same = GameRecord {
            app_name: "Same".into(),
            app_title: "Cached".into(),
            metadata: CatalogMetadata::from_value(json!({"title": "Cached"})),
            ..Default::default()
        };
        same.asset_infos.insert(
            "Windows".into(),
            Asset {
                app_name: "Same".into(),
                build_version: "1".into(),
                catalog_item_id: "c2".into(),
                namespace: "ns".into(),
                ..Default::default()
            },
        );
        let same = Arc::new(same);
        known.insert("Same".to_string(), Arc::clone(&same));
        let platforms: BTreeSet<String> = ["Windows".to_string()].into();
        let list = sync(&client, &session(), &platforms, &known, false)
            .await
            .unwrap();
        let names: Vec<&str> = list.iter().map(|r| r.app_name.as_str()).collect();
        assert_eq!(names, ["EaGame", "Same", "Sugar"]);
        assert_eq!(list[1].app_title, "Cached");
        assert!(
            Arc::ptr_eq(&same, &list[1]),
            "unchanged record reuses its Arc without cloning metadata"
        );
        assert_eq!(list[2].app_title, "Sugar");
        assert_eq!(list[2].version("Windows"), Some("2"));
        assert!(list[0].asset_infos.is_empty());
        let catalog_calls = server
            .requests()
            .iter()
            .filter(|r| r.path.contains("/catalog/"))
            .count();
        assert_eq!(catalog_calls, 2, "unchanged apps keep their metadata");

        // A second sync with all records already known reuses both build-backed
        // and library-only Arc entries.
        let known2: HashMap<String, Arc<GameRecord>> = list
            .iter()
            .map(|r| (r.app_name.clone(), Arc::clone(r)))
            .collect();
        let list2 = sync(&client, &session(), &platforms, &known2, false)
            .await
            .unwrap();
        assert_eq!(list2.len(), list.len());
        for (before, after) in list.iter().zip(&list2) {
            assert!(
                Arc::ptr_eq(before, after),
                "{} should reuse its Arc when unchanged",
                before.app_name
            );
        }
    }
}
