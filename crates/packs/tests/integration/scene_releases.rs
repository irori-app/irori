//! Exercise a release as a user would, through review and installation.
//! All versions and all settings live in disposable directories.
use anyhow::{Context as _, Result};
use irori_packs::{
    PacksService,
    composition::PrimarySelection,
    local::{LocalReview, review_local_source},
    scenes::{Compiled, Facts, Kind, Preset, motion::Event},
    share::studio::{Design, ReleaseStep},
};
use irori_settings_schema::settings::{ThemeProfile, UiPrefs};
use std::{fs, path::Path};
const GAME: &str = "desktop.game";

#[test]
fn release_number_survives_draft_and_archive_without_changing_identity() {
    let dir = tempfile::tempdir().unwrap();
    let mut design = Design::starter(Preset::Compact).unwrap();
    design.draft.name = "Solstice".into();
    let first = design.review().unwrap().manifest().clone();
    assert_eq!(first.version, "0.1.0");
    assert_eq!(design.draft_filename(), "theme.irori-draft");
    let file = dir.path().join("project.irori-draft");
    design.save_new(&file).unwrap();
    let mut saved: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert!(saved.get("pack_version").is_none());
    saved["pack_version"] = serde_json::json!("0.2.1");
    fs::write(&file, saved.to_string()).unwrap();
    let project = Design::load(&file, false).unwrap();
    assert_eq!(project.draft_filename(), "theme-0.2.1.irori-draft");
    let zip = project.review().unwrap().build().unwrap();
    assert_eq!(zip.manifest().id, first.id);
    assert_eq!(zip.manifest().version, "0.2.1");
    assert_eq!(zip.filename(), "community.solstice-0.2.1.irori-pack.zip");
    assert_eq!(zip.manifest().extra["scenes"], first.extra["scenes"]);
    assert_eq!(zip.manifest().manifest_version, 2);
    zip.test_locally().unwrap();
    let next = dir.path().join("next.irori-draft");
    project.save_new(&next).unwrap();
    assert_eq!(Design::load(&next, false).unwrap(), project);
}

fn check_profile(service: &PacksService, ui: &UiPrefs, version: &str) -> Result<()> {
    let id = ui
        .pack_slots
        .effective_desktop_pack()
        .context("active desktop source")?;
    let installed = service.get_installed(id).context("installed pack")?;
    assert_eq!(installed.manifest.version, version);
    let mut issues = Vec::new();
    let compiled = Compiled::read(&installed.manifest, &mut issues);
    assert!(issues.is_empty(), "{issues:?}");
    let game = &compiled.0[GAME];
    let choice = ui.scenes.get(GAME).context("local scene choice")?;
    let facts = Facts {
        usable_rem: 100.,
        ..Default::default()
    };
    let resolved = game.options.resolve(choice);
    let original = version == "0.1.0";
    assert_eq!(resolved.cover_right, original.then_some(true));
    assert_eq!(resolved.intensity, Some(25));
    let layout = game.layout(choice, facts).context("desktop game layout")?;
    // With the option withdrawn the updated theme uses its native order.
    assert_eq!(
        layout.get("rail").context("action rail")?.rect.x
            > layout.get("details").context("details column")?.rect.x,
        original
    );
    assert!(
        game.playback(
            choice,
            Some(Kind::Cover),
            Event::Select,
            facts,
            Default::default()
        )
        .is_some()
    );
    let portable = ui
        .theme_profiles
        .iter()
        .find(|p| p.name == "Portable")
        .context("portable profile")?;
    let mut restored = UiPrefs::default();
    portable.restore(&mut restored);
    let second = restored
        .scenes
        .get(GAME)
        .context("portable layout preference")?;
    assert_eq!(
        game.options.resolve(second).intensity,
        Some(if original { 100 } else { 40 })
    );
    assert!(
        game.playback(
            second,
            Some(Kind::Cover),
            Event::Select,
            facts,
            Default::default()
        )
        .is_none()
    );
    Ok(())
}

fn install(path: &Path, service: &PacksService, ui: &mut UiPrefs) -> Result<()> {
    let LocalReview::Pack(review) = review_local_source(path)? else {
        panic!("valid release expected")
    };
    if let Some(current) = service.list_installed().first() {
        let previous = fs::read(current.dir.join("manifest.json"))?;
        assert_eq!(current.manifest.id, review.manifest().id);
        assert!(review.ensure_available(service).is_err());
        assert!(review.install(service).is_err());
        assert_eq!(fs::read(current.dir.join("manifest.json"))?, previous);
        // Model an explicit removal on disposable data only. Both ZIPs are outside the profile.
        service.uninstall_cleaning_slots(&current.manifest.id, Some(&mut ui.pack_slots))?;
        assert!(ui.pack_slots.primary_pack.is_none());
    }
    review.ensure_available(service)?;
    let installed = review.install(service)?;
    PrimarySelection::new(&installed.manifest).apply(&mut ui.pack_slots);
    assert_eq!(service.list_installed().len(), 1);
    Ok(())
}

#[test]
fn scene_choices_survive_update_and_rollback_in_clean_profiles() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Design::starter(Preset::Compact).unwrap();
    project.draft.name = "Solstice".into();
    let old = dir.path().join("original.zip");
    let update = dir.path().join("updated.zip");
    project
        .review()
        .unwrap()
        .build()
        .unwrap()
        .save_new(&old)
        .unwrap();
    project.advance(ReleaseStep::Minor);
    let options = &mut project.scenes_mut().get_mut(GAME).unwrap().options;
    options.cover_right = None;
    options.intensity = Some(40);
    project
        .review()
        .unwrap()
        .build()
        .unwrap()
        .save_new(&update)
        .unwrap();
    for (profile, first, second) in [
        ("from-old", (&old, "0.1.0"), (&update, "0.2.0")),
        ("from-new", (&update, "0.2.0"), (&old, "0.1.0")),
    ] {
        let root = dir.path().join(profile);
        let mut ui = UiPrefs::default();
        let mut service = PacksService::new(root.clone());
        install(first.0, &service, &mut ui).unwrap();
        assert!(
            ui.scenes.is_empty(),
            "import must not enable layouts or motion"
        );
        ui.scenes.update(GAME, |c| c.layout = true);
        ui.theme_profiles
            .push(ThemeProfile::capture("Portable".into(), &ui));
        ui.scenes.update(GAME, |c| {
            c.motion = true;
            c.cover_right = Some(true);
            c.intensity = Some(25);
        });
        ui.theme_profiles
            .push(ThemeProfile::capture("Desk".into(), &ui));
        let saved = ui.theme_profiles.clone();
        check_profile(&service, &ui, first.1).unwrap();
        for (file, version) in [second, first] {
            install(file, &service, &mut ui).unwrap();
            // Recreate the readers, including the user's settings, after each change.
            ui = serde_json::from_slice(&serde_json::to_vec(&ui).unwrap()).unwrap();
            service = PacksService::new(root.clone());
            assert_eq!(ui.theme_profiles, saved);
            assert_eq!(ui.scenes, saved[1].scenes);
            check_profile(&service, &ui, version).unwrap();
        }
    }
}

#[test]
fn unknown_release_numbers_stay_private_until_explicitly_excluded() {
    let dir = tempfile::tempdir().unwrap();
    let project = Design::template().unwrap();
    let source = dir.path().join("base");
    project.save_new(&source).unwrap();
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&source).unwrap()).unwrap();
    for (i, bad) in [
        "1.0.0-rc.1",
        "1.0.0+future",
        "01.0.3",
        "4294967296.0.0",
        "future",
    ]
    .into_iter()
    .enumerate()
    {
        data["pack_version"] = serde_json::json!(bad);
        let path = dir.path().join(format!("release-{i}"));
        fs::write(&path, data.to_string()).unwrap();
        let mut design = Design::load(&path, false).unwrap();
        assert_eq!(design.exclusions(), ["pack_version"]);
        design.advance(ReleaseStep::Patch);
        assert!(design.pack_version().is_none());
        assert!(design.review().is_err());
        let copy = dir.path().join(format!("copy-{i}"));
        design.save_new(&copy).unwrap();
        assert_eq!(Design::load(&copy, false).unwrap(), design);
        design.drop_optional_data();
        assert_eq!(design, project);
    }
}

#[test]
fn legacy_and_required_scenes_are_checked_before_installing() {
    use serde_json::json;
    use std::io::Write as _;
    let temp = tempfile::tempdir().unwrap();
    let mut project = Design::starter(Preset::Compact).unwrap();
    project.draft.name = "Solstice".into();
    let release = project.review().unwrap();
    let mut manifest = serde_json::to_value(release.manifest()).unwrap();
    manifest.as_object_mut().unwrap().remove("assets");
    let scenes = manifest.as_object_mut().unwrap().remove("scenes").unwrap();
    let first = manifest.clone();
    for (label, version, key, accept) in [
        ("legacy", 1, None, true),
        ("classic", 2, None, true),
        (
            "supported",
            2,
            Some("scenes.desktop.game.composition.v1"),
            true,
        ),
        (
            "future",
            2,
            Some("scenes.desktop.game.composition.v8"),
            false,
        ),
    ] {
        let mut data = first.clone();
        data["manifest_version"] = json!(version);
        if let Some(key) = key {
            data["scenes"] = scenes.clone();
            data["min_irori_version"] = json!(env!("CARGO_PKG_VERSION"));
            data["requires_features"] = json!([key]);
        }
        let file = temp.path().join(format!("{label}.zip"));
        let mut writer = zip::ZipWriter::new(fs::File::create(&file).unwrap());
        writer
            .start_file("manifest.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer
            .write_all(&serde_json::to_vec(&data).unwrap())
            .unwrap();
        writer.finish().unwrap();
        let service = PacksService::new(temp.path().join(label));
        if !accept {
            assert!(!matches!(
                review_local_source(&file),
                Ok(LocalReview::Pack(_))
            ));
            let error = service.install_zip(&file).unwrap_err();
            assert!(
                format!("{error:#}").contains("requires_features"),
                "{error:#}"
            );
            assert!(service.list_installed().is_empty());
            continue;
        }
        let mut prefs = UiPrefs::default();
        install(&file, &service, &mut prefs).unwrap();
        let installed = service.get_installed("community.solstice").unwrap();
        let mut issues = Vec::new();
        let compiled = Compiled::read(&installed.manifest, &mut issues);
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(compiled.0.contains_key(GAME), key.is_some());
        assert!(prefs.scenes.is_empty());
        if version == 2 {
            assert!(
                irori_packs::regions::Page::read(installed.manifest.desktop.as_ref().unwrap())
                    .unwrap()
                    .is_some()
            );
        }
    }
}
