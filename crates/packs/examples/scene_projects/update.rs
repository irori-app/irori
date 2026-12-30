//! Simulate a publisher reissuing the last trusted build at a higher catalog
//! sequence. Keep never overwrites a user's files. Each candidate is staged
//! in a fresh installation, with the same serialized visual preferences.
#[path = "feed.rs"]
mod feed;
use super::*;
use feed::{Feed, NOW};
use irori_packs::{
    CatalogPackEntry, PackPreferences, TrialRollbackSnapshot, VerifiedCatalog,
    catalog::types::ReleaseDetails,
    composition::PrimarySelection,
    share::{Export, studio::ReleaseStep},
};
use irori_settings_schema::settings::{PackSlotsPrefs, ThemeProfile, UiPrefs};
use std::fs;

struct Snapshot<'a>(&'a Path);
impl PackPreferences for Snapshot<'_> {
    fn save_slots(&self, change: impl FnOnce(&mut PackSlotsPrefs)) -> Result<()> {
        let mut slots = PackSlotsPrefs::default();
        change(&mut slots);
        fs::write(self.0.join("slots.json"), serde_json::to_vec(&slots)?)?;
        Ok(())
    }
}

struct Release {
    entry: CatalogPackEntry,
    bytes: Vec<u8>,
}

impl Release {
    fn stage(
        &self,
        root: &Path,
        feed: &Feed,
        catalog: &VerifiedCatalog,
        personal: &[u8],
    ) -> Result<PathBuf> {
        fs::create_dir(root)?;
        let service = PacksService::with_cache_root(root.join("packs"), root.join("cache"));
        let mut ui = UiPrefs::default();
        let profile: ThemeProfile = serde_json::from_slice(personal)?;
        profile.restore(&mut ui);
        ensure!(
            profile == ThemeProfile::capture(profile.name.clone(), &ui),
            "preference drift"
        );
        let snapshot = TrialRollbackSnapshot::from_ui_prefs(&ui);
        let mut preview = service.start_trial(
            &feed.trust,
            catalog,
            &self.entry,
            &self.bytes,
            NOW,
            snapshot,
        )?;
        preview.toggle_compare();
        ensure!(preview.is_showing_original(), "compare unavailable");
        preview.toggle_compare();
        feed.trust.authorize_entry(catalog, &self.entry, NOW)?;
        let installed = service.keep_trial(&self.entry, &Snapshot(root), |slots| {
            slots.clone_from(&ui.pack_slots)
        })?;
        ensure!(
            installed.manifest.version == self.entry.version,
            "wrong version"
        );
        fs::write(root.join("visual.json"), personal)?;
        Ok(installed.dir)
    }
}

fn revision(out: &Path, mut draft: Design) -> Result<Export> {
    draft.advance(ReleaseStep::Patch);
    draft.draft.desktop.seed.accent = "#FFCF8C".into();
    draft.draft.screen.seed.accent = "#FFCF8C".into();
    let game = draft
        .scenes_mut()
        .get_mut("desktop.game")
        .context("no game")?;
    game.composition
        .as_mut()
        .context("no tree")?
        .root
        .style
        .inset = Some(1.5);
    draft.save_new(&out.join("Compacto.irori-draft"))?;
    let update = draft
        .review()?
        .with_attribution("Irori contributors", "MIT")?
        .build()?;
    update.test_locally()?;
    update.save_new(&out.join(update.filename()))?;
    Ok(update)
}

fn rejections(feed: &mut Feed, update: &Release, root: &Path, personal: &[u8]) -> Result<()> {
    for (case, why) in [
        ("dependency", "dependencies:"),
        ("version", "compatibility:"),
    ] {
        let mut entry = update.entry.clone();
        let details = entry.details.as_mut().context("no reviewed requirements")?;
        if case == "dependency" {
            details.dependencies.push("community.absent@^1.0.0".into());
        } else {
            details.compatibility = ">=9999".into();
        }
        let catalog = feed.sign(&entry, None)?;
        let invalid = Release {
            entry,
            bytes: update.bytes.clone(),
        };
        let target = root.join(case);
        let error = invalid
            .stage(&target, feed, &catalog, personal)
            .err()
            .context("accepted invalid update")?;
        ensure!(
            error.to_string().contains(why) && !target.join("slots.json").exists(),
            "{error:#}"
        );
    }
    let e = &update.entry;
    let catalog = feed.sign(e, None)?;
    let verify = |bytes: &[u8], now| feed.trust.verify_package_download(&catalog, e, bytes, now);
    verify(&update.bytes, NOW)?;
    ensure!(
        verify(&update.bytes[..update.bytes.len() / 2], NOW).is_err(),
        "truncated"
    );
    ensure!(verify(&update.bytes, NOW + DAY).is_err(), "expired");
    Ok(())
}

const DAY: i64 = 86_400;
pub(super) fn exercise(
    dir: &Path,
    draft: Design,
    base: &Export,
    details: ReleaseDetails,
) -> Result<()> {
    let out = dir.join("update");
    fs::create_dir(&out)?;
    let sandbox = tempfile::tempdir()?;
    let root = sandbox.path();
    let mut feed = Feed::new(root)?;
    let a = feed.release(dir, base, details)?;
    let update = revision(&out, draft)?;
    let b = feed.release(&out, &update, evidence::review(&out, &update)?)?;
    ensure!(
        a.entry.id == b.entry.id && a.entry.version != b.entry.version,
        "bad release pair"
    );
    let mut ui = UiPrefs::default();
    PrimarySelection::new(base.manifest()).apply(&mut ui.pack_slots);
    ui.scenes.update("desktop.game", |c| {
        c.layout = true;
        c.motion = true;
        c.intensity = Some(40);
        c.cover_right = Some(true);
    });
    let personal = serde_json::to_vec(&ThemeProfile::capture("Desk".into(), &ui))?;
    let original = root.join("original");
    let initial = feed.sign(&a.entry, None)?;
    a.stage(&original, &feed, &initial, &personal)?;
    let before = evidence::restart(&original)?;
    rejections(&mut feed, &b, root, &personal)?;
    ensure!(
        evidence::restart(&original)? == before,
        "failed release changed the original"
    );
    let catalog = feed.sign(&b.entry, None)?;
    let next = root.join("next");
    let installed = b.stage(&next, &feed, &catalog, &personal)?;
    let after = evidence::restart(&next)?;
    ensure!(before != after && !after.is_empty(), "no visible change");
    fs::write(out.join("before.tsv"), &before)?;
    fs::write(out.join("after.tsv"), &after)?;
    fs::remove_file(installed.join("manifest.json"))?;
    ensure!(evidence::restart(&next).is_err(), "bad restart undetected");
    let withdrawn = feed.sign(&b.entry, Some(&b.entry))?;
    ensure!(
        feed.trust
            .authorize_entry(&withdrawn, &b.entry, NOW)
            .is_err(),
        "withdrawn"
    );
    ensure!(
        feed.trust.authorize_entry(&initial, &a.entry, NOW).is_err(),
        "stale feed"
    );
    let recovery = feed.sign(&a.entry, Some(&b.entry))?;
    let restored = root.join("recovered");
    a.stage(&restored, &feed, &recovery, &personal)?;
    ensure!(evidence::restart(&restored)? == before, "unsafe restore");
    println!(
        "Offline test feed: {} -> {} -> {}. Preferences and geometry restored after restart. Rejected truncated, missing dependency, incompatible, expired, revoked and stale releases.",
        a.entry.version, b.entry.version, a.entry.version
    );
    Ok(())
}
