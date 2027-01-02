//! Each component is a complete, independently installable example. Check
//! capability discovery against the installed tree used by the mixer.
use super::*;
use irori_packs::{
    DiscoveredAssets, build_pack_archive,
    composition::PackAssetFlags,
    local::{LocalReview, review_local_source},
};

pub(super) fn build(out: &Path) -> Result<()> {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/resources");
    let resources = out.join("resources");
    std::fs::create_dir(&resources)?;
    let dir = tempfile::tempdir()?;
    let service = PacksService::with_cache_root(dir.path().join("packs"), dir.path().join("cache"));
    for name in ["palette", "icons", "font", "wallpaper", "motion"] {
        let archive = resources.join(format!("{name}.irori-pack.zip"));
        let built = build_pack_archive(&base.join(name), &archive).context(name)?;
        let LocalReview::Pack(review) = review_local_source(&archive)? else {
            anyhow::bail!("invalid {name}")
        };
        let p = review.install(&service)?;
        ensure!(review.manifest() == &p.manifest, "changed {name}");
        let assets = DiscoveredAssets::discover_dir(&p.dir)?;
        let flags = PackAssetFlags::from_manifest_and_assets(&p.manifest, &assets);
        ensure!(
            flags.has_icons == (name == "icons")
                && flags.has_fonts == (name == "font")
                && flags.has_wallpaper == (name == "wallpaper")
                && !flags.has_glyphs
                && !flags.has_sounds
                && p.manifest.seed.is_some() == (name == "palette"),
            "unexpected capabilities for {name}: {flags:?}"
        );
        let mut issues = Vec::new();
        let scenes = Compiled::read(&p.manifest, &mut issues);
        ensure!(
            issues.is_empty()
                && scenes
                    .0
                    .get("desktop.game")
                    .and_then(|v| v.motion.as_ref())
                    .is_some()
                    == (name == "motion"),
            "{name}: {issues:?}"
        );
        println!("Resource {name} {} bytes", built.archive_bytes);
    }
    Ok(())
}
