//! Mapping Epic's typed [`GameRecord`] metadata directly to [`GameInfo`].

use std::collections::{HashMap, HashSet};

use irori_core::age_rating;
use irori_core::{AgeRating, DlcInfo, GameInfo, InstallPlatform, RatingSystem, Runner};
use irori_epic_api::library::{AgeGating, GameRecord, ReleaseInfo};
use once_cell::sync::Lazy;
use regex::Regex;

use crate::state::InstalledMap;

/// Latest build per platform: `platform → app_name → build_version`.
pub(crate) type Assets = HashMap<String, HashMap<String, String>>;

/// The latest builds of every app.
pub(crate) fn assets_of<'a>(records: impl IntoIterator<Item = &'a GameRecord>) -> Assets {
    let mut out = Assets::new();
    for r in records {
        for (platform, a) in &r.asset_infos {
            out.entry(platform.clone())
                .or_default()
                .insert(r.app_name.clone(), a.build_version.clone());
        }
    }
    out
}

/// Convert typed catalog `ageGatings` entries into normalized [`AgeRating`]s.
pub(crate) fn age_ratings(gatings: &[AgeGating]) -> Vec<AgeRating> {
    let mut out: Vec<AgeRating> = gatings
        .iter()
        .filter_map(|g| {
            let system = g
                .rating_system
                .as_deref()
                .and_then(RatingSystem::from_key)
                .or_else(|| g.key.as_deref().and_then(RatingSystem::from_key))?;
            let rating = g.game_rating.as_deref().unwrap_or_default();
            let descriptors = match &g.descriptor {
                Some(s) => age_rating::split_descriptors(s, true),
                None => g.descriptors.clone(),
            };
            AgeRating::new(system, rating, descriptors, g.age_control)
        })
        .collect();
    irori_core::util::sort_by_key(&mut out, |r| r.system);
    out.dedup_by_key(|r| r.system);
    out
}

/// `https://www.epicgames.com/store/product/<clean title>`.
///
/// Heroic's character class also kept `(`, `)` and `|`, producing broken
/// URLs; those are removed here. Heroic also dropped the letter after an
/// apostrophe ("Assassin's" became `assassin`), where Epic's slugs keep it
/// (`assassins-creed-unity`): an apostrophe, straight or curly, is only
/// removed.
pub(crate) fn store_url(title: &str) -> String {
    #[expect(clippy::expect_used, reason = "regex")]
    static CLEAN: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r#"(\\[A-Za-z0-9_]{5})|(\\"(\\.|[^"])*")|[^0-9a-zA-Z\s]"#).expect("regex")
    });
    let cleaned = CLEAN
        .replace_all(title, "")
        .replace(' ', "-")
        .to_lowercase();
    let slug = cleaned.split("--definitive").next().unwrap_or_default();
    format!("https://www.epicgames.com/store/product/{slug}")
}

fn is_mobile_only(release_info: &[ReleaseInfo]) -> bool {
    release_info.iter().all(|r| {
        r.platform
            .as_ref()
            .is_some_and(|p| p.iter().all(|x| x == "Android" || x == "iOS"))
    })
}

fn platform_of(name: &str) -> Option<InstallPlatform> {
    match name {
        "Windows" | "Win32" => Some(InstallPlatform::Windows),
        "Mac" => Some(InstallPlatform::Mac),
        _ => None,
    }
}

/// Build a [`GameInfo`] directly from a [`GameRecord`] and the current install
/// state, or `None` for entries Irori hides (Unreal Engine assets, mods, and
/// mobile-only titles).
pub(crate) fn compose_record(
    rec: &GameRecord,
    installed: &InstalledMap,
    owned: &HashSet<&str>,
    assets: &Assets,
) -> Option<GameInfo> {
    let m = &rec.metadata;
    let is_ue_asset = m.namespace == "ue"
        || m.categories
            .iter()
            .any(|c| ["assets", "asset-format", "plugins", "projects"].contains(&c.path.as_str()));
    if is_ue_asset
        || m.categories.iter().any(|c| c.path == "mods")
        || is_mobile_only(&m.release_info)
    {
        return None;
    }

    let attr = |name: &str| m.attr(name).filter(|s| !s.is_empty());
    let third_party = attr("ThirdPartyManagedApp")
        .or_else(|| attr("ThirdPartyManagedProvider"))
        .map(str::to_string);
    // Compared without case, spaces or punctuation: Epic spells the same
    // launcher several ways ("The EA App", "EA app", "Ubisoft Connect").
    let tp_lower = third_party.as_deref().map(|t| {
        t.chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase()
    });

    let image = |kinds: &[&str]| {
        m.key_images
            .iter()
            .find(|i| kinds.contains(&i.kind.as_str()) && !i.url.is_empty())
            .map(|i| i.url.clone())
    };
    let wide = image(&["DieselGameBox", "OfferImageWide"]);
    let tall = image(&["DieselGameBoxTall", "OfferImageTall"]);
    let tall_front = image(&["DieselStoreFrontTall"]);

    // Every release counts: a port added later (Cyberpunk 2077 on Mac) can
    // arrive as a release of its own beside the original Windows one.
    let mut metadata_platforms: Vec<&str> = Vec::new();
    let listed = m
        .release_info
        .iter()
        .chain(
            m.main_game_item
                .iter()
                .flat_map(|main| main.release_info.iter()),
        )
        .filter_map(|r| r.platform.as_deref())
        .flatten();
    for p in listed {
        if !metadata_platforms.contains(&p.as_str()) {
            metadata_platforms.push(p.as_str());
        }
    }

    let mut platforms: Vec<InstallPlatform> = Vec::new();
    if rec.asset_infos.is_empty() {
        for p in metadata_platforms.iter().filter_map(|n| platform_of(n)) {
            if !platforms.contains(&p) {
                platforms.push(p);
            }
        }
    } else {
        for p in rec.asset_infos.keys().filter_map(|n| platform_of(n)) {
            if !platforms.contains(&p) {
                platforms.push(p);
            }
        }
    }

    let mut seen: HashSet<&str> = HashSet::new();
    let dlcs: Vec<DlcInfo> = m
        .dlc_item_list
        .iter()
        .filter_map(|d| {
            let app = d.release_info.first()?.app_id.as_str();
            (!app.is_empty() && seen.insert(app)).then(|| DlcInfo {
                is_installed: installed.contains_key(app),
                owned: owned.contains(app),
                app_name: app.to_string(),
                title: d.title.clone(),
            })
        })
        .collect();

    let title = if m.title.is_empty() {
        rec.app_title.clone()
    } else {
        m.title.clone()
    };
    let url = store_url(&title);
    let info = installed.get(&rec.app_name);
    let on_mac = info.is_some_and(|i| i.platform == "Mac");
    let save_folder = if on_mac {
        attr("CloudSaveFolder_MAC")
    } else {
        attr("CloudSaveFolder")
    }
    .map(str::to_string);
    let is_mac_native = match info {
        Some(i) => i.platform == "Mac",
        None => {
            metadata_platforms.contains(&"Mac")
                || platforms.contains(&InstallPlatform::Mac)
                || assets
                    .get("Mac")
                    .is_some_and(|map| map.contains_key(&rec.app_name))
        }
    };
    let platform = info.map(|i| i.platform_arg()).unwrap_or("Windows");
    let version = assets
        .get(platform)
        .and_then(|map| map.get(&rec.app_name))
        .or_else(|| assets.values().find_map(|map| map.get(&rec.app_name)))
        .cloned();

    Some(
        GameInfo {
            runner: Some(Runner::Legendary),
            app_name: rec.app_name.clone(),
            title,
            developer: m.developer.clone().filter(|d| !d.is_empty()),
            description: Some(m.description.clone()).filter(|d| !d.is_empty()),
            namespace: Some(m.namespace.clone()).filter(|n| !n.is_empty()),
            store_url: Some(url),
            art_cover: tall.clone().or(tall_front).or(wide.clone()),
            art_square: wide.clone().or(tall),
            art_logo: image(&["DieselGameBoxLogo"]),
            art_background: wide,
            installable: !rec.asset_infos.is_empty() || third_party.is_some(),
            can_run_offline: attr("CanRunOffline") == Some("true"),
            folder_name: Some(attr("FolderName").unwrap_or(&rec.app_name).to_string()),
            is_ea_managed: tp_lower
                .as_deref()
                .is_some_and(|t| ["origin", "theeaapp", "eaapp", "eadesktop"].contains(&t)),
            is_ubisoft_managed: tp_lower
                .as_deref()
                .is_some_and(|t| ["ubisoftconnect", "uplay"].contains(&t)),
            third_party_managed_app: third_party,
            platforms,
            dlcs,
            is_dlc: m.main_game_item.is_some(),
            age_ratings: age_ratings(&m.age_gatings),
            cloud_save_enabled: save_folder.is_some(),
            save_folder,
            is_installed: info.is_some(),
            install: info.map(|i| i.to_installed_info()),
            save_path: info
                .and_then(|i| i.save_path.clone())
                .filter(|p| !p.is_empty()),
            is_mac_native,
            is_linux_native: false,
            version,
            ..Default::default()
        }
        .finalize(),
    )
}

#[cfg(test)]
mod tests {
    use irori_epic_api::library::CatalogMetadata;
    use serde_json::Value;

    use super::*;

    fn ratings_of(v: Value) -> Vec<AgeRating> {
        let meta = CatalogMetadata::from_value(serde_json::json!({ "ageGatings": v }));
        age_ratings(&meta.age_gatings)
    }

    #[test]
    fn maps_age_gatings() {
        let gatings = serde_json::json!({
            "ESRB": {"ratingSystem": "ESRB", "gameRating": "TEEN", "ageControl": 13,
                     "descriptor": "Violence, Blood, Mild Language", "title": "TEEN"},
            "PEGI": {"ratingSystem": "PEGI", "gameRating": "PEGI_16", "ageControl": "16"},
            "IARC": {"ratingSystem": "IARC", "gameRating": "12"},
            "broken": "x"
        });
        let ratings = ratings_of(gatings.clone());
        let titles: Vec<String> = ratings.iter().map(AgeRating::title).collect();
        assert_eq!(titles, ["ESRB T", "PEGI 16"]);
        assert_eq!(
            ratings[0].descriptors,
            ["Violence", "Blood", "Mild Language"]
        );
        assert_eq!(ratings[1].age, Some(16));
        assert!(ratings_of(serde_json::json!({})).is_empty());
        assert!(ratings_of(Value::Null).is_empty());
        let list = serde_json::json!([{"ratingSystem": "USK", "ageControl": 12}]);
        assert_eq!(ratings_of(list)[0].title(), "USK 12");
        // A catalog item carries them into its library entry.
        let rec: GameRecord = serde_json::from_value(serde_json::json!({
            "app_name": "Rated", "app_title": "Rated",
            "metadata": {"title": "Rated", "ageGatings": gatings,
                         "releaseInfo": [{"appId": "Rated", "platform": ["Windows"]}]}
        }))
        .unwrap();
        let game = compose_record(
            &rec,
            &InstalledMap::new(),
            &HashSet::new(),
            &Assets::default(),
        )
        .unwrap();
        assert_eq!(game.age_ratings, ratings);
    }

    fn parse_installed(text: &str) -> InstalledMap {
        serde_json::from_str(text).unwrap()
    }

    fn parse_assets(text: &str) -> Assets {
        serde_json::from_str(text).unwrap()
    }

    const META: &str = r#"{
      "app_name": "Sugar",
      "app_title": "Sugar Game",
      "asset_infos": {"Windows": {"app_name":"Sugar","build_version":"1.0","namespace":"ns1"}},
      "base_urls": [],
      "metadata": {
        "namespace": "ns1",
        "title": "Sugar: The Game™",
        "developer": "Dev Co",
        "description": "Sweet",
        "categories": [{"path":"games"},{"path":"applications"}],
        "keyImages": [
          {"type":"Thumbnail","url":"https://img/thumb"},
          {"type":"DieselGameBoxTall","url":"https://img/tall"},
          {"type":"DieselGameBox","url":"https://img/wide"},
          {"type":"DieselGameBoxLogo","url":"https://img/logo"}
        ],
        "customAttributes": {
          "CanRunOffline": {"type":"STRING","value":"true"},
          "CloudSaveFolder": {"type":"STRING","value":"{AppData}/Sugar/Saved"},
          "CloudSaveFolder_MAC": {"type":"STRING","value":"{AppData}/SugarMac"},
          "FolderName": {"type":"STRING","value":"SugarGame"}
        },
        "releaseInfo": [{"appId":"Sugar","id":"r1","platform":["Windows","Mac"]}],
        "dlcItemList": [
          {"title":"Sugar DLC","releaseInfo":[{"appId":"SugarDlc","id":"r2"}]},
          {"title":"No install DLC"}
        ]
      }
    }"#;

    fn record(json: &str) -> GameRecord {
        serde_json::from_str(json).unwrap()
    }

    fn game(json: &str) -> Option<GameInfo> {
        let rec = record(json);
        compose_record(
            &rec,
            &InstalledMap::new(),
            &HashSet::new(),
            &Assets::default(),
        )
    }

    #[test]
    fn maps_metadata_to_game_info() {
        let g = game(META).unwrap();
        assert_eq!(g.title, "Sugar: The Game™");
        assert_eq!(g.art_cover.as_deref(), Some("https://img/tall"));
        assert_eq!(g.art_square.as_deref(), Some("https://img/wide"));
        assert_eq!(g.art_logo.as_deref(), Some("https://img/logo"));
        assert!(g.can_run_offline);
        assert_eq!(g.folder_name.as_deref(), Some("SugarGame"));
        assert_eq!(g.platforms, vec![InstallPlatform::Windows]);
        assert_eq!(g.dlcs.len(), 1);
        assert_eq!(g.dlcs[0].app_name, "SugarDlc");
        assert!(!g.is_dlc);
        assert!(g.installable);
        assert_eq!(
            g.store_url.as_deref(),
            Some("https://www.epicgames.com/store/product/sugar-the-game")
        );
    }

    #[test]
    fn composes_install_state() {
        let rec = record(META);
        let installed = parse_installed(
            r#"{"Sugar":{"install_path":"/g/SugarGame","install_size":1048576,"platform":"Mac",
                          "version":"0.9","save_path":"/saves"},
                "SugarDlc":{"platform":"Mac"}}"#,
        );
        let assets = parse_assets(r#"{"Mac":{"Sugar":"1.1"}}"#);
        let owned: HashSet<&str> = ["Sugar"].into();
        let g = compose_record(&rec, &installed, &owned, &assets).unwrap();
        assert!(g.is_installed);
        assert!(g.is_mac_native);
        assert_eq!(g.save_folder.as_deref(), Some("{AppData}/SugarMac"));
        assert!(g.cloud_save_enabled);
        assert_eq!(g.save_path.as_deref(), Some("/saves"));
        assert_eq!(g.version.as_deref(), Some("1.1"));
        assert_eq!(g.install.as_ref().unwrap().install_size, "1.0 MiB");
        assert!(g.dlcs[0].is_installed);
        assert!(!g.dlcs[0].owned);
        assert_eq!(g.sort_title, "sugar: the game™");

        let not_installed = compose_record(&rec, &InstalledMap::new(), &owned, &assets).unwrap();
        assert!(!not_installed.is_installed);
        assert!(not_installed.is_mac_native);
        assert_eq!(
            not_installed.save_folder.as_deref(),
            Some("{AppData}/Sugar/Saved")
        );
    }

    #[test]
    fn a_mac_port_released_separately_is_native() {
        // The Windows release first, the Mac port added as its own release.
        let json = META.replace(
            r#""releaseInfo": [{"appId":"Sugar","id":"r1","platform":["Windows","Mac"]}]"#,
            r#""releaseInfo": [{"appId":"Sugar","id":"r1","platform":["Windows"]},
                              {"appId":"Sugar","id":"r3","platform":["Mac"]}]"#,
        );
        let rec = record(&json);
        let owned: HashSet<&str> = ["Sugar"].into();
        let g = compose_record(&rec, &InstalledMap::new(), &owned, &Assets::default()).unwrap();
        assert!(g.is_mac_native);
    }

    #[test]
    fn a_mac_asset_alone_makes_it_native() {
        let json = META.replace(r#","Mac"]"#, "]");
        let rec = record(&json);
        let owned: HashSet<&str> = ["Sugar"].into();
        let none = compose_record(&rec, &InstalledMap::new(), &owned, &Assets::default()).unwrap();
        assert!(!none.is_mac_native);
        let assets = parse_assets(r#"{"Mac":{"Sugar":"1.1"}}"#);
        let g = compose_record(&rec, &InstalledMap::new(), &owned, &assets).unwrap();
        assert!(g.is_mac_native);
    }

    #[test]
    fn filters_assets_mods_and_mobile() {
        let ue = r#"{"app_name":"a","metadata":{"namespace":"ue","releaseInfo":[{"appId":"a"}]}}"#;
        assert!(game(ue).is_none());
        let plugin = r#"{"app_name":"a","metadata":{"namespace":"x","categories":[{"path":"plugins"}],"releaseInfo":[{"appId":"a"}]}}"#;
        assert!(game(plugin).is_none());
        let mods = r#"{"app_name":"a","metadata":{"categories":[{"path":"mods"}],"releaseInfo":[{"appId":"a"}]}}"#;
        assert!(game(mods).is_none());
        let mobile = r#"{"app_name":"a","metadata":{"releaseInfo":[{"appId":"a","platform":["Android","iOS"]}]}}"#;
        assert!(game(mobile).is_none());
        let empty = r#"{"app_name":"a","metadata":{"releaseInfo":[]}}"#;
        assert!(game(empty).is_none());
        let pc = r#"{"app_name":"a","metadata":{"releaseInfo":[{"appId":"a","platform":["Android","Windows"]}]}}"#;
        assert!(game(pc).is_some());
    }

    #[test]
    fn third_party_flags_and_dlc() {
        let ea = r#"{"app_name":"ea","metadata":{"title":"EA Game","releaseInfo":[{"appId":"ea"}],
            "customAttributes":{"ThirdPartyManagedApp":{"type":"STRING","value":"The EA App"}},
            "mainGameItem":{"id":"x"}}}"#;
        let g = game(ea).unwrap();
        assert!(g.is_ea_managed);
        assert!(!g.is_ubisoft_managed);
        assert!(g.is_dlc);
        assert!(g.installable);
        let ubi = r#"{"app_name":"u","metadata":{"releaseInfo":[{"appId":"u"}],
            "customAttributes":{"ThirdPartyManagedProvider":{"type":"STRING","value":"UbisoftConnect"}}}}"#;
        assert!(game(ubi).unwrap().is_ubisoft_managed);
        let spaced = r#"{"app_name":"s","metadata":{"releaseInfo":[{"appId":"s"}],
            "customAttributes":{"ThirdPartyManagedApp":{"type":"STRING","value":"Ubisoft Connect"}}}}"#;
        assert!(game(spaced).unwrap().is_ubisoft_managed);
        let ea_app = r#"{"app_name":"e","metadata":{"releaseInfo":[{"appId":"e"}],
            "customAttributes":{"ThirdPartyManagedApp":{"type":"STRING","value":"EA app"}}}}"#;
        assert!(game(ea_app).unwrap().is_ea_managed);
    }

    #[test]
    fn store_urls() {
        assert_eq!(
            store_url("Assassin's Creed® Unity"),
            "https://www.epicgames.com/store/product/assassins-creed-unity"
        );
        assert_eq!(
            store_url("Death Stranding Director's Cut"),
            "https://www.epicgames.com/store/product/death-stranding-directors-cut"
        );
        assert_eq!(
            store_url("Tom Clancy’s Rainbow Six® Siege"),
            "https://www.epicgames.com/store/product/tom-clancys-rainbow-six-siege"
        );
        assert_eq!(
            store_url("Game (Beta)"),
            "https://www.epicgames.com/store/product/game-beta"
        );
    }

    #[test]
    fn compose_record_does_not_duplicate_metadata_into_extra() {
        let json = r#"{"app_name":"dup","metadata":{"title":"Example","description":"Full text","shortDescription":"Short","releaseInfo":[{"appId":"dup"}]}}"#;
        let g = game(json).unwrap();
        assert_eq!(g.description.as_deref(), Some("Full text"));
        assert!(g.store_url.is_some());
        assert!(
            g.extra.is_none(),
            "top-level description/store_url must not be duplicated into GameInfo.extra"
        );
    }
}
