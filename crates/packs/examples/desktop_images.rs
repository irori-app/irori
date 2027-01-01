//! Produce offline example packs without tracking generated thumbnails.
use anyhow::{Context, Result};
use irori_packs::share::{Scope, studio::Design};
use std::{fs, path::PathBuf};

fn main() -> Result<()> {
    let root = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .context("supply a new output directory")?,
    );
    fs::create_dir(&root)?;
    for key in ["horizonte", "icones"] {
        let id = format!("community.irori-{key}");
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join(&id)
            .join("manifest.json");
        let bytes = fs::read(source)?;
        let manifest: serde_json::Value = serde_json::from_slice(&bytes)?;
        let mut design = Design::template()?;
        design.draft.name = manifest["name"].as_str().context("name")?.into();
        design.draft.scope = Scope::Desktop;
        design.draft.desktop.seed = serde_json::from_value(manifest["seed"].clone())?;
        design.scenes = serde_json::from_value(manifest["scenes"].clone())?;
        let preview = design.review()?.preview()?;
        let folder = root.join(id);
        fs::create_dir(&folder)?;
        fs::write(folder.join("manifest.json"), bytes)?;
        fs::write(folder.join("preview.png"), preview)?;
    }
    Ok(())
}
