// SPDX-License-Identifier: GPL-3.0-or-later
//! Catalog JSON assembly, fragment condition evaluation, and unreleased category filtering.

use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

use crate::catalog::{CATALOG_CDN_PATH, Catalog, CatalogArtwork, CatalogGame, CatalogProduct};
use crate::http::{cdn_hash_url, validate_content_hash};
use crate::ribbit::{Region, is_valid_product};

const MAX_FRAGMENTS: usize = 512;

/// Catalog version categories that represent internal/unreleased builds.
const UNRELEASED_CATEGORIES: [&str; 5] = [
    "cat_in_development",
    "cat_vendor",
    "cat_event",
    "cat_professional",
    "cat_tournament",
];

pub(crate) fn collect_fragment_hashes(root: &Value, region: Region) -> Vec<String> {
    let mut hashes = Vec::new();
    for frag in array(root, "fragments") {
        let applies = frag
            .get("requires")
            .is_none_or(|cond| cond.is_null() || condition_holds(cond, region) == Some(true));
        if applies
            && let Some(raw_hash) = string(frag, "hash")
            && let Ok(hash) = validate_content_hash(raw_hash, "fragment hash")
            && !hashes.contains(&hash)
            && hashes.len() < MAX_FRAGMENTS
        {
            hashes.push(hash);
        }
    }
    hashes
}

fn condition_holds(cond: &Value, region: Region) -> Option<bool> {
    if let Some(b) = cond.as_bool() {
        return Some(b);
    }
    let check_any = |key: &str, wanted: bool| {
        let mut saw_none = false;
        for part in array(cond, key) {
            match condition_holds(part, region) {
                Some(v) if v == wanted => return Some(true),
                None => saw_none = true,
                _ => {}
            }
        }
        if saw_none { None } else { Some(false) }
    };
    if cond.get("all_of").is_some() {
        return check_any("all_of", false).map(|failed| !failed);
    }
    if cond.get("any_of").is_some() {
        return check_any("any_of", true);
    }
    if cond.get("none_of").is_some() {
        return check_any("none_of", true).map(|found| !found);
    }
    if let Some(inner) = cond.get("not") {
        return condition_holds(inner, region).map(|v| !v);
    }
    match string(cond, "type")? {
        "platform" => {
            let plat = string(cond, "platform")?;
            let is_desktop = matches!(plat, "win" | "mac" | "osx");
            let ver_ok = string(cond, "version").is_none_or(|v| v == "10.0");
            Some(is_desktop && ver_ok)
        }
        "login_region" => {
            let code = region.catalog_login_region();
            if let Some(inc) = cond.get("include") {
                Some(value_contains(inc, code))
            } else {
                let exc = cond.get("exclude")?;
                Some(!value_contains(exc, code))
            }
        }
        "client_version" => match string(cond, "op")? {
            "greater" | "greater_equal" => Some(true),
            "less" | "less_equal" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// Assemble a [`Catalog`] from a parsed root document and fragment documents.
pub fn assemble_catalog(
    root: &Value,
    fragments: &[Value],
    region: Region,
    locale: &str,
    cdn_base: &str,
) -> Catalog {
    let mut resolver = CatalogResolver::new(cdn_base);
    let mut uid_to_code: HashMap<String, String> = HashMap::new();
    let mut bases: Vec<(String, Value)> = Vec::new();

    for doc in std::iter::once(root).chain(fragments.iter()) {
        resolver.ingest(doc, locale);
        for (uid, install) in object_entries(doc, "installs") {
            if let Some(code) = string(install, "tact_product")
                && is_valid_product(code)
            {
                uid_to_code
                    .entry(uid.to_ascii_lowercase())
                    .or_insert_with(|| code.to_owned());
            }
        }
        for prod in array(doc, "products") {
            if let (Some(id), Some(base)) = (string(prod, "id"), prod.get("base")) {
                match bases.iter_mut().find(|(known, _)| known == id) {
                    Some((_, existing)) => merge_json(existing, base),
                    None => bases.push((id.to_owned(), base.clone())),
                }
            }
        }
    }

    let mut products: BTreeMap<String, CatalogProduct> = BTreeMap::new();
    let mut ordered_games: Vec<(i64, CatalogGame)> = Vec::new();

    for (id, base) in &bases {
        if let Some((order, game)) =
            assemble_game(id, base, &resolver, &uid_to_code, region, &mut products)
        {
            ordered_games.push((order, game));
        }
    }

    ordered_games.sort_by(|(a_ord, a), (b_ord, b)| (a_ord, &a.id).cmp(&(b_ord, &b.id)));
    Catalog {
        games: ordered_games.into_iter().map(|(_, g)| g).collect(),
        products,
    }
}

fn assemble_game(
    id: &str,
    base: &Value,
    resolver: &CatalogResolver,
    uid_to_code: &HashMap<String, String>,
    region: Region,
    products: &mut BTreeMap<String, CatalogProduct>,
) -> Option<(i64, CatalogGame)> {
    if !is_offered(&[base], region) {
        return None;
    }
    let name = resolver.text(base, "name")?;
    let default_type = string(base, "default_product_type").unwrap_or("retail");
    let default_overrides = base.get("types").and_then(|t| t.get(default_type));
    if let Some(ov) = default_overrides
        && !is_offered(&[ov, base], region)
    {
        return None;
    }

    let mut released_codes: Vec<String> = Vec::new();
    let mut default_product: Option<String> = None;
    let mut default_uid = string(base, "uid").unwrap_or(id).to_ascii_lowercase();

    for (type_id, overrides) in object_entries(base, "types") {
        if is_deprecated(overrides) || resolver.is_unreleased_type(type_id) {
            continue;
        }
        if !is_offered(&[overrides, base], region) {
            continue;
        }
        let Some(uid) = resolve_type_uid(base, type_id, overrides) else {
            continue;
        };
        let Some(code) = uid_to_code.get(&uid) else {
            continue;
        };
        if type_id == default_type {
            default_product = Some(code.clone());
            default_uid = uid.clone();
        }
        if !released_codes.contains(code) {
            released_codes.push(code.clone());
        }
        let prod_name = resolver
            .text(overrides, "name")
            .unwrap_or_else(|| name.clone());
        let prod_art = CatalogArtwork {
            icon_url: resolver
                .file_url(overrides, "icon_svg")
                .or_else(|| resolver.file_url(base, "icon_svg")),
            cover_url: resolver
                .file_url(overrides, "key_art")
                .or_else(|| resolver.file_url(base, "key_art")),
            banner_url: resolver
                .file_url(overrides, "background")
                .or_else(|| resolver.file_url(base, "background"))
                .or_else(|| resolver.file_url(base, "install_background")),
            logo_url: resolver
                .file_url(overrides, "logo")
                .or_else(|| resolver.file_url(base, "logo")),
        };
        products
            .entry(code.clone())
            .or_insert_with(|| CatalogProduct {
                product_code: code.clone(),
                uid,
                game_id: id.to_owned(),
                name: prod_name,
                artwork: prod_art,
            });
    }

    if released_codes.is_empty() {
        return None;
    }
    if let Some(def) = &default_product
        && let Some(pos) = released_codes.iter().position(|c| c == def)
        && pos > 0
    {
        let first = released_codes.remove(pos);
        released_codes.insert(0, first);
    } else if default_product.is_none() {
        default_product = released_codes.first().cloned();
    }

    let order = base
        .get("tab_order")
        .and_then(Value::as_i64)
        .unwrap_or(i64::MAX);
    let platforms = base.get("supported_platforms");
    let supports_macos = platforms.is_none()
        || platforms.is_some_and(|p| value_contains(p, "mac") || value_contains(p, "osx"));
    let supports_windows = platforms.is_none()
        || platforms.is_some_and(|p| value_contains(p, "win") || value_contains(p, "windows"));
    let free_to_play = base.get("misc_flags").is_some_and(|flags| {
        value_contains(flags, "play_for_free") || value_contains(flags, "try_for_free")
    });

    let artwork = CatalogArtwork {
        icon_url: resolver.file_url(base, "icon_svg"),
        cover_url: resolver.file_url(base, "key_art"),
        banner_url: resolver
            .file_url(base, "background")
            .or_else(|| resolver.file_url(base, "install_background"))
            .or_else(|| resolver.file_url(base, "key_art")),
        logo_url: resolver.file_url(base, "logo"),
    };

    Some((
        order,
        CatalogGame {
            id: id.to_owned(),
            uid: default_uid,
            name,
            genre: resolver.text(base, "genre"),
            default_product,
            products: released_codes,
            artwork,
            free_to_play,
            supports_macos,
            supports_windows,
        },
    ))
}

struct CatalogResolver {
    cdn_base: String,
    files: HashMap<String, String>,
    strings: HashMap<String, String>,
    unreleased_types: HashMap<String, String>,
}

impl CatalogResolver {
    fn new(cdn_base: &str) -> Self {
        Self {
            cdn_base: cdn_base.trim_end_matches('/').to_owned(),
            files: HashMap::new(),
            strings: HashMap::new(),
            unreleased_types: HashMap::new(),
        }
    }

    fn ingest(&mut self, doc: &Value, locale: &str) {
        let data_prefix = format!("{CATALOG_CDN_PATH}/data");
        for (key, file) in localized_entries(doc, "files", locale) {
            if let Some(raw_hash) = string(file, "hash")
                && let Ok(url) = cdn_hash_url(&self.cdn_base, &data_prefix, raw_hash)
            {
                self.files.insert(key.to_owned(), url);
            }
        }
        for (key, val) in localized_entries(doc, "strings", locale) {
            if let Some(raw) = val.as_str() {
                let trimmed = raw.trim();
                if !trimmed.is_empty() {
                    self.strings.insert(key.to_owned(), trimmed.to_owned());
                }
            }
        }
        if let Some(types) = doc.get("types") {
            for def in array(types, "definitions") {
                if let (Some(id), Some(cat)) = (string(def, "id"), string(def, "category"))
                    && UNRELEASED_CATEGORIES.contains(&cat)
                {
                    self.unreleased_types.insert(id.to_owned(), cat.to_owned());
                }
            }
        }
    }

    fn is_unreleased_type(&self, type_id: &str) -> bool {
        self.unreleased_types.contains_key(type_id)
    }

    fn text(&self, obj: &Value, key: &str) -> Option<String> {
        let reference = string(obj, key)?;
        self.strings.get(reference).cloned()
    }

    fn file_url(&self, obj: &Value, key: &str) -> Option<String> {
        let reference = string(obj, key)?;
        self.files.get(reference).cloned()
    }
}

fn resolve_type_uid(base: &Value, type_id: &str, overrides: &Value) -> Option<String> {
    if let Some(uid) = string(overrides, "uid") {
        return Some(uid.to_ascii_lowercase());
    }
    let default_type = string(base, "default_product_type").unwrap_or("retail");
    let main = base
        .get("types")
        .and_then(|t| t.get(default_type))
        .and_then(|v| string(v, "uid"))
        .or_else(|| string(base, "uid"))?
        .to_ascii_lowercase();
    if type_id == default_type {
        Some(main)
    } else {
        Some(format!("{main}_{type_id}"))
    }
}

fn is_deprecated(overrides: &Value) -> bool {
    overrides.get("deprecated").and_then(Value::as_bool) == Some(true)
}

fn is_offered(layers: &[&Value], region: Region) -> bool {
    let region_code = region.catalog_login_region();
    let regions = layers.iter().find_map(|l| l.get("supported_regions"));
    if regions
        .is_some_and(|list| !value_contains(list, region_code) && !value_contains(list, "GLOBAL"))
    {
        return false;
    }
    let country = match region {
        Region::Kr => Some("KOR"),
        Region::Tw => Some("TWN"),
        Region::Us | Region::Eu => None,
    };
    let flags: Vec<&Value> = layers
        .iter()
        .filter_map(|l| l.get("region_permission_flags"))
        .collect();
    let lookup_override = |kind: &str, code: &str| {
        flags
            .iter()
            .flat_map(|f| array(f, "overrides"))
            .filter(|entry| string(entry, "override_type") == Some(kind))
            .find_map(|entry| string(entry, code))
    };
    let perm = country
        .and_then(|c| lookup_override("country", c))
        .or_else(|| lookup_override("region", region_code))
        .or_else(|| flags.iter().find_map(|f| string(f, "default")));
    matches!(
        perm,
        None | Some("unrestricted" | "requires_account_visible")
    )
}

fn merge_json(target: &mut Value, patch: &Value) {
    match (target, patch) {
        (Value::Object(dst), Value::Object(src)) => {
            for (k, v) in src {
                match dst.get_mut(k) {
                    Some(existing) => merge_json(existing, v),
                    None => {
                        dst.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (dst, src) => *dst = src.clone(),
    }
}

fn localized_entries<'a>(
    doc: &'a Value,
    section: &str,
    locale: &str,
) -> impl Iterator<Item = (&'a str, &'a Value)> + use<'a> {
    let tables = doc.get(section).unwrap_or(&Value::Null);
    object_entries(tables, "default").chain(object_entries(tables, locale))
}

fn string<'a>(obj: &'a Value, key: &str) -> Option<&'a str> {
    obj.get(key)?.as_str().filter(|s| !s.is_empty())
}

fn array<'a>(obj: &'a Value, key: &str) -> &'a [Value] {
    obj.get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn object_entries<'a>(
    obj: &'a Value,
    key: &str,
) -> impl Iterator<Item = (&'a str, &'a Value)> + use<'a> {
    obj.get(key)
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .map(|(k, v)| (k.as_str(), v))
}

fn value_contains(list: &Value, needle: &str) -> bool {
    match list {
        Value::Array(items) => items.iter().any(|item| item == needle),
        _ => list == needle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn assembles_released_games_and_filters_unreleased_categories() {
        let icon_hash = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let cover_hash = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let banner_hash = "cccccccccccccccccccccccccccccccc";
        let root = json!({
            "types": {
                "definitions": [
                    { "id": "retail", "category": "cat_live" },
                    { "id": "vendor_demo", "category": "cat_vendor" },
                    { "id": "internal_dev", "category": "cat_in_development" }
                ]
            },
            "installs": {
                "wow": { "tact_product": "wow" },
                "wow_vendor_demo": { "tact_product": "wowv" },
                "secret_internal_dev": { "tact_product": "secdev" }
            },
            "strings": {
                "default": {
                    "wow#NAME": "World of Warcraft",
                    "wow#GENRE": "MMORPG",
                    "sec#NAME": "Secret Project"
                }
            },
            "files": {
                "default": {
                    "wow#ICON": { "hash": icon_hash, "name": "wow.svg" },
                    "wow#COVER": { "hash": cover_hash, "name": "wow-cover.png" },
                    "wow#BANNER": { "hash": banner_hash, "name": "wow-bg.jpg" }
                }
            },
            "products": [
                {
                    "id": "WoW",
                    "base": {
                        "uid": "wow",
                        "tab_order": 1,
                        "name": "wow#NAME",
                        "genre": "wow#GENRE",
                        "icon_svg": "wow#ICON",
                        "key_art": "wow#COVER",
                        "background": "wow#BANNER",
                        "supported_platforms": ["win", "mac"],
                        "types": {
                            "retail": {},
                            "vendor_demo": {}
                        }
                    }
                },
                {
                    "id": "Secret",
                    "base": {
                        "uid": "secret",
                        "tab_order": 2,
                        "name": "sec#NAME",
                        "types": {
                            "internal_dev": {}
                        }
                    }
                }
            ]
        });

        let catalog = assemble_catalog(&root, &[], Region::Us, "enUS", "https://cdn.example");
        assert_eq!(catalog.games.len(), 1);
        let wow = &catalog.games[0];
        assert_eq!(wow.id, "WoW");
        assert_eq!(wow.uid, "wow");
        assert_eq!(wow.name, "World of Warcraft");
        assert_eq!(wow.products, ["wow"]);
        assert!(wow.supports_macos && wow.supports_windows);
        assert_eq!(
            wow.artwork.icon_url.as_deref(),
            Some("https://cdn.example/tpr/catalogs/data/aa/aa/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        );
        assert_eq!(
            wow.artwork.cover_url.as_deref(),
            Some("https://cdn.example/tpr/catalogs/data/bb/bb/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );
        assert_eq!(
            wow.artwork.banner_url.as_deref(),
            Some("https://cdn.example/tpr/catalogs/data/cc/cc/cccccccccccccccccccccccccccccccc")
        );
        assert!(catalog.product("wowv").is_none());
        assert!(catalog.product("secdev").is_none());
    }
}
