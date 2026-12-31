pub use irori_ui_kit::components::brand::*;

const BRAND_SVGS_ZST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/assets/brand.zst"));

/// Decompress the bundled Irori app mark SVG (`assets/brand/irori-mark.svg`).
pub fn mark_svg() -> Vec<u8> {
    crate::theme::unpack_zstd_bundle_at(BRAND_SVGS_ZST, 0).unwrap_or_default()
}

/// Decompress the bundled Irori wordmark SVG (`assets/brand/irori-wordmark.svg`).
pub fn wordmark_svg() -> Vec<u8> {
    crate::theme::unpack_zstd_bundle_at(BRAND_SVGS_ZST, 1).unwrap_or_default()
}

/// Decompress the bundled settings sunset backdrop SVG (`assets/brand/settings-sunset.svg`).
pub fn settings_sunset_svg() -> Vec<u8> {
    crate::theme::unpack_zstd_bundle_at(BRAND_SVGS_ZST, 2).unwrap_or_default()
}

/// Decompress the bundled monochrome tray icon SVG (`packaging/app.irori.Irori-symbolic.svg`).
pub fn symbolic_icon_svg() -> Vec<u8> {
    crate::theme::unpack_zstd_bundle_at(BRAND_SVGS_ZST, 3).unwrap_or_default()
}

/// Decompress the Wine compatibility layers illustration SVG (`crates/feature-wine/src/wine/layers.svg`).
pub fn wine_layers_svg() -> Vec<u8> {
    crate::theme::unpack_zstd_bundle_at(BRAND_SVGS_ZST, 4).unwrap_or_default()
}

#[cfg(test)]
mod brand_bundle_tests;
