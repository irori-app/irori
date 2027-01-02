//! Declarative v1 and v2 scene IR, card templates, Orbit curve math, typed
//! data-binding expressions, reactive scene state, multi-file JSONC resolution,
//! and offline TypeScript/JavaScript pack compilation via `irori-ext-host`.
//!
//! Layer 3 domain crate: zero GPUI, store, service, or network dependencies.

#![forbid(unsafe_code)]

// Every optional scene field inherits by absence, including explicit false
// and zero overrides. Preserve wire order around any required fields.
macro_rules! sparse_fields {
    ($(#[$attr:meta])* $name:ident $(before { $($before:tt)* })?
        { $($field:ident: $ty:ty,)+ }
        $(after { $($after:tt)* })?) => {
        $(#[$attr])*
        pub struct $name {
            $($($before)*)?
            $(
                #[serde(default, skip_serializing_if = "Option::is_none")]
                pub $field: Option<$ty>,
            )+
            $($($after)*)?
        }
    };
}

macro_rules! sparse_overlay {
    ($(#[$doc:meta])* $name:ident { $($field:ident: $ty:ty,)+ }) => {
        sparse_fields! {
            $(#[$doc])*
            #[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
            #[serde(default, deny_unknown_fields)]
            $name { $($field: $ty,)+ }
        }

        impl $name {
            pub fn overlay(self, next: Self) -> Self {
                Self { $($field: next.$field.or(self.$field),)+ }
            }
        }
    };
}

pub mod cards;
pub mod compiler;
pub mod jsonc;
mod lex;
pub mod public_text;
pub mod scenes;
pub mod surfaces;
pub mod ts_strip;
pub mod v2;

/// Offline TypeScript SDK definitions shipped alongside `irori pack new --code`.
pub const IRORI_PACK_DTS: &str = include_str!("../assets/irori-pack.d.ts");
