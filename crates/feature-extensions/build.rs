//! Compile this crate's co-located 19-locale `locales/*.json` catalogs into
//! `OUT_DIR/locales/` using the shared key-split Zstandard encoder.

#[path = "../author_assets.rs"]
mod author_assets;

include!("../ui/locale_build.rs");

fn main() -> Result<(), Box<dyn std::error::Error>> {
    author_assets::embed(&["../../assets/docs/handbook.json"])?;
    compile_locale_dirs(
        &[("locales", None)],
        |data, level| Ok(zstd::bulk::compress(data, level)?),
        |data, prefix, level| {
            let mut compressor = zstd::bulk::Compressor::new(level)?;
            Ok(compressor.compress_with_prefix(data, prefix)?)
        },
    )
}
