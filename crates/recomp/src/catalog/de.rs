//! Streaming, type-tolerant `serde` deserializers for `pc-catalog.json`.
//!
//! The upstream Recomp catalog is dynamically typed (PHP/JSON) and occasionally
//! emits mismatched scalar types (`"server": true`, `"size": "45 MB"`), PHP
//! empty arrays (`[]`) where an object is expected, or `null` values in typed
//! fields. Every deserializer here streams directly from the underlying
//! `Deserializer` without building intermediate `serde_json::Value` trees,
//! dropping unexpected value types to their default/`None` while still
//! propagating JSON syntax errors.

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::Arc;

use serde::de::value::{MapAccessDeserializer, StrDeserializer};
use serde::de::{IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serializer};

use super::CatalogEntry;

fn drain_seq<'de, A: SeqAccess<'de>>(mut seq: A) -> std::result::Result<(), A::Error> {
    while seq.next_element::<IgnoredAny>()?.is_some() {}
    Ok(())
}

fn drain_map<'de, A: MapAccess<'de>>(mut map: A) -> std::result::Result<(), A::Error> {
    while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
    Ok(())
}

macro_rules! ignore_unexpected {
    ($fallback:expr; $($kind:ident),* $(,)?) => {
        $( ignore_unexpected!(@arm $kind, $fallback); )*
    };
    (@arm bool, $f:expr) => {
        fn visit_bool<E>(self, _: bool) -> std::result::Result<Self::Value, E> {
            Ok($f)
        }
    };
    (@arm num, $f:expr) => {
        fn visit_i64<E>(self, _: i64) -> std::result::Result<Self::Value, E> {
            Ok($f)
        }
        fn visit_u64<E>(self, _: u64) -> std::result::Result<Self::Value, E> {
            Ok($f)
        }
        fn visit_f64<E>(self, _: f64) -> std::result::Result<Self::Value, E> {
            Ok($f)
        }
    };
    (@arm str, $f:expr) => {
        fn visit_str<E>(self, _: &str) -> std::result::Result<Self::Value, E> {
            Ok($f)
        }
    };
    (@arm unit, $f:expr) => {
        fn visit_unit<E>(self) -> std::result::Result<Self::Value, E> {
            Ok($f)
        }
        fn visit_none<E>(self) -> std::result::Result<Self::Value, E> {
            Ok($f)
        }
        fn visit_some<D: Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> std::result::Result<Self::Value, D::Error> {
            deserializer.deserialize_any(self)
        }
    };
    (@arm seq, $f:expr) => {
        fn visit_seq<A: SeqAccess<'de>>(
            self,
            seq: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            drain_seq(seq)?;
            Ok($f)
        }
    };
    (@arm map, $f:expr) => {
        fn visit_map<A: MapAccess<'de>>(
            self,
            map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            drain_map(map)?;
            Ok($f)
        }
    };
}

/// Wrapper that delegates to [`opt_string_lenient`] inside collections.
struct MaybeString(Option<String>);

impl<'de> Deserialize<'de> for MaybeString {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        opt_string_lenient(deserializer).map(Self)
    }
}

/// Wrapper that delegates to [`opt_struct_lenient`] inside collections.
struct MaybeStruct<T>(Option<T>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for MaybeStruct<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        opt_struct_lenient(deserializer).map(Self)
    }
}

/// Deserializer that keeps strings and drops any other JSON type to `None`.
pub(crate) fn opt_string_lenient<'de, D>(
    deserializer: D,
) -> std::result::Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    struct OptStringVisitor;

    impl<'de> Visitor<'de> for OptStringVisitor {
        type Value = Option<String>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an optional string (other JSON types ignored)")
        }

        fn visit_str<E>(self, v: &str) -> std::result::Result<Self::Value, E> {
            Ok(Some(v.to_owned()))
        }

        fn visit_string<E>(self, v: String) -> std::result::Result<Self::Value, E> {
            Ok(Some(v))
        }

        ignore_unexpected!(None; bool, num, unit, seq, map);
    }

    deserializer.deserialize_any(OptStringVisitor)
}

/// Deserializer that keeps strings and converts any other JSON type to `""`.
pub(crate) fn string_lenient<'de, D>(deserializer: D) -> std::result::Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(opt_string_lenient(deserializer)?.unwrap_or_default())
}

/// Deserializer that keeps booleans and converts any other JSON type to `false`.
pub(super) fn bool_lenient<'de, D>(deserializer: D) -> std::result::Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    struct BoolVisitor;

    impl<'de> Visitor<'de> for BoolVisitor {
        type Value = bool;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a boolean (other JSON types ignored)")
        }

        fn visit_bool<E>(self, v: bool) -> std::result::Result<Self::Value, E> {
            Ok(v)
        }

        ignore_unexpected!(false; num, str, unit, seq, map);
    }

    deserializer.deserialize_any(BoolVisitor)
}

/// Deserializer that tolerates integer, non-negative float, stringified integer,
/// or any mismatched JSON type (dropped to `None`).
pub(super) fn opt_u64_lenient<'de, D>(deserializer: D) -> std::result::Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    struct OptU64Visitor;

    impl<'de> Visitor<'de> for OptU64Visitor {
        type Value = Option<u64>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an optional integer or numeric string (other JSON types ignored)")
        }

        fn visit_u64<E>(self, v: u64) -> std::result::Result<Self::Value, E> {
            Ok(Some(v))
        }

        fn visit_i64<E>(self, v: i64) -> std::result::Result<Self::Value, E> {
            Ok(u64::try_from(v).ok())
        }

        fn visit_f64<E>(self, v: f64) -> std::result::Result<Self::Value, E> {
            Ok((v.is_finite() && v >= 0.0).then_some(v as u64))
        }

        fn visit_str<E>(self, v: &str) -> std::result::Result<Self::Value, E> {
            Ok(v.trim().parse::<u64>().ok())
        }

        ignore_unexpected!(None; bool, unit, seq, map);
    }

    deserializer.deserialize_any(OptU64Visitor)
}

/// Deserializer that reads an optional `u32` leniently, dropping invalid types to `None`.
pub(crate) fn opt_u32_lenient<'de, D>(deserializer: D) -> std::result::Result<Option<u32>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(opt_u64_lenient(deserializer)?.and_then(|n| u32::try_from(n).ok()))
}

/// Deserializer that reads a `u32` leniently and defaults invalid types to `0`.
pub(crate) fn u32_lenient<'de, D>(deserializer: D) -> std::result::Result<u32, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(opt_u32_lenient(deserializer)?.unwrap_or_default())
}

/// Deserializer for `Vec<String>` that ignores non-array values and skips any
/// non-string elements inside the array.
pub(super) fn vec_string_lenient<'de, D>(
    deserializer: D,
) -> std::result::Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    struct VecStringVisitor;

    impl<'de> Visitor<'de> for VecStringVisitor {
        type Value = Vec<String>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a sequence of strings (non-strings and non-sequences ignored)")
        }

        fn visit_seq<A: SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0));
            while let Some(MaybeString(maybe)) = seq.next_element::<MaybeString>()? {
                if let Some(s) = maybe {
                    out.push(s);
                }
            }
            Ok(out)
        }

        ignore_unexpected!(Vec::new(); bool, num, str, unit, map);
    }

    deserializer.deserialize_any(VecStringVisitor)
}

/// Deserializer for optional string-tagged enums with a `#[default]` fallback.
/// Non-string JSON types (`bool`, `null`, numbers, arrays, objects) become `None`
/// instead of failing `#[serde(other)]`.
pub(super) fn opt_enum_lenient<'de, D, T>(
    deserializer: D,
) -> std::result::Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    struct OptEnumVisitor<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de> + Default> Visitor<'de> for OptEnumVisitor<T> {
        type Value = Option<T>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an optional enum variant string (other JSON types ignored)")
        }

        fn visit_str<E>(self, v: &str) -> std::result::Result<Self::Value, E> {
            let parsed = T::deserialize(StrDeserializer::<serde::de::value::Error>::new(v))
                .unwrap_or_default();
            Ok(Some(parsed))
        }

        ignore_unexpected!(None; bool, num, unit, seq, map);
    }

    deserializer.deserialize_any(OptEnumVisitor(PhantomData))
}

/// Deserializer for string-tagged enums with a `#[default]` fallback that also
/// tolerates non-string JSON types.
pub(crate) fn enum_lenient<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(opt_enum_lenient(deserializer)?.unwrap_or_default())
}

/// Deserializer for `Option<Struct>` that streams a JSON object directly into
/// `T` via `MapAccessDeserializer` and treats any non-object (`null`, `bool`,
/// PHP `[]`, scalars) as `None`.
pub(super) fn opt_struct_lenient<'de, D, T>(
    deserializer: D,
) -> std::result::Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct OptStructVisitor<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for OptStructVisitor<T> {
        type Value = Option<T>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an optional JSON object (non-objects ignored)")
        }

        fn visit_map<A: MapAccess<'de>>(
            self,
            map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            T::deserialize(MapAccessDeserializer::new(map)).map(Some)
        }

        ignore_unexpected!(None; bool, num, str, unit, seq);
    }

    deserializer.deserialize_any(OptStructVisitor(PhantomData))
}

/// Deserializer for `Vec<Struct>` that skips non-object elements and treats
/// non-sequence values as an empty `Vec`.
pub(crate) fn lenient_struct_vec<'de, D, T>(
    deserializer: D,
) -> std::result::Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct StructVecVisitor<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for StructVecVisitor<T> {
        type Value = Vec<T>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a sequence of objects (non-objects and non-sequences ignored)")
        }

        fn visit_seq<A: SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0));
            while let Some(MaybeStruct(maybe)) = seq.next_element::<MaybeStruct<T>>()? {
                if let Some(item) = maybe {
                    out.push(item);
                }
            }
            Ok(out)
        }

        ignore_unexpected!(Vec::new(); bool, num, str, unit, map);
    }

    deserializer.deserialize_any(StructVecVisitor(PhantomData))
}

/// Deserialize `apps` directly into `Arc<CatalogEntry>` via a streaming
/// `SeqAccess` visitor so large catalogs avoid building an intermediate
/// `Vec<CatalogEntry>` alongside the raw JSON bytes and target `Vec<Arc<_>>`,
/// while skipping any non-object entries.
pub(super) fn de_arc_entries<'de, D>(
    deserializer: D,
) -> std::result::Result<Vec<Arc<CatalogEntry>>, D::Error>
where
    D: Deserializer<'de>,
{
    struct ArcEntriesVisitor;

    impl<'de> Visitor<'de> for ArcEntriesVisitor {
        type Value = Vec<Arc<CatalogEntry>>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a sequence of recomp catalog entries")
        }

        fn visit_seq<A: SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0));
            while let Some(MaybeStruct(maybe)) = seq.next_element::<MaybeStruct<CatalogEntry>>()? {
                if let Some(entry) = maybe {
                    out.push(Arc::new(entry));
                }
            }
            Ok(out)
        }

        ignore_unexpected!(Vec::new(); bool, num, str, unit, map);
    }

    deserializer.deserialize_any(ArcEntriesVisitor)
}

pub(super) fn ser_arc_entries<S>(
    entries: &[Arc<CatalogEntry>],
    serializer: S,
) -> std::result::Result<S::Ok, S::Error>
where
    S: Serializer,
{
    use serde::ser::SerializeSeq as _;
    let mut seq = serializer.serialize_seq(Some(entries.len()))?;
    for entry in entries {
        seq.serialize_element(entry.as_ref())?;
    }
    seq.end()
}

/// Deserializer for `assets` that accepts a JSON object (keeping only string
/// values) or any non-object such as PHP's `[]` empty array.
pub(super) fn lenient_string_map<'de, D>(
    deserializer: D,
) -> std::result::Result<BTreeMap<String, String>, D::Error>
where
    D: Deserializer<'de>,
{
    struct StringMapVisitor;

    impl<'de> Visitor<'de> for StringMapVisitor {
        type Value = BTreeMap<String, String>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a map of strings (non-string values and non-maps ignored)")
        }

        fn visit_map<A: MapAccess<'de>>(
            self,
            mut map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut out = BTreeMap::new();
            while let Some((k, MaybeString(maybe))) = map.next_entry::<String, MaybeString>()? {
                if let Some(v) = maybe {
                    out.insert(k, v);
                }
            }
            Ok(out)
        }

        ignore_unexpected!(BTreeMap::new(); bool, num, str, unit, seq);
    }

    deserializer.deserialize_any(StringMapVisitor)
}

/// Wrapper that delegates to [`vec_string_lenient`] inside map values.
struct MaybeVecString(Vec<String>);

impl<'de> Deserialize<'de> for MaybeVecString {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        vec_string_lenient(deserializer).map(Self)
    }
}

/// Deserializer for `BTreeMap<String, Vec<String>>` (such as `banners`) that
/// accepts a JSON object or any non-object such as PHP's `[]` empty array.
pub(super) fn lenient_vec_string_map<'de, D>(
    deserializer: D,
) -> std::result::Result<BTreeMap<String, Vec<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    struct VecStringMapVisitor;

    impl<'de> Visitor<'de> for VecStringMapVisitor {
        type Value = BTreeMap<String, Vec<String>>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a map of string sequences (non-sequence values and non-maps ignored)")
        }

        fn visit_map<A: MapAccess<'de>>(
            self,
            mut map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut out = BTreeMap::new();
            while let Some((k, MaybeVecString(vals))) =
                map.next_entry::<String, MaybeVecString>()?
            {
                if !vals.is_empty() {
                    out.insert(k, vals);
                }
            }
            Ok(out)
        }

        ignore_unexpected!(BTreeMap::new(); bool, num, str, unit, seq);
    }

    deserializer.deserialize_any(VecStringMapVisitor)
}

/// Deserializer for `BTreeMap<String, T>` (such as `files` and `bannerInfo`)
/// that accepts a JSON object or PHP's `[]` empty array and skips non-object
/// metadata entries.
pub(super) fn lenient_struct_map<'de, D, T>(
    deserializer: D,
) -> std::result::Result<BTreeMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct StructMapVisitor<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for StructMapVisitor<T> {
        type Value = BTreeMap<String, T>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a map of objects (non-object values and non-maps ignored)")
        }

        fn visit_map<A: MapAccess<'de>>(
            self,
            mut map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut out = BTreeMap::new();
            while let Some((k, MaybeStruct(maybe))) = map.next_entry::<String, MaybeStruct<T>>()? {
                if let Some(item) = maybe {
                    out.insert(k, item);
                }
            }
            Ok(out)
        }

        ignore_unexpected!(BTreeMap::new(); bool, num, str, unit, seq);
    }

    deserializer.deserialize_any(StructMapVisitor(PhantomData))
}
