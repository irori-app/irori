//! Supported country/currency regions for store deals across all 12 currencies.

use crate::util;

/// A country and currency pair used across Steam, GOG, Epic, GMG and ITAD feeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DealsRegion {
    /// Two-letter ISO 3166-1 alpha-2 country code (`BR`, `US`, `EU`…).
    pub code: &'static str,
    /// Two-letter ISO 3166-1 alpha-2 country code sent to store APIs (Steam, GOG, Epic, ITAD).
    pub store_country: &'static str,
    /// Currency code (`BRL`, `USD`, `EUR`…).
    pub currency_code: &'static str,
    /// GOG/Epic locale string (`pt-BR`, `en-US`, `pl-PL`…).
    pub locale: &'static str,
    /// Compact display label (`Brazil (BRL)`).
    pub label: &'static str,
    /// Two regional quick price-cap filter thresholds in major currency units
    /// (e.g. `[50, 100]` for BRL, `[10, 20]` for USD/EUR/GBP).
    pub price_caps: [u64; 2],
}

const EUROZONE_COUNTRIES: &[&str] = &[
    "AT", "BE", "CY", "DE", "EE", "ES", "FI", "FR", "GR", "HR", "IE", "IT", "LT", "LU", "LV", "MT",
    "NL", "PT", "SI", "SK",
];

pub const DEALS_REGIONS: &[DealsRegion] = &[
    DealsRegion {
        code: "BR",
        store_country: "BR",
        currency_code: "BRL",
        locale: "pt-BR",
        label: "Brazil (BRL)",
        price_caps: [50, 100],
    },
    DealsRegion {
        code: "US",
        store_country: "US",
        currency_code: "USD",
        locale: "en-US",
        label: "United States (USD)",
        price_caps: [10, 20],
    },
    DealsRegion {
        code: "GB",
        store_country: "GB",
        currency_code: "GBP",
        locale: "en-GB",
        label: "United Kingdom (GBP)",
        price_caps: [10, 20],
    },
    DealsRegion {
        code: "EU",
        store_country: "NL",
        currency_code: "EUR",
        locale: "en-US",
        label: "Europe (EUR)",
        price_caps: [10, 20],
    },
    DealsRegion {
        code: "CA",
        store_country: "CA",
        currency_code: "CAD",
        locale: "en-CA",
        label: "Canada (CAD)",
        price_caps: [15, 30],
    },
    DealsRegion {
        code: "AU",
        store_country: "AU",
        currency_code: "AUD",
        locale: "en-AU",
        label: "Australia (AUD)",
        price_caps: [15, 30],
    },
    DealsRegion {
        code: "PL",
        store_country: "PL",
        currency_code: "PLN",
        locale: "pl-PL",
        label: "Poland (PLN)",
        price_caps: [40, 80],
    },
    DealsRegion {
        code: "JP",
        store_country: "JP",
        currency_code: "JPY",
        locale: "ja-JP",
        label: "Japan (JPY)",
        price_caps: [1500, 3000],
    },
    DealsRegion {
        code: "KR",
        store_country: "KR",
        currency_code: "KRW",
        locale: "ko-KR",
        label: "South Korea (KRW)",
        price_caps: [15000, 30000],
    },
    DealsRegion {
        code: "TR",
        store_country: "TR",
        currency_code: "USD",
        locale: "tr-TR",
        label: "Turkey (USD)",
        price_caps: [10, 20],
    },
    DealsRegion {
        code: "SE",
        store_country: "SE",
        currency_code: "SEK",
        locale: "sv-SE",
        label: "Sweden (SEK)",
        price_caps: [100, 200],
    },
    DealsRegion {
        code: "CN",
        store_country: "CN",
        currency_code: "CNY",
        locale: "zh-CN",
        label: "China (CNY)",
        price_caps: [50, 100],
    },
];

/// Find a deals region by explicit region code or Eurozone country code.
pub fn find_region(code: &str) -> Option<&'static DealsRegion> {
    let norm = code.trim();
    if let Some(region) = DEALS_REGIONS
        .iter()
        .find(|r| r.code.eq_ignore_ascii_case(norm))
    {
        return Some(region);
    }
    if EUROZONE_COUNTRIES
        .iter()
        .any(|c| c.eq_ignore_ascii_case(norm))
    {
        return DEALS_REGIONS.iter().find(|r| r.code == "EU");
    }
    None
}

#[expect(clippy::expect_used, reason = "US region exists")]
fn default_region() -> &'static DealsRegion {
    find_region("US").expect("US region exists")
}

/// Extract a 2-letter country code from locale tags like `"pt-BR"` or `"en_GB.UTF-8"`.
fn country_from_locale(locale: &str) -> Option<&str> {
    let base = locale.split(['.', '@']).next()?.trim();
    let (_, region) = base.split_once(['-', '_'])?;
    (region.len() == 2 && region.chars().all(|c| c.is_ascii_alphabetic())).then_some(region)
}

/// Resolve the active deals region from `iroriDealsRegion` (`""`/`"auto"` uses
/// the system locale, falling back to `US`).
pub fn resolve_region(setting: &str, system_locale: Option<&str>) -> &'static DealsRegion {
    let clean = setting.trim();
    if !clean.is_empty()
        && !clean.eq_ignore_ascii_case("auto")
        && let Some(r) = find_region(clean)
    {
        return r;
    }
    if let Some(locale) = system_locale
        && let Some(country) = country_from_locale(locale)
        && let Some(r) = find_region(country)
    {
        return r;
    }
    default_region()
}

/// ProtonDB app report URL for a Steam app ID.
pub fn protondb_app_url(steam_app_id: &str) -> String {
    format!("https://www.protondb.com/app/{}", steam_app_id.trim())
}

/// ProtonDB search URL when a Steam app ID is unavailable.
pub fn protondb_search_url(title: &str) -> String {
    format!(
        "https://www.protondb.com/search?q={}",
        util::encode_component(title.trim())
    )
}
