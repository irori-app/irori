// SPDX-License-Identifier: GPL-3.0-or-later
//! In-memory Battle.net library state and `GameInfo` / `ExtraInfo` composition.
//!
//! Supports optional-account mode cleanly:
//! - When signed out, locally adopted/installed games and public free-to-play
//!   catalog entries are exposed.
//! - When signed in, owned titles from `account.battle.net` (`games-and-subs`
//!   and `classic-games`) merge with locally installed games and public catalog
//!   metadata/artwork.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use irori_battlenet_api::account::{AccountLibrary, ClassicGame, GameAccount};
use irori_battlenet_api::catalog::{Catalog, CatalogArtwork, CatalogGame, CatalogProduct};
use irori_battlenet_api::classic;
use irori_battlenet_api::compat::{self, LoginMode};
use irori_battlenet_api::wow;
use irori_core::{ExtraInfo, GameInfo, InstallPlatform, Runner};

use crate::credentials::AuthRecord;
use crate::records::{AccountCache, CatalogCache, InstalledRecord};

/// Official Battle.net store URL used for game pages and store links.
pub const SHOP_URL: &str = "https://shop.battle.net/";

#[derive(Default)]
pub(crate) struct State {
    pub(crate) auth: Option<AuthRecord>,
    pub(crate) catalog: CatalogCache,
    pub(crate) account: Option<AccountCache>,
    pub(crate) installed: BTreeMap<String, InstalledRecord>,
    pub(crate) games: Vec<Arc<GameInfo>>,
    pub(crate) by_app: HashMap<String, Arc<GameInfo>>,
}

impl State {
    /// Rebuild `games` and `by_app` from cached public catalog, owned account
    /// licenses (if signed in), and locally installed/adopted records.
    pub(crate) fn recompose(&mut self) {
        let mut codes: BTreeSet<String> = BTreeSet::new();
        let mut owned_titles: BTreeMap<String, String> = BTreeMap::new();

        for code in self.installed.keys() {
            if !classic::is_expansion(code) {
                codes.insert(code.clone());
            }
        }

        if let Some(account) = &self.account {
            collect_owned_products(&account.library, &self.catalog.catalog, &mut owned_titles);
            let owns_wow = owned_titles.keys().any(|code| wow::is_wow_product(code));
            for code in owned_titles.keys() {
                codes.insert(code.clone());
            }
            if owns_wow {
                for &variant_code in wow::MAIN_PLAYABLE_PRODUCTS {
                    codes.insert(variant_code.to_owned());
                }
            }
        } else {
            // Optional-account mode: expose public free-to-play catalog games
            // alongside any adopted/installed titles.
            for game in &self.catalog.catalog.games {
                if game.free_to_play
                    && let Some(code) = primary_product_code(game)
                {
                    codes.insert(code);
                }
            }
        }

        let mut games: Vec<Arc<GameInfo>> = Vec::with_capacity(codes.len());
        for code in codes {
            let installed = self.installed.get(&code);
            let fallback_title = owned_titles.get(&code).map(String::as_str);
            let latest_version = self.catalog.versions.get(&code).map(String::as_str);
            let info = build_game_info(
                &code,
                &self.catalog.catalog,
                installed,
                fallback_title,
                latest_version,
            );
            games.push(Arc::new(info));
        }
        games.sort_by(|a, b| a.sort_title.cmp(&b.sort_title));

        self.by_app = games
            .iter()
            .map(|g| (g.app_name.clone(), g.clone()))
            .collect();
        self.games = games;
    }

    /// Resolve a display title for `app_name` from library state, catalog, or compat table.
    pub(crate) fn title_for(&self, app_name: &str) -> String {
        if let Some(game) = self.by_app.get(app_name) {
            return game.title.clone();
        }
        let (cat_product, _, cat_game) = resolve_catalog_context(&self.catalog.catalog, app_name);
        let known_title = compat::lookup(app_name).map(|k| k.title);
        resolve_display_title(app_name, cat_product, cat_game, known_title, None, None)
    }

    /// Whether `app_name` is known to offer a native macOS (`OSX`) build.
    pub(crate) fn has_native_macos(&self, app_name: &str) -> bool {
        let (_, _, cat_game) = resolve_catalog_context(&self.catalog.catalog, app_name);
        if let Some(game) = cat_game {
            return game.supports_macos;
        }
        compat::has_native_macos(app_name) || wow::is_wow_product(app_name)
    }

    /// Whether the signed-in account owns classic product `product` (e.g. `"d2"` or `"d2lod"`).
    pub(crate) fn owns_classic(&self, product: &str) -> bool {
        let Some(target) = classic::find(product) else {
            return false;
        };
        self.account.as_ref().is_some_and(|account| {
            account.library.classic_games.iter().any(|entry| {
                entry
                    .product_code
                    .as_deref()
                    .and_then(classic::find)
                    .or_else(|| classic::named(&entry.name))
                    == Some(target)
            })
        })
    }
}

fn primary_product_code(game: &CatalogGame) -> Option<String> {
    let raw = game
        .default_product
        .as_deref()
        .or_else(|| game.products.first().map(String::as_str))?;
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_ascii_lowercase())
}

fn collect_owned_products(
    library: &AccountLibrary,
    catalog: &Catalog,
    out: &mut BTreeMap<String, String>,
) {
    for ga in &library.game_accounts {
        if let Some((code, title)) = resolve_game_account_product(ga, catalog) {
            out.entry(code).or_insert(title);
        }
    }
    for classic in &library.classic_games {
        if let Some((code, title)) = resolve_classic_product(classic, catalog) {
            out.entry(code).or_insert(title);
        }
    }
}

fn resolve_game_account_product(ga: &GameAccount, catalog: &Catalog) -> Option<(String, String)> {
    let raw_code = ga
        .product_code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .or_else(|| {
            ga.program_code
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(compat::product_for_program_code)
        })
        .or_else(|| {
            ga.name
                .as_deref()
                .and_then(|name| match_catalog_by_name(catalog, name))
        })?;

    let code = canonical_product_code(&raw_code, catalog);
    let title = ga
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| code.clone());
    Some((code, title))
}

fn resolve_classic_product(
    classic_game: &ClassicGame,
    catalog: &Catalog,
) -> Option<(String, String)> {
    if let Some(known) = classic::named(&classic_game.name)
        .or_else(|| classic_game.product_code.as_deref().and_then(classic::find))
    {
        // Classic expansions (e.g. `d2lod`) are offered as options on their base
        // game (`d2`), never as separate standalone library entries.
        if known.needs.is_some() {
            return None;
        }
        return Some((known.product.to_owned(), known.title.to_owned()));
    }
    let raw_code = classic_game
        .product_code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .or_else(|| match_catalog_by_name(catalog, &classic_game.name))?;
    if classic::is_expansion(&raw_code) {
        return None;
    }
    let code = canonical_product_code(&raw_code, catalog);
    let title = if classic_game.name.trim().is_empty() {
        code.clone()
    } else {
        classic_game.name.trim().to_string()
    };
    Some((code, title))
}

fn match_catalog_by_name(catalog: &Catalog, name: &str) -> Option<String> {
    let wanted = name.trim();
    if wanted.is_empty() {
        return None;
    }
    catalog
        .games
        .iter()
        .find(|g| g.name.eq_ignore_ascii_case(wanted))
        .and_then(primary_product_code)
}

fn canonical_product_code(raw: &str, catalog: &Catalog) -> String {
    if let Some(known) = compat::lookup(raw) {
        return known.product_code.to_string();
    }
    if let Some(prod) = catalog.product(raw) {
        return prod.product_code.to_ascii_lowercase();
    }
    if let Some(game) = catalog.find_game(raw)
        && let Some(code) = primary_product_code(game)
    {
        return code;
    }
    raw.to_ascii_lowercase()
}

fn is_non_retail_wow(product_code: &str) -> bool {
    wow::is_wow_product(product_code) && !product_code.trim().eq_ignore_ascii_case("wow")
}

fn resolve_catalog_context<'a>(
    catalog: &'a Catalog,
    product_code: &str,
) -> (
    Option<&'a CatalogProduct>,
    Option<&'a CatalogProduct>,
    Option<&'a CatalogGame>,
) {
    let cat_product = catalog.product(product_code);
    let classic_fallback = (wow::is_classic_family(product_code)
        && !product_code.trim().eq_ignore_ascii_case("wow_classic"))
    .then(|| catalog.product("wow_classic"))
    .flatten();
    let cat_game = catalog.find_game(product_code).or_else(|| {
        wow::is_wow_product(product_code)
            .then(|| catalog.find_game("wow"))
            .flatten()
    });
    (cat_product, classic_fallback, cat_game)
}

fn resolve_display_title(
    product_code: &str,
    cat_product: Option<&CatalogProduct>,
    cat_game: Option<&CatalogGame>,
    known_title: Option<&str>,
    installed: Option<&InstalledRecord>,
    owned_title: Option<&str>,
) -> String {
    if is_non_retail_wow(product_code) {
        let parent_name = cat_game.map(|g| g.name.trim()).unwrap_or_default();
        let is_distinct_wow_title = |candidate: &str| {
            !candidate.is_empty()
                && !candidate.eq_ignore_ascii_case("World of Warcraft")
                && (parent_name.is_empty() || !candidate.eq_ignore_ascii_case(parent_name))
        };
        if let Some(name) = cat_product
            .map(|p| p.name.trim())
            .filter(|s| is_distinct_wow_title(s))
        {
            return name.to_owned();
        }
        if let Some(title) = known_title {
            return title.to_owned();
        }
        if let Some(name) = installed
            .map(|r| r.title.trim())
            .filter(|s| !s.eq_ignore_ascii_case(product_code) && is_distinct_wow_title(s))
        {
            return name.to_owned();
        }
        return wow::title_for(product_code);
    }

    cat_product
        .map(|p| p.name.trim())
        .filter(|s| !s.is_empty())
        .or_else(|| cat_game.map(|g| g.name.trim()).filter(|s| !s.is_empty()))
        .or(known_title)
        .or_else(|| installed.map(|r| r.title.trim()).filter(|s| !s.is_empty()))
        .or_else(|| owned_title.map(str::trim).filter(|s| !s.is_empty()))
        .unwrap_or(product_code)
        .to_string()
}

fn build_game_info(
    product_code: &str,
    catalog: &Catalog,
    installed: Option<&InstalledRecord>,
    owned_title: Option<&str>,
    latest_version: Option<&str>,
) -> GameInfo {
    let (cat_product, classic_fallback, cat_game) = resolve_catalog_context(catalog, product_code);
    let known = compat::lookup(product_code);

    let title = resolve_display_title(
        product_code,
        cat_product,
        cat_game,
        known.map(|k| k.title),
        installed,
        owned_title,
    );

    let artwork = merge_artwork_layers(&[
        cat_product.map(|p| &p.artwork),
        classic_fallback.map(|p| &p.artwork),
        cat_game.map(|g| &g.artwork),
    ]);

    let has_mac = cat_game.map_or_else(
        || known.is_some_and(|k| k.native_macos) || wow::is_wow_product(product_code),
        |g| g.supports_macos,
    );
    let has_win = cat_game.is_none_or(|g| g.supports_windows) || !has_mac;
    let mut platforms = Vec::new();
    if has_win {
        platforms.push(InstallPlatform::Windows);
    }
    if has_mac {
        platforms.push(InstallPlatform::Mac);
    }
    if let Some(rec) = installed
        && !platforms.contains(&rec.platform)
    {
        platforms.push(rec.platform);
    }

    let genres: Vec<String> = cat_game
        .and_then(|g| g.genre.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| vec![s.to_string()])
        .unwrap_or_default();

    let mut tags = Vec::new();
    if let Some(info) = known {
        if !info.linux_compatible {
            tags.push("Ricochet Anti-Cheat".to_string());
        } else if info.login_mode == LoginMode::MandatoryAutoLogin {
            tags.push("Battle.net Auto-Login".to_string());
        }
    }

    GameInfo {
        runner: Some(Runner::BattleNet),
        app_name: product_code.to_string(),
        title,
        publisher: Some("Blizzard Entertainment".to_string()),
        store_url: Some(SHOP_URL.to_string()),
        art_cover: artwork.cover_url,
        art_wide: artwork.banner_url.clone(),
        art_background: artwork.banner_url,
        art_logo: artwork.logo_url,
        art_icon: artwork.icon_url,
        is_installed: installed.is_some(),
        install: installed.map(InstalledRecord::to_installed_info),
        installable: true,
        can_run_offline: classic::find(product_code).is_some(),
        is_linux_native: false,
        is_mac_native: has_mac,
        platforms,
        version: latest_version.map(str::to_string),
        genres,
        tags,
        ..Default::default()
    }
    .finalize()
}

fn merge_artwork_layers(layers: &[Option<&CatalogArtwork>]) -> CatalogArtwork {
    let pick = |f: fn(&CatalogArtwork) -> &Option<String>| {
        layers
            .iter()
            .flatten()
            .find_map(|a| f(a).as_ref().filter(|s| !s.trim().is_empty()))
            .cloned()
    };
    CatalogArtwork {
        icon_url: pick(|a| &a.icon_url),
        cover_url: pick(|a| &a.cover_url),
        banner_url: pick(|a| &a.banner_url),
        logo_url: pick(|a| &a.logo_url),
    }
}

/// Build `ExtraInfo` from cached catalog and compatibility metadata.
pub(crate) fn build_extra_info(state: &State, app_name: &str) -> ExtraInfo {
    let (prod, classic_fallback, game) = resolve_catalog_context(&state.catalog.catalog, app_name);
    let known = compat::lookup(app_name);
    let artwork = merge_artwork_layers(&[
        prod.map(|p| &p.artwork),
        classic_fallback.map(|p| &p.artwork),
        game.map(|g| &g.artwork),
    ]);

    let description = known.map(|k| k.notes.to_string());
    let genres = game
        .and_then(|g| g.genre.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|g| vec![g.to_string()])
        .unwrap_or_default();

    let mut supported_platforms = vec![InstallPlatform::Windows];
    if state.has_native_macos(app_name) {
        supported_platforms.push(InstallPlatform::Mac);
    }

    ExtraInfo {
        description: description.clone(),
        short_description: description,
        store_url: Some(SHOP_URL.to_string()),
        genres,
        publishers: vec!["Blizzard Entertainment".to_string()],
        art_cover: artwork.cover_url,
        art_wide: artwork.banner_url.clone(),
        art_background: artwork.banner_url,
        art_logo: artwork.logo_url,
        art_icon: artwork.icon_url,
        supported_platforms,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surfaces_classic_d2_and_treats_d2lod_as_expansion() {
        let mut state = State {
            account: Some(AccountCache {
                library: AccountLibrary {
                    classic_games: vec![
                        ClassicGame {
                            name: "Diablo®\u{a0}II".to_owned(),
                            product_code: Some("d2".to_owned()),
                        },
                        ClassicGame {
                            name: "Diablo®\u{a0}II: Lord of Destruction®".to_owned(),
                            product_code: Some("d2lod".to_owned()),
                        },
                    ],
                    ..Default::default()
                },
            }),
            ..Default::default()
        };
        state.recompose();

        let ids: Vec<&str> = state.games.iter().map(|g| g.app_name.as_str()).collect();
        assert_eq!(ids, vec!["d2"]);
        assert_eq!(state.by_app["d2"].title, "Diablo II");
        assert!(state.by_app["d2"].can_run_offline);
        assert!(state.owns_classic("d2"));
        assert!(state.owns_classic("d2lod"));
    }

    #[test]
    fn surfaces_installed_classic_d2_when_signed_out() {
        let mut state = State::default();
        state.installed.insert(
            "d2".to_owned(),
            InstalledRecord {
                product_code: "d2".to_owned(),
                uid: "d2".to_owned(),
                title: "Diablo II".to_owned(),
                install_path: "/games/Diablo II".to_owned(),
                platform: InstallPlatform::Windows,
                executable: "Diablo II.exe".to_owned(),
                ..Default::default()
            },
        );
        state.recompose();

        assert!(state.by_app.contains_key("d2"));
        assert!(state.by_app["d2"].is_installed);
        assert!(!state.owns_classic("d2lod"));
    }
}
