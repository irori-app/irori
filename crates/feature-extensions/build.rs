//! Compile this crate's co-located 19-locale `locales/*.json` catalogs into
//! `OUT_DIR/locales/` using the shared key-split Zstandard encoder.

include!("../ui/locale_build.rs");

fn main() -> Result<(), Box<dyn std::error::Error>> {
    compile_locale_dirs(
        &[("locales", None)],
        |data, level| Ok(zstd::bulk::compress(data, level)?),
        |data, prefix, level| {
            let mut compressor = zstd::bulk::Compressor::new(level)?;
            Ok(compressor.compress_with_prefix(data, prefix)?)
        },
    )
}
