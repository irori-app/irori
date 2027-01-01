use super::*;
use serde_json::{Value, json};
use std::fs;
const GAME: &str = "desktop.game";
const ID: &str = "community.aurora";

fn installed(dir: &Path) -> PacksService {
    let dest = dir.join("packs").join(ID);
    fs::create_dir_all(&dest).unwrap();
    fs::write(
        dest.join("manifest.json"),
        include_bytes!("../../../examples/aurora/manifest.json"),
    )
    .unwrap();
    PacksService::new(dir.join("packs"))
}

fn local() -> ThemeProfile {
    let mut p = ThemeProfile::capture("owner@example.com".into(), &UiPrefs::default());
    p.theme_name = "/home/owner/private.png".into();
    p.screen_theme = "api_token".into();
    p.screen_shelves = Some(vec!["steam_user_17".into()]);
    p.slots.primary_pack = Some(ID.into());
    p.slots.sound_pack = Some("local.private".into());
    p.slots.icon_pack = Some("removed.private".into());
    p.accent = "#3ab14c".into();
    p.scenes.update(GAME, |c| {
        c.layout = true;
        c.motion = false;
        c.intensity = Some(45);
    });
    p.scenes.update("protected.unsafe", |c| c.layout = true);
    std::sync::Arc::make_mut(&mut p.slots.theme_overrides)
        .entry(ID.into())
        .or_default()
        .insert(1, json!({"private":"credential"}));
    p
}

#[test]
fn review_reopens_offline_without_local_names_permissions_or_unsupported_files() {
    let dir = tempfile::tempdir().unwrap();
    let service = installed(dir.path());
    let look = local();
    let ready = Review::export(&service, &look, &[GAME]).unwrap();
    assert_eq!(ready.sources.len(), 1);
    let item = &ready.sources[0];
    assert_eq!(item.id, ID);
    assert_eq!(item.license.as_deref(), Some("MIT"));
    assert!(item.bytes > 64 && item.available);
    assert_eq!(ready.excluded, 2);
    let path = dir.path().join("look.irori-profile.json");
    ready.save_new(&path).unwrap();
    assert!(ready.save_new(&path).is_err());
    let bytes = fs::read_to_string(&path).unwrap();
    for private in [
        "owner",
        "credential",
        "private",
        "api_token",
        "user_17",
        "protected",
        "permission",
        "/home/",
    ] {
        assert!(!bytes.contains(private), "{private}");
    }
    let other = tempfile::tempdir().unwrap();
    let receiver = installed(other.path());
    let loaded = Review::open(&receiver, &path, &[GAME]).unwrap();
    assert!(!loaded.can_save());
    assert_eq!(loaded.profile.accent, look.accent);
    assert_eq!(loaded.profile.scenes.get(GAME), look.scenes.get(GAME));
    assert_eq!(loaded.profile.slots.effective_desktop_pack(), Some(ID));
    assert!(loaded.profile.slots.theme_overrides.contains_key(ID));
    assert_eq!(loaded.profile.slots.effective_sound_pack(), None);
    assert!(loaded.profile.name.is_empty());
    assert_eq!(local(), look);
    let missing = PacksService::new(other.path().join("empty"));
    let loaded = Review::open(&missing, &path, &[GAME]).unwrap();
    assert!(!loaded.sources[0].available);
    assert!(loaded.profile.referenced_packs().next().is_none());
    assert!(
        Slot::ALL
            .into_iter()
            .all(|slot| slot.effective(&loaded.profile.slots).is_none())
    );
    assert!(loaded.profile.slots.theme_overrides.is_empty());
}

#[test]
fn reject_private_extensions_invalid_indices_wrong_schema_and_unreviewed_screens() {
    let dir = tempfile::tempdir().unwrap();
    let service = installed(dir.path());
    let data = Review::export(&service, &local(), &[GAME])
        .unwrap()
        .data
        .unwrap();
    assert!(Review::decode(&service, &data, &[]).is_err());
    assert!(Review::decode(&service, &vec![b' '; LIMIT + 1], &[GAME]).is_err());
    let original: Value = serde_json::from_slice(&data).unwrap();
    for (key, value) in [
        ("/version", json!(2)),
        ("/accent", json!(0x1000000u32)),
        ("/slots/2", json!(99)),
        ("/sources/0/id", json!("../escape")),
        ("/sources/0/license", json!("/home/name")),
        ("/sources/0/schema", json!(999)),
        ("/sources/0/values/0", json!(-77)),
        ("/scenes/desktop.game/intensity", json!(101)),
    ] {
        let mut next = original.clone();
        *next.pointer_mut(key).unwrap() = value;
        assert!(
            Review::decode(&service, &serde_json::to_vec(&next).unwrap(), &[GAME]).is_err(),
            "{key}"
        );
    }
    for key in ["/layout", "/scenes/desktop.game", "/sources/0", ""] {
        let mut next = original.clone();
        next.pointer_mut(key).unwrap()["permission"] = json!("execute");
        assert!(Review::decode(&service, &serde_json::to_vec(&next).unwrap(), &[GAME]).is_err());
    }
}

#[test]
fn mixed_profile_survives_restart_without_changing_exportable_manifests_or_assets() {
    use crate::{WallpaperSpec, composition::PackComposition, typeface::Request};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("packs");
    let service = PacksService::new(root.clone());
    let mut look = ThemeProfile::capture("Local mix".into(), &UiPrefs::default());
    for (name, slot) in [
        ("palette", Slot::Primary),
        ("font", Slot::Font),
        ("icons", Slot::Icon),
        ("wallpaper", Slot::Artwork),
        ("motion", Slot::Motion),
    ] {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples/resources")
            .join(name);
        let archive = tmp.path().join(format!("{name}.irori-pack.zip"));
        crate::build_pack_archive(&dir, &archive).unwrap();
        let installed = service.install_zip(&archive).unwrap();
        slot.set(&mut look.slots, Some(installed.manifest.id));
    }
    let p = tmp.path().join("Compacto.irori-pack.zip");
    let mut design = crate::share::studio::Design::starter(crate::scenes::Preset::Compact).unwrap();
    design.draft.name = "Compacto".into();
    design
        .review()
        .unwrap()
        .build()
        .unwrap()
        .save_new(&p)
        .unwrap();
    let layout = service.install_zip(&p).unwrap();
    Slot::Structure.set(&mut look.slots, Some(layout.manifest.id.clone()));
    let original = service.get_installed("community.argila").unwrap().manifest;
    let path = tmp.path().join("local.irori-profile.json");
    let export = Review::export(&service, &look, &[GAME]).unwrap();
    assert_eq!(export.sources.len(), 6);
    export.save_new(&path).unwrap();
    let data: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(data["version"], 2);
    assert_eq!(data["slots"].as_array().unwrap().len(), Slot::ALL.len());
    for key in ["slots", "excluded_slots"] {
        let mut bad = data.clone();
        bad[key].as_array_mut().unwrap().pop();
        assert!(Review::decode(&service, &serde_json::to_vec(&bad).unwrap(), &[GAME]).is_err());
    }
    let service = PacksService::new(root);
    let loaded = Review::open(&service, &path, &[GAME]).unwrap();
    assert_eq!(loaded.profile.slots, look.slots);
    let check = |slots: &PackSlotsPrefs| {
        PackComposition::saved(&service, slots)
            .get(Slot::Desktop)
            .unwrap()
    };
    let pack = check(&loaded.profile.slots);
    assert_eq!(pack.manifest, original);
    assert!(matches!(pack.typeface(false).unwrap(),Request::Builtin(ref value) if value=="serif"));
    let art = pack.background_source(false).unwrap();
    assert!(art.dir.ends_with("community.lago"));
    assert!(matches!(
        art.wallpaper(false).as_deref(),
        Some(WallpaperSpec::Gradient { .. })
    ));
    assert!(
        pack.background_source(true)
            .unwrap()
            .wallpaper(true)
            .is_none()
    );
    let mut choices = SceneChoices::default();
    choices.update(GAME, |choice| {
        choice.layout = true;
        choice.motion = true;
    });
    let comparison = pack.comparison_scenes(crate::PackTarget::Desktop, &choices);
    assert_eq!(
        comparison[GAME].prepare(GAME).unwrap(),
        pack.prepared_scenes().0[GAME]
    );
    choices.update(GAME, |choice| choice.motion = false);
    assert!(
        pack.comparison_scenes(crate::PackTarget::Desktop, &choices)[GAME]
            .motion
            .is_none()
    );
    choices.update(GAME, |choice| choice.layout = false);
    assert!(
        pack.comparison_scenes(crate::PackTarget::Desktop, &choices)
            .is_empty()
    );
    let compiled = pack.prepared_scenes();
    let screen = compiled.0.get(GAME).unwrap();
    assert!(screen.root.is_some());
    assert_eq!(screen.motion.as_ref().unwrap().rules[0].duration_ms, 180);
    let mut local = look.slots.clone();
    Slot::Desktop.set(&mut local, Some(BUILTIN.into()));
    let carrier = check(&local);
    assert!(carrier.manifest.seed.is_none() && carrier.matches_desktop(&local));
    assert!(matches!(
        carrier.typeface(false).unwrap(),
        Request::Builtin(_)
    ));
    Slot::Artwork.set(&mut local, Some(BUILTIN.into()));
    assert!(check(&local).background_source(false).is_none());
    service
        .uninstall_cleaning_slots("community.brisa", Some(&mut local))
        .unwrap();
    assert!(Slot::Motion.explicit(&local).is_none());
    let missing = Review::open(&service, &path, &[GAME]).unwrap();
    assert!(Slot::Motion.uses_builtin(&missing.profile.slots));
    let again = check(&missing.profile.slots).prepared_scenes();
    assert!(again.0[GAME].root.is_some() && again.0[GAME].motion.is_none());
    assert_eq!(Slot::Font.explicit(&local), Some("community.caderno"));
}
