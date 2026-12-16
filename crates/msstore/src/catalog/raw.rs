//! Lenient typed deserializers for Microsoft Store DisplayCatalog responses.
//!
//! Deserializes directly from JSON bytes into compact structs so serde skips
//! unused fields without building intermediate `serde_json::Value` trees, while
//! dropping malformed or wrong-typed fields identically to the legacy parser.

use std::collections::BTreeSet;
use std::fmt;
use std::marker::PhantomData;

use serde::Deserialize;
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

use super::{
    AgeRating, Amount, BundledSku, Image, Package, Price, Product, Relation, Sku, clean, image_url,
};

const MAX_JS_SAFE_INT: u64 = 9_007_199_254_740_991;

/// Leniently deserializes `T` from a JSON object, returning `T::default()` if
/// the JSON token is `null` or any non-object type.
#[derive(Default)]
pub(super) struct LenientObj<T>(pub(super) T);

impl<'de, T> Deserialize<'de> for LenientObj<T>
where
    T: Default + Deserialize<'de>,
{
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ObjVisitor<T>(PhantomData<T>);
        impl<'de, T: Default + Deserialize<'de>> Visitor<'de> for ObjVisitor<T> {
            type Value = LenientObj<T>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any JSON value")
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                T::deserialize(de::value::MapAccessDeserializer::new(map)).map(LenientObj)
            }
            fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
                Ok(LenientObj(T::default()))
            }
            fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
                Ok(LenientObj(T::default()))
            }
            fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
                Ok(LenientObj(T::default()))
            }
            fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
                Ok(LenientObj(T::default()))
            }
            fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
                Ok(LenientObj(T::default()))
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(LenientObj(T::default()))
            }
            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(LenientObj(T::default()))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(LenientObj(T::default()))
            }
        }
        deserializer.deserialize_any(ObjVisitor(PhantomData))
    }
}

struct OptStrVisitor;
impl<'de> Visitor<'de> for OptStrVisitor {
    type Value = Option<String>;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("any JSON value")
    }
    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
        Ok(Some(v.to_owned()))
    }
    fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
        Ok(Some(v))
    }
    fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_none<E>(self) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(None)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(None)
    }
}

fn opt_str<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    d.deserialize_any(OptStrVisitor)
}

#[derive(Default)]
struct LenientStr(Option<String>);

impl<'de> Deserialize<'de> for LenientStr {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        opt_str(d).map(Self)
    }
}

fn opt_bool<'de, D: Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    struct V;
    impl<'de> Visitor<'de> for V {
        type Value = Option<bool>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("any JSON value")
        }
        fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> {
            Ok(Some(v))
        }
        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(None)
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(None)
        }
    }
    d.deserialize_any(V)
}

fn opt_u64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    struct V;
    impl<'de> Visitor<'de> for V {
        type Value = Option<u64>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("any JSON value")
        }
        fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
            Ok(Some(v))
        }
        fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
            Ok(u64::try_from(v).ok())
        }
        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(None)
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(None)
        }
    }
    d.deserialize_any(V)
}

fn lenient_amount<'de, D: Deserializer<'de>>(d: D) -> Result<Amount, D::Error> {
    struct V;
    impl<'de> Visitor<'de> for V {
        type Value = Amount;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("any JSON value")
        }
        fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
            Ok(Amount::Value(v as f64))
        }
        fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
            Ok(if v >= 0 {
                Amount::Value(v as f64)
            } else {
                Amount::Malformed
            })
        }
        fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
            Ok(if v.is_finite() && v >= 0.0 {
                Amount::Value(v)
            } else {
                Amount::Malformed
            })
        }
        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(Amount::Malformed)
        }
        fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
            Ok(Amount::Malformed)
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(Amount::Malformed)
        }
        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(Amount::Malformed)
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(Amount::Malformed)
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(Amount::Malformed)
        }
    }
    d.deserialize_any(V)
}

fn opt_vec<'de, D, T>(d: D) -> Result<Option<Vec<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct V<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for V<T> {
        type Value = Option<Vec<T>>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("any JSON value")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some(item) = seq.next_element::<T>()? {
                out.push(item);
            }
            Ok(Some(out))
        }
        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(None)
        }
    }
    d.deserialize_any(V(PhantomData))
}

fn lenient_vec<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    opt_vec(d).map(Option::unwrap_or_default)
}

fn first_lenient_obj<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    struct V<T>(PhantomData<T>);
    impl<'de, T: Default + Deserialize<'de>> Visitor<'de> for V<T> {
        type Value = Option<T>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("any JSON value")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let first = seq.next_element::<LenientObj<T>>()?.map(|o| o.0);
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(first)
        }
        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(None)
        }
    }
    d.deserialize_any(V(PhantomData))
}

fn clean_opt(raw: Option<String>, max: usize) -> Option<String> {
    raw.map(|s| clean(&s, max)).filter(|s| !s.is_empty())
}

fn clean_or_empty(raw: Option<String>, max: usize) -> String {
    raw.map(|s| clean(&s, max)).unwrap_or_default()
}

fn bounded_size(n: Option<u64>) -> Option<u64> {
    n.filter(|&v| v > 0 && v <= MAX_JS_SAFE_INT)
}

#[derive(Deserialize)]
pub(super) struct RawCatalogResponse {
    #[serde(default, rename = "Products", deserialize_with = "opt_vec")]
    pub(super) products: Option<Vec<LenientObj<RawProduct>>>,
}

#[derive(Deserialize)]
pub(super) struct RawSingleProductResponse {
    #[serde(default, rename = "Product")]
    pub(super) product: Option<LenientObj<RawProduct>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct RawProduct {
    #[serde(rename = "ProductId", deserialize_with = "opt_str")]
    product_id: Option<String>,
    #[serde(rename = "ProductType", deserialize_with = "opt_str")]
    product_type: Option<String>,
    #[serde(rename = "LocalizedProperties", deserialize_with = "first_lenient_obj")]
    localized: Option<RawLocalized>,
    #[serde(rename = "Properties")]
    properties: LenientObj<RawProductProps>,
    #[serde(rename = "MarketProperties", deserialize_with = "lenient_vec")]
    market_properties: Vec<LenientObj<RawMarketProps>>,
    #[serde(rename = "AlternateIds", deserialize_with = "opt_vec")]
    alternate_ids: Option<Vec<LenientObj<RawAlternateId>>>,
    #[serde(rename = "DisplaySkuAvailabilities", deserialize_with = "lenient_vec")]
    display_sku_availabilities: Vec<LenientObj<RawSkuAvailability>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawLocalized {
    #[serde(rename = "ProductTitle", deserialize_with = "opt_str")]
    product_title: Option<String>,
    #[serde(rename = "ProductDescription", deserialize_with = "opt_str")]
    product_description: Option<String>,
    #[serde(rename = "PublisherName", deserialize_with = "opt_str")]
    publisher_name: Option<String>,
    #[serde(rename = "DeveloperName", deserialize_with = "opt_str")]
    developer_name: Option<String>,
    #[serde(rename = "Images", deserialize_with = "lenient_vec")]
    images: Vec<LenientObj<RawImage>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawImage {
    #[serde(rename = "Uri", deserialize_with = "opt_str")]
    uri: Option<String>,
    #[serde(rename = "ImagePurpose", deserialize_with = "opt_str")]
    image_purpose: Option<String>,
    #[serde(rename = "Width", deserialize_with = "opt_u64")]
    width: Option<u64>,
    #[serde(rename = "Height", deserialize_with = "opt_u64")]
    height: Option<u64>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawProductProps {
    #[serde(rename = "Categories", deserialize_with = "lenient_vec")]
    categories: Vec<LenientStr>,
    #[serde(rename = "Category", deserialize_with = "opt_str")]
    category: Option<String>,
    #[serde(rename = "ProductGroupId", deserialize_with = "opt_str")]
    product_group_id: Option<String>,
    #[serde(rename = "IsDemo", deserialize_with = "opt_bool")]
    is_demo: Option<bool>,
    #[serde(rename = "IsTrial", deserialize_with = "opt_bool")]
    is_trial: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawMarketProps {
    #[serde(rename = "OriginalReleaseDate", deserialize_with = "opt_str")]
    original_release_date: Option<String>,
    #[serde(rename = "ContentRatings", deserialize_with = "lenient_vec")]
    content_ratings: Vec<LenientObj<RawContentRating>>,
    #[serde(rename = "RelatedProducts", deserialize_with = "lenient_vec")]
    related_products: Vec<LenientObj<RawRelation>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawContentRating {
    #[serde(rename = "RatingSystem", deserialize_with = "opt_str")]
    rating_system: Option<String>,
    #[serde(rename = "RatingId", deserialize_with = "opt_str")]
    rating_id: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawRelation {
    #[serde(rename = "RelatedProductId", deserialize_with = "opt_str")]
    related_product_id: Option<String>,
    #[serde(rename = "RelationshipType", deserialize_with = "opt_str")]
    relationship_type: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct RawAlternateId {
    #[serde(rename = "IdType", deserialize_with = "opt_str")]
    id_type: Option<String>,
    #[serde(rename = "Value", deserialize_with = "opt_str")]
    value: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawSkuAvailability {
    #[serde(rename = "Sku")]
    sku: LenientObj<RawSku>,
    #[serde(rename = "Availabilities", deserialize_with = "lenient_vec")]
    availabilities: Vec<LenientObj<RawAvailability>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawSku {
    #[serde(rename = "SkuId", deserialize_with = "opt_str")]
    sku_id: Option<String>,
    #[serde(rename = "SkuType", deserialize_with = "opt_str")]
    sku_type: Option<String>,
    #[serde(rename = "Properties")]
    properties: LenientObj<RawSkuProps>,
}

#[derive(Default)]
enum OptPackages {
    #[default]
    Absent,
    Present(Vec<LenientObj<RawPackage>>),
}

impl<'de> Deserialize<'de> for OptPackages {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        lenient_vec(d).map(Self::Present)
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawSkuProps {
    #[serde(rename = "IsTrial", deserialize_with = "opt_bool")]
    is_trial: Option<bool>,
    #[serde(rename = "IsPreOrder", deserialize_with = "opt_bool")]
    is_pre_order: Option<bool>,
    #[serde(rename = "IsDemo", deserialize_with = "opt_bool")]
    is_demo: Option<bool>,
    #[serde(rename = "Packages")]
    packages: OptPackages,
    #[serde(rename = "BundledSkus", deserialize_with = "lenient_vec")]
    bundled_skus: Vec<LenientObj<RawBundledSku>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawPackage {
    #[serde(rename = "ContentId", deserialize_with = "opt_str")]
    content_id: Option<String>,
    #[serde(rename = "PackageFormat", deserialize_with = "opt_str")]
    package_format: Option<String>,
    #[serde(rename = "PlatformDependencies", deserialize_with = "lenient_vec")]
    platform_dependencies: Vec<LenientObj<RawPlatform>>,
    #[serde(rename = "Architectures", deserialize_with = "lenient_vec")]
    architectures: Vec<LenientStr>,
    #[serde(rename = "PackageFamilyName", deserialize_with = "opt_str")]
    package_family_name: Option<String>,
    #[serde(rename = "MainPackageFamilyNameForDlc", deserialize_with = "opt_str")]
    main_package_family_name_for_dlc: Option<String>,
    #[serde(rename = "MaxDownloadSizeInBytes", deserialize_with = "opt_u64")]
    max_download_size_in_bytes: Option<u64>,
    #[serde(rename = "MaxInstallSizeInBytes", deserialize_with = "opt_u64")]
    max_install_size_in_bytes: Option<u64>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawPlatform {
    #[serde(rename = "PlatformName", deserialize_with = "opt_str")]
    platform_name: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawBundledSku {
    #[serde(rename = "BigId", deserialize_with = "opt_str")]
    big_id: Option<String>,
    #[serde(rename = "IsPrimary", deserialize_with = "opt_bool")]
    is_primary: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawAvailability {
    #[serde(rename = "OrderManagementData")]
    order_management_data: LenientObj<RawOrderData>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawOrderData {
    #[serde(rename = "Price")]
    price: LenientObj<RawPrice>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawPrice {
    #[serde(rename = "MSRP", deserialize_with = "lenient_amount")]
    msrp: Amount,
    #[serde(rename = "ListPrice", deserialize_with = "lenient_amount")]
    list_price: Amount,
    #[serde(rename = "BasePrice", deserialize_with = "lenient_amount")]
    base_price: Amount,
}

pub(super) fn xbox_title_id_from_raw(
    rows: Option<&[LenientObj<RawAlternateId>]>,
) -> Option<String> {
    let rows = rows?;
    if rows.len() > 100 {
        return None;
    }
    let mut titles = BTreeSet::new();
    for row in rows {
        if row.0.id_type.as_deref() != Some("XboxTitleId") {
            continue;
        }
        let text = row.0.value.as_deref()?;
        if text.is_empty() || text.len() > 10 || !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let id: u64 = text.parse().ok()?;
        if id == 0 || id > u64::from(u32::MAX) {
            return None;
        }
        titles.insert(id);
    }
    (titles.len() == 1)
        .then(|| titles.first().map(u64::to_string))
        .flatten()
}

impl RawProduct {
    pub(super) fn into_product(self) -> Option<Product> {
        let product_id = self.product_id?.trim().to_ascii_uppercase();
        if product_id.is_empty() || product_id.len() > 64 {
            return None;
        }
        let localized = self.localized.unwrap_or_default();
        let properties = self.properties.0;
        let images = localized
            .images
            .into_iter()
            .take(200)
            .filter_map(|raw| {
                let uri = raw.0.uri?;
                Some(Image {
                    purpose: clean_or_empty(raw.0.image_purpose, 64),
                    url: image_url(&uri)?,
                    width: raw.0.width.and_then(|n| u32::try_from(n).ok()),
                    height: raw.0.height.and_then(|n| u32::try_from(n).ok()),
                })
            })
            .collect();
        let mut markets = self.market_properties.into_iter();
        let first_market = markets.next().map(|m| m.0);
        let release_date = first_market
            .as_ref()
            .and_then(|m| clean_opt(m.original_release_date.clone(), 64));
        let age_ratings = first_market
            .as_ref()
            .map(|m| {
                m.content_ratings
                    .iter()
                    .take(32)
                    .filter_map(|r| {
                        let system = clean_or_empty(r.0.rating_system.clone(), 32);
                        let rating = clean_or_empty(r.0.rating_id.clone(), 64);
                        (!system.is_empty() && !rating.is_empty())
                            .then_some(AgeRating { system, rating })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let related = first_market
            .into_iter()
            .chain(markets.map(|m| m.0))
            .flat_map(|m| m.related_products)
            .take(512)
            .map(|r| Relation {
                product_id: clean_or_empty(r.0.related_product_id, 64).to_ascii_uppercase(),
                kind: clean_or_empty(r.0.relationship_type, 64),
            })
            .collect();
        let categories: Vec<String> = properties
            .categories
            .into_iter()
            .filter_map(|c| c.0)
            .map(|c| clean(&c, 80))
            .filter(|c| !c.is_empty())
            .take(12)
            .collect();
        let categories = if categories.is_empty() {
            clean_opt(properties.category, 80).into_iter().collect()
        } else {
            categories
        };
        let skus = self
            .display_sku_availabilities
            .into_iter()
            .take(128)
            .map(|avail| {
                let sku = avail.0.sku.0;
                let props = sku.properties.0;
                let (packages_declared, raw_packages) = match props.packages {
                    OptPackages::Present(list) => (true, list),
                    OptPackages::Absent => (false, Vec::new()),
                };
                Sku {
                    sku_id: clean_or_empty(sku.sku_id, 32),
                    sku_type: clean_opt(sku.sku_type, 32).map(|k| k.to_ascii_lowercase()),
                    is_trial: props.is_trial,
                    is_pre_order: props.is_pre_order,
                    is_demo: props.is_demo,
                    packages_declared,
                    packages: raw_packages
                        .into_iter()
                        .take(256)
                        .map(|p| Package {
                            content_id: clean_opt(p.0.content_id, 64),
                            package_format: clean_or_empty(p.0.package_format, 32)
                                .to_ascii_uppercase(),
                            platforms: p
                                .0
                                .platform_dependencies
                                .into_iter()
                                .take(32)
                                .map(|pl| clean_or_empty(pl.0.platform_name, 64))
                                .filter(|name| !name.is_empty())
                                .collect(),
                            architectures: p
                                .0
                                .architectures
                                .into_iter()
                                .take(16)
                                .filter_map(|a| a.0)
                                .map(|a| clean(&a, 16))
                                .collect(),
                            package_family_name: clean_opt(p.0.package_family_name, 256),
                            main_package_family_name_for_dlc: clean_opt(
                                p.0.main_package_family_name_for_dlc,
                                256,
                            ),
                            max_download_size: bounded_size(p.0.max_download_size_in_bytes),
                            max_install_size: bounded_size(p.0.max_install_size_in_bytes),
                        })
                        .collect(),
                    bundled: props
                        .bundled_skus
                        .into_iter()
                        .take(256)
                        .filter_map(|m| {
                            Some(BundledSku {
                                product_id: m.0.big_id?.trim().to_ascii_uppercase(),
                                primary: m.0.is_primary == Some(true),
                            })
                        })
                        .collect(),
                    prices: avail
                        .0
                        .availabilities
                        .into_iter()
                        .take(64)
                        .map(|offer| {
                            let price = offer.0.order_management_data.0.price.0;
                            Price {
                                msrp: price.msrp,
                                list_price: price.list_price,
                                base_price: price.base_price,
                            }
                        })
                        .collect(),
                }
            })
            .collect();
        Some(Product {
            product_id,
            product_type: clean_or_empty(self.product_type, 64),
            title: clean_or_empty(localized.product_title, 512),
            description: clean_or_empty(localized.product_description, 64_000),
            publisher: clean_opt(localized.publisher_name, 512),
            developer: clean_opt(localized.developer_name, 512),
            images,
            xbox_title_id: xbox_title_id_from_raw(self.alternate_ids.as_deref()),
            product_group_id: clean_opt(properties.product_group_id, 128),
            categories,
            release_date,
            age_ratings,
            related,
            skus,
            is_demo: properties.is_demo,
            is_trial: properties.is_trial,
        })
    }
}
