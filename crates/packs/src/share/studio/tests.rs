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
        ("/version", json!(3)),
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

#[test]
fn old_project_migrates_in_copy_and_unknown_private_data_cannot_leak() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("old.irori-draft");
    let new = dir.path().join("new.irori-draft");
    let original = Design::template().unwrap();
    let bytes = serde_json::to_vec(&json!({
        "version":1, "draft":original.draft,"controls":{}, "files":[], "allow_remix":false,
        "future_control":{"secret":"not for export"}
    }))
    .unwrap();
    fs::write(&old, &bytes).unwrap();
    let mut project = Design::load(&old, false).unwrap();
    assert!(project.save_new(&old).is_err());
    project.save_new(&new).unwrap();
    assert_eq!(fs::read(&old).unwrap(), bytes);
    assert_eq!(Design::load(&new, false).unwrap(), project);
    assert_eq!(project.exclusions(), ["future_control"]);
    assert!(project.review().is_err());
    let mut doc: serde_json::Value = serde_json::from_slice(&fs::read(&new).unwrap()).unwrap();
    doc["scenes"]["desktop.game"] = json!({"composition":{"version":77, "script":"never"}});
    fs::write(&new, doc.to_string()).unwrap();
    project = Design::load(&new, false).unwrap();
    assert!(project.scenes.is_empty());
    assert_eq!(project.exclusions().len(), 2);
    let mut session = Session::new(project);
    assert!(session.change(Design::drop_optional_data));
    let review = session.current().review().unwrap();
    assert!(
        !serde_json::to_string(review.manifest())
            .unwrap()
            .contains("secret")
    );
    assert!(session.step(false));
    assert!(session.current().review().is_err());
}

#[test]
fn selection_and_layout_survive_draft_export_install_and_authorized_copy() {
    use crate::scenes::{Compiled, Preset};
    use crate::surfaces::Template;
    let dir = tempfile::tempdir().unwrap();
    let draft = dir.path().join("saved.irori-draft");
    let mut session = Session::new(Design::template().unwrap());
    let scene = Preset::Compact.scene(Template::Game);
    assert!(session.change(|d| {
        d.allow_remix = true;
        d.draft.desktop.game_page = Some(crate::regions::example_regions(true).unwrap().0);
        d.scenes_mut().insert("desktop.game".into(), scene);
    }));
    let before = session.current().scenes.clone();
    assert!(session.change(|d| {
        let doc = d
            .scenes_mut()
            .get_mut("desktop.game")
            .unwrap()
            .composition
            .as_mut()
            .unwrap();
        doc.root.find_mut("rail").unwrap().style.width_percent = Some(35);
        doc.root.children.reverse();
    }));
    assert!(session.step(false));
    assert_eq!(session.current().scenes, before);
    assert!(session.step(true));
    session.current().save_new(&draft).unwrap();
    let loaded = Design::load(&draft, false).unwrap();
    assert_eq!(&loaded, session.current());
    let archive = loaded.review().unwrap().build().unwrap();
    archive.test_locally().unwrap();
    let m = archive.manifest();
    assert_eq!(Design::copy(m).unwrap().scenes, loaded.scenes);
    let mut errors = Vec::new();
    let compiled = Compiled::read(m, &mut errors);
    assert!(errors.is_empty());
    let scene = &compiled.0["desktop.game"];
    let root = scene.root.as_ref().unwrap();
    assert_eq!(root.children.last().unwrap().id, "rail");
    assert_eq!(root.find("rail").unwrap().style.width_percent, Some(35));
    assert!(
        scene
            .motion
            .as_ref()
            .unwrap()
            .rule("cover", crate::scenes::motion::Event::Select)
            .is_some()
    );
    assert!(
        crate::regions::Page::read(m.desktop.as_ref().unwrap())
            .unwrap()
            .is_some()
    );
}

#[test]
fn reject_damaged_scene_drafts_without_touching_the_source() {
    use crate::{scenes::Preset, surfaces::Template};

    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("original.irori-draft");
    let copy = dir.path().join("broken.irori-draft");
    let mut good = Design::template().unwrap();
    let scene = Preset::Compact.scene(Template::Game);
    good.scenes_mut().insert("desktop.game".into(), scene);
    good.save_new(&source).unwrap();
    let bytes = fs::read(&source).unwrap();
    let complete: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let reject = |bytes: &[u8]| {
        fs::write(&copy, bytes).unwrap();
        for media in [true, false] {
            assert!(Design::load(&copy, media).is_err());
        }
        assert_eq!(fs::read(&copy).unwrap(), bytes);
    };
    let end = bytes.iter().rposition(|&b| b == b'}').unwrap();
    for n in [0, 1, bytes.len() / 2, end] {
        reject(&bytes[..n]);
    }
    for invalid in [json!(-1), json!(6), json!("NaN"), json!(1e200)] {
        let mut doc = complete.clone();
        doc["scenes"]["desktop.game"]["composition"]["root"]["style"]["gap"] = invalid;
        reject(&serde_json::to_vec(&doc).unwrap());
    }
    let mut missing = complete;
    missing["scenes"]["desktop.game"]["composition"]["root"]["children"][0] =
        json!({"kind":"instance","id":"rail","component":"missing"});
    reject(&serde_json::to_vec(&missing).unwrap());
    let error = Design::load(&copy, false).unwrap_err();
    assert!(
        format!("{error:#}").contains("missing component missing"),
        "{error:#}"
    );
    // A sparse file must fail the size check before JSON parsing.
    fs::File::create(&copy)
        .unwrap()
        .set_len(12 * 1024 * 1024 + 1)
        .unwrap();
    let error = Design::load(&copy, false).unwrap_err();
    assert!(
        format!("{error:#}").contains("exceeding limit"),
        "{error:#}"
    );
    assert_eq!(fs::read(&source).unwrap(), bytes);
    assert_eq!(Design::load(&source, false).unwrap(), good);
}

#[test]
fn a_legacy_manifest_cannot_opt_in_via_an_unknown_field() {
    let a = Design::template().unwrap().review().unwrap();
    let mut m = a.manifest().clone();
    m.extra.insert("allow_remix".into(), json!(true));
    m.manifest_version = 1;
    assert!(
        Design::copy(&m).is_err(),
        "a v1 extra field was treated as permission"
    );
}

#[test]
fn published_desktop_scales_apply_only_to_the_selected_manifest() {
    let mut d = Design::template().unwrap();
    d.draft.scope = Scope::Desktop;
    for (target, name) in [
        (Target::Sidebar, "Rail"),
        (Target::Opacity, "Glass"),
        (Target::Border, "Border"),
        (Target::Typography, "Text"),
    ] {
        d.controls.insert(target, name.to_string());
    }
    let review = d.review().unwrap();
    let fields = &review.manifest.options.as_ref().unwrap().fields;
    assert_eq!(fields.len(), 4);
    let mut selected = Selection::default();
    for field in fields {
        let value = match field.target {
            Target::Sidebar => serde_json::json!("wide"),
            Target::Typography => serde_json::json!(120),
            Target::Opacity => serde_json::json!(65),
            Target::Border => serde_json::json!(150),
            _ => unreachable!(),
        };
        assert!(selected.set(field, Some(serde_json::json!(999))).is_err());
        selected.set(field, Some(value)).unwrap();
    }
    let mut applied = review.manifest.clone();
    crate::options::apply(&mut applied, &selected);
    assert!(applied.bigpicture.is_none());
    let desktop = applied.desktop.unwrap();
    assert_eq!(desktop.sidebar.unwrap().style.as_deref(), Some("wide"));
    assert_eq!(desktop.glass.unwrap().opacity, Some(0.65));
    let geometry = desktop.geometry.unwrap();
    assert_eq!(geometry.typography_scale, Some(1.2));
    assert_eq!(geometry.border_width, Some(1.5));
    let mut reset = review.manifest.clone();
    crate::options::apply(&mut reset, &Selection::default());
    assert_eq!(reset, review.manifest);
    review.build().unwrap().test_locally().unwrap();
}

#[test]
fn session_dirty_tracking_is_exact_across_edit_undo_redo_and_save() {
    let mut session = Session::new(Design::template().unwrap());
    assert!(!session.is_dirty());
    assert_eq!(session.revision(), 0);
    assert!(session.change(|d| d.draft.desktop.radius = 14.));
    assert!(session.is_dirty());
    assert_eq!(session.revision(), 1);
    assert!(session.step(false));
    assert!(!session.is_dirty());
    assert_eq!(session.revision(), 0);
    assert!(session.step(true));
    assert!(session.is_dirty());
    session.mark_saved();
    assert!(!session.is_dirty());
    assert!(session.change(|d| d.draft.desktop.lift = 5.));
    assert!(session.is_dirty());
    assert!(session.step(false));
    assert!(!session.is_dirty());
}

#[test]
fn v2_code_theme_scenes_survive_copy_draft_save_and_export() {
    use crate::scenes::Compiled;
    let base = Design::template().unwrap().review().unwrap();
    let mut manifest = base.manifest().clone();
    manifest.extra.insert("allow_remix".into(), json!(true));
    manifest.extra.insert(
        "scenes".into(),
        json!({
            "desktop.library": {
                "composition": {
                    "version": 2,
                    "state": {
                        "compact": { "type": "bool", "default": false }
                    },
                    "root": {
                        "id": "lib-root",
                        "kind": "stack",
                        "children": [
                            { "id": "lib-grid", "kind": "virtual_grid" },
                            { "id": "all-trigger", "kind": "all_games_trigger" }
                        ]
                    }
                }
            }
        }),
    );

    let mut copied = Design::copy(&manifest).unwrap();
    assert!(copied.has_v2_scenes());
    assert_eq!(copied.v2_scene_ids(), vec!["desktop.library"]);
    copied.draft.name = "Aurora Code".into();
    copied.draft.desktop.typography = 1.15;

    let dir = tempfile::tempdir().unwrap();
    let draft_path = dir.path().join("code-theme.irori-draft");
    copied.save_new(&draft_path).unwrap();
    let reloaded = Design::load(&draft_path, false).unwrap();
    assert!(reloaded.has_v2_scenes());
    assert_eq!(reloaded.v2_scene_ids(), vec!["desktop.library"]);

    let exported = reloaded.review().unwrap();
    let mut diagnostics = Vec::new();
    let compiled = Compiled::read(exported.manifest(), &mut diagnostics);
    assert!(
        diagnostics.is_empty(),
        "unexpected diagnostics: {diagnostics:?}"
    );
    let prepared = compiled
        .0
        .get("desktop.library")
        .expect("v2 desktop.library scene preserved");
    assert!(prepared.v2.is_some());
}
