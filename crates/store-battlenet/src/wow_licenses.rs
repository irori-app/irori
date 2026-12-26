// SPDX-License-Identifier: GPL-3.0-or-later
//! World of Warcraft license matching, PTR/live separation, multi-region
//! disambiguation, and `GAME_ACCOUNT` / `REGION` resolution for auto-login.

use std::collections::{HashMap, HashSet};

use irori_battlenet_api::Region;
use irori_battlenet_api::account::{AccountLibrary, GameAccount};
use irori_battlenet_api::compat;
use irori_core::LaunchOption;

/// Internal [`LaunchOption::Basic`] parameter prefix identifying a selected
/// Battle.net game account (e.g. a World of Warcraft license such as `WoW1`
/// or `WoW1@EU`). Stripped before launching so it is never forwarded to the
/// game executable.
pub(crate) const GAME_ACCOUNT_OPTION_PREFIX: &str = "irori-bnet-account:";

/// Extracted World of Warcraft license entry from [`AccountLibrary`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WowLicense {
    pub(crate) account_name: String,
    pub(crate) status: Option<String>,
    pub(crate) region: Option<String>,
}

/// Whether `product_code` belongs to the World of Warcraft product family
/// (`wow`, `wow_classic`, `wow_classic_era`, `wow_anniversary`, `wowt`, or any
/// product whose BGS program code is `"WoW"`).
pub(crate) fn is_wow_product(product_code: &str) -> bool {
    let code = product_code.trim();
    !code.is_empty() && compat::bgs_program_code(code).eq_ignore_ascii_case("WoW")
}

/// Whether `product_code` is a WoW public test / beta realm flavor (`wowt`,
/// `wowxptr`, `wow_classic_ptr`, `wow_classic_era_ptr`, `wow_beta`, etc.).
pub(crate) fn is_wow_test_product(product_code: &str) -> bool {
    let lower = product_code.trim().to_ascii_lowercase();
    if !is_wow_product(&lower) {
        return false;
    }
    matches!(lower.as_str(), "wowt" | "wowxptr" | "wow_ptr" | "wow_ptr_x")
        || lower.ends_with("_ptr")
        || lower.ends_with("_beta")
        || lower.ends_with("ptr")
        || lower.ends_with("beta")
}

fn is_ptr_region(region: Option<&str>) -> bool {
    region.is_some_and(|r| {
        let trimmed = r.trim();
        trimmed.eq_ignore_ascii_case("PTR") || trimmed.eq_ignore_ascii_case("XX")
    })
}

/// Normalize a Battle.net license region string (`"US"`, `"EU"`, `"KR"`,
/// `"TW"`, `"PTR"`, `"XX"`, `"GLOBAL"`) to the `Launch Options\REGION` value
/// expected by Blizzard games (`"PTR"` -> `"XX"`, `"TW"` -> `"KR"`).
pub(crate) fn catalog_region_of(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "US" | "AMERICAS" => Some("US"),
        "EU" | "EUROPE" => Some("EU"),
        "KR" | "KOREA" | "TW" | "TAIWAN" => Some("KR"),
        "PTR" | "XX" => Some("XX"),
        "GLOBAL" => Some("GLOBAL"),
        _ => None,
    }
}

/// Whether `parameters` carries Irori's internal Battle.net game-account marker
/// and must never be forwarded to a game executable.
pub(crate) fn is_game_account_option(parameters: &str) -> bool {
    parameters.trim().starts_with(GAME_ACCOUNT_OPTION_PREFIX)
}

/// Extract `(account_name, optional_region)` from a [`LaunchOption::Basic`]
/// carrying [`GAME_ACCOUNT_OPTION_PREFIX`] (accepting both `"WoW1"` and
/// `"WoW1@EU"`).
pub(crate) fn extract_game_account_selection(
    option: Option<&LaunchOption>,
) -> Option<(String, Option<String>)> {
    let LaunchOption::Basic { parameters, .. } = option? else {
        return None;
    };
    let raw = parameters
        .trim()
        .strip_prefix(GAME_ACCOUNT_OPTION_PREFIX)?
        .trim();
    if raw.is_empty() {
        return None;
    }
    if let Some((name, region)) = raw.rsplit_once('@') {
        let name = name.trim();
        let region = region.trim();
        if !name.is_empty() && !region.is_empty() {
            return Some((name.to_owned(), Some(region.to_owned())));
        }
    }
    Some((raw.to_owned(), None))
}

/// Extract the selected Battle.net game account name (e.g. `"WoW2"`) from a
/// [`LaunchOption::Basic`] carrying [`GAME_ACCOUNT_OPTION_PREFIX`].
#[cfg(test)]
pub(crate) fn extract_game_account_option(option: Option<&LaunchOption>) -> Option<String> {
    extract_game_account_selection(option).map(|(name, _)| name)
}

fn is_active_status(status: Option<&str>) -> bool {
    let Some(raw) = status.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let lower = raw.to_ascii_lowercase();
    !lower.contains("inactive") && lower.contains("active")
}

fn effective_product_code(ga: &GameAccount) -> Option<String> {
    ga.product_code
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
}

fn matches_wow_family(ga: &GameAccount) -> bool {
    ga.program_code
        .as_deref()
        .is_some_and(|p| p.trim().eq_ignore_ascii_case("WoW"))
        || ga.product_code.as_deref().is_some_and(is_wow_product)
}

fn to_wow_license(ga: &GameAccount) -> Option<WowLicense> {
    let account_name = ga
        .account_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_owned();
    let status = ga
        .status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let region = ga
        .region
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    Some(WowLicense {
        account_name,
        status,
        region,
    })
}

/// Extract WoW licenses for `product_code` from `library`.
///
/// Separates PTR/beta products (`wowt`, `*_ptr`, `*_beta`) from live products
/// via `region == "PTR"`, prefers exact `product_code` matches when present,
/// sorts active licenses first, and deduplicates by `(account_name, region)`
/// case-insensitively so dual-region `WoW1` licenses (`US` + `EU`) are both kept.
pub(crate) fn wow_licenses(library: &AccountLibrary, product_code: &str) -> Vec<WowLicense> {
    if !is_wow_product(product_code) {
        return Vec::new();
    }
    let wanted = product_code.trim().to_ascii_lowercase();
    let wants_ptr = is_wow_test_product(&wanted);
    let mut exact = Vec::new();
    let mut family = Vec::new();
    for ga in &library.game_accounts {
        let Some(license) = to_wow_license(ga) else {
            continue;
        };
        if is_ptr_region(license.region.as_deref()) != wants_ptr {
            continue;
        }
        let is_exact = effective_product_code(ga).is_some_and(|code| code == wanted);
        if is_exact {
            exact.push(license);
        } else if matches_wow_family(ga) {
            family.push(license);
        }
    }
    let mut matched = if exact.is_empty() { family } else { exact };
    matched.sort_by_key(|l| !is_active_status(l.status.as_deref()));

    let mut seen = HashSet::new();
    matched.retain(|l| {
        let key = (
            l.account_name.to_ascii_lowercase(),
            l.region
                .as_deref()
                .map(|r| r.trim().to_ascii_uppercase())
                .unwrap_or_default(),
        );
        seen.insert(key)
    });
    matched
}

fn display_status(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.bytes().all(|b| !b.is_ascii_lowercase()) {
        let mut chars = trimmed.chars();
        let first = chars.next()?;
        let mut out = String::with_capacity(trimmed.len());
        out.extend(first.to_uppercase());
        for ch in chars {
            out.extend(ch.to_lowercase());
        }
        Some(out)
    } else {
        Some(trimmed.to_owned())
    }
}

fn format_license_label(license: &WowLicense) -> String {
    let mut details = Vec::new();
    if let Some(status) = license.status.as_deref().and_then(display_status) {
        details.push(status);
    }
    if let Some(region) = license.region.as_deref().filter(|r| !r.is_empty()) {
        details.push(region.to_owned());
    }
    if details.is_empty() {
        license.account_name.clone()
    } else {
        format!("{} ({})", license.account_name, details.join(", "))
    }
}

/// Build selectable [`LaunchOption`] entries for WoW products when the account
/// has two or more distinct WoW licenses for that realm type (live vs PTR).
/// Encodes `@<REGION>` in `parameters` only when two licenses share the same
/// `account_name` across regions.
pub(crate) fn wow_launch_options(
    library: &AccountLibrary,
    product_code: &str,
) -> Vec<LaunchOption> {
    let licenses = wow_licenses(library, product_code);
    if licenses.len() < 2 {
        return Vec::new();
    }
    let mut name_counts: HashMap<String, usize> = HashMap::new();
    for license in &licenses {
        *name_counts
            .entry(license.account_name.to_ascii_lowercase())
            .or_default() += 1;
    }
    licenses
        .into_iter()
        .map(|license| {
            let duplicate_name = name_counts
                .get(&license.account_name.to_ascii_lowercase())
                .is_some_and(|&count| count > 1);
            let parameters = match (duplicate_name, license.region.as_deref()) {
                (true, Some(reg)) if !reg.is_empty() => {
                    format!(
                        "{GAME_ACCOUNT_OPTION_PREFIX}{}@{}",
                        license.account_name, reg
                    )
                }
                _ => format!("{GAME_ACCOUNT_OPTION_PREFIX}{}", license.account_name),
            };
            LaunchOption::Basic {
                name: format_license_label(&license),
                parameters,
            }
        })
        .collect()
}

/// Resolve `(GAME_ACCOUNT, REGION)` for `AutoLoginRequest`:
/// - For WoW products, resolves the chosen (or first active) license and uses
///   that license's catalog region (`"PTR"` -> `"XX"`), falling back to `"XX"`
///   for PTR products and `compat::autologin_region` otherwise.
/// - For non-WoW products, uses `compat::autologin_region`.
pub(crate) fn resolve_account_and_region(
    product_code: &str,
    chosen: Option<&str>,
    chosen_region: Option<&str>,
    library: Option<&AccountLibrary>,
    default_region: Region,
) -> (String, String) {
    if !is_wow_product(product_code) {
        let account = chosen
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_default();
        return (
            account,
            compat::autologin_region(product_code, default_region).to_owned(),
        );
    }

    let licenses = library
        .map(|lib| wow_licenses(lib, product_code))
        .unwrap_or_default();

    let matched = match chosen.map(str::trim).filter(|s| !s.is_empty()) {
        Some(wanted) => licenses
            .iter()
            .find(|l| {
                l.account_name.eq_ignore_ascii_case(wanted)
                    && chosen_region.is_none_or(|reg| {
                        l.region
                            .as_deref()
                            .is_some_and(|r| r.eq_ignore_ascii_case(reg))
                    })
            })
            .or_else(|| {
                licenses
                    .iter()
                    .find(|l| l.account_name.eq_ignore_ascii_case(wanted))
            }),
        None => licenses.first(),
    };

    let account = chosen
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| matched.map(|l| l.account_name.clone()))
        .unwrap_or_default();

    let region = if is_wow_test_product(product_code) {
        "XX".to_owned()
    } else if let Some(reg) = chosen_region.and_then(catalog_region_of) {
        reg.to_owned()
    } else if let Some(reg) = matched
        .and_then(|l| l.region.as_deref())
        .and_then(catalog_region_of)
    {
        reg.to_owned()
    } else {
        compat::autologin_region(product_code, default_region).to_owned()
    };

    (account, region)
}

/// Resolve `GAME_ACCOUNT` for `AutoLoginRequest`: explicit selection from
/// `LaunchRequest::option`, else the first active (or first) WoW license when
/// launching a WoW product, else `""`.
#[cfg(test)]
pub(crate) fn resolve_game_account(
    product_code: &str,
    chosen: Option<&str>,
    library: Option<&AccountLibrary>,
) -> String {
    resolve_account_and_region(product_code, chosen, None, library, Region::Us).0
}
