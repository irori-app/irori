use super::*;
use crate::share::Media;
use irori_addon_options::Selection;
use std::fs;

#[test]
fn changes_are_local_bounded_and_branch_after_undo() {
    let original = Design::template().unwrap();
    let mut editor = Session::new(original.clone());
    assert!(!editor.change(|_| {}));
    assert!(!editor.can_step(false));
    for i in 0..150 {
        editor.change(|design| design.draft.name = format!("Aurora {i}"));
    }
    assert_eq!(editor.past.len(), 100);
    assert!(editor.step(false));
    assert_eq!(editor.current().draft.name, "Aurora 148");
    assert!(editor.step(true));
    assert_eq!(editor.current().draft.name, "Aurora 149");
    assert!(editor.step(false));
    editor.change(|d| d.draft.desktop.radius = 23.);
    assert!(!editor.can_step(true));
    assert_eq!(editor.original(), &original);
    assert!(editor.reset());
    assert_eq!(editor.current(), &original);
    assert!(editor.step(false));
    assert_eq!(editor.current().draft.desktop.radius, 23.);
}

#[test]
fn replace_heavy_images_shares_buffers_and_evicts_old_history() {
    let mut session = Session::new(Design::template().unwrap());
    let mut file = Attachment::checked(Media::PlayIcon, b"<svg/>".to_vec(), "Test", "MIT").unwrap();
    file.data = vec![1; 4 * 1024 * 1024].into();
    session.change(|d| d.files.push(file.clone()));
    for i in 0..100 {
        session.change(|d| d.draft.name = format!("v{i}"));
    }
    assert_eq!(session.past.len(), 100);
    for i in 2..12 {
        file.data = vec![i; 4 * 1024 * 1024].into();
        session.change(|d| d.files = vec![file.clone()]);
    }
    assert_eq!(session.past.len(), 5);
    assert!(session.step(false));
    assert_eq!(session.current().files[0].data[0], 10);
}

#[test]
fn visual_copy_requires_the_author_and_skips_metadata_and_redistribution() {
    let mut design = Design::template().unwrap();
    assert!(Design::copy(design.review().unwrap().manifest()).is_err());
    design.allow_remix = true;
    let mut source = design.review().unwrap().manifest;
    source.name = "Private".into();
    source.author = "Private".into();
    source
        .extra
        .insert("Private".into(), json!({"path":"/home/Private"}));
    source.desktop.as_mut().unwrap().font = Some("Private.ttf".into());
    let mut copy = Design::copy(&source).unwrap();
    assert!(copy.draft.name.is_empty() && !copy.allow_remix);
    assert!(copy.files.is_empty());
    copy.draft.name = "New".into();
    let next = copy.review().unwrap();
    assert!(
        !serde_json::to_string(next.manifest())
            .unwrap()
            .contains("Private")
    );
    assert_eq!(source.name, "Private");
}

#[test]
fn author_destinations_keep_defaults_and_scope_in_a_clean_install() {
    let mut design = Design::template().unwrap();
    design.draft.desktop.radius = 11.;
    design.draft.desktop.lift = 2.;
    for (target, label) in [
        (Target::Home, "Home"),
        (Target::Accent, "Accent"),
        (Target::GameAccent, "Art"),
        (Target::Radius, "Radius"),
        (Target::Lift, "Lift"),
        (Target::Density, "Density"),
    ] {
        design.controls.insert(target, label.into());
    }
    let review = design.review().unwrap();
    let mut applied = review.manifest.clone();
    assert_eq!(applied.options.as_ref().unwrap().fields.len(), 6);
    crate::options::apply(&mut applied, &Selection::default());
    assert_eq!(&applied, review.manifest());
    review.build().unwrap().test_locally().unwrap();
    design.draft.scope = Scope::BigScreen;
    assert_eq!(
        design
            .review()
            .unwrap()
            .manifest
            .options
            .unwrap()
            .fields
            .len(),
        3
    );
    design.draft.scope = Scope::Desktop;
    assert_eq!(
        design
            .review()
            .unwrap()
            .manifest
            .options
            .unwrap()
            .fields
            .len(),
        4
    );
    design.draft.desktop.lift = 7.;
    assert!(design.review().is_err());
    design.draft.desktop.lift = 3.;
    design.controls.insert(Target::Setting, "Code".into());
    assert!(design.review().is_err());
}

#[test]
fn drafts_round_trip_without_paths_even_when_contrast_is_unfinished() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("PRIVATE");
    fs::write(&source, b"<svg/>").unwrap();
    let mut design = Design::template().unwrap();
    design
        .files
        .push(Attachment::read(Media::PlayIcon, &source, "Test", "MIT", true).unwrap());
    design.controls.insert(Target::Accent, "Accent".into());
    design.draft.desktop.seed.background = "#000000".into();
    design.draft.desktop.seed.surface = "#ffffff".into();
    design.draft.desktop.seed.foreground = "#000000".into();
    let output = dir.path().join("draft.irori-draft");
    design.save_new(&output).unwrap();
    assert!(design.save_new(&output).is_err());
    fs::remove_file(source).unwrap();
    let bytes = fs::read(&output).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("PRIVATE"));
    assert_eq!(Design::load(&output, true).unwrap(), design);
    assert!(Design::load(&output, false).unwrap().files.is_empty());
    for (pointer, value) in [
        ("/version", json!(2)),
        ("/files/0/data", json!("YWJj")),
        ("/draft/desktop/font", json!("/home/Private")),
        ("/draft/screen/seed/accent", json!("PRIVATE")),
    ] {
        let mut v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        *v.pointer_mut(pointer).unwrap() = value;
        fs::write(&output, v.to_string()).unwrap();
        assert!(Design::load(&output, true).is_err());
    }
}

#[test]
fn handoff_requires_review_and_contains_the_tested_package() {
    use std::io::Read as _;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("release.zip");
    let export = Design::template()
        .unwrap()
        .review()
        .unwrap()
        .build()
        .unwrap();
    let make = |license: &str| {
        export.prepare_submission(
            "Author".into(),
            license.into(),
            ">=1.6.8".into(),
            "First release".into(),
        )
    };
    assert!(make("").is_err());
    let packet = make("MIT").unwrap();
    let digest = packet.confirmation().unwrap();
    assert_eq!(packet.review()["sha256"], export.digest());
    assert!(make("CC0-1.0").unwrap().save_new(&path, &digest).is_err());
    assert!(!path.exists());
    packet.save_new(&path, &digest).unwrap();
    assert!(packet.save_new(&path, &digest).is_err());
    let mut zip = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    let mut bytes = Vec::new();
    zip.by_name("package.irori-pack.zip")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(crate::crypto::sha256_hex(&bytes), export.digest());
}

#[test]
fn region_choices_roundtrip_without_private_shelf_ids() {
    let mut design = Design::template().unwrap();
    let (page, home) = crate::regions::example_regions(true).unwrap();
    let m: crate::PackManifest =
        serde_json::from_str(include_str!("../../../examples/cinema/manifest.json")).unwrap();
    let layout = crate::layout::DesktopLayout::from_config(m.desktop.as_ref().unwrap());
    design.draft.desktop.overlay = layout.overlay;
    design.draft.desktop.transitions = layout.transitions;
    design.draft.desktop.game_page = Some(page);
    design.draft.screen.home = Some(home);
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("studio.irori-draft");
    design.save_new(&output).unwrap();
    let loaded = Design::load(&output, false).unwrap();
    assert_eq!(design, loaded);
    let export = loaded.review().unwrap().build().unwrap();
    export.test_locally().unwrap();
    let m = export.manifest();
    assert_eq!(
        crate::regions::Page::read(m.desktop.as_ref().unwrap()).unwrap(),
        Some(page)
    );
    assert_eq!(
        crate::regions::Home::read(m.bigpicture.as_ref().unwrap()).unwrap(),
        Some(home)
    );
    assert!(m.bigpicture.as_ref().unwrap().shelves.is_none());
    let after = crate::layout::DesktopLayout::from_config(m.desktop.as_ref().unwrap());
    assert_eq!(after.overlay, layout.overlay);
    assert_eq!(after.transitions, layout.transitions);
    design.draft.scope = Scope::Desktop;
    let before = design.review().unwrap().preview().unwrap();
    design.draft.desktop.game_page = Some(crate::regions::example_regions(false).unwrap().0);
    let after = design.review().unwrap().preview().unwrap();
    assert!(before != after);
}
