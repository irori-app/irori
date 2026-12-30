use super::*;
use crate::{PackManifest, ValidationProfile, layout::DesktopLayout};
use irori_settings_schema::settings::PackLayoutPrefs;
use serde_json::json;

fn example(compact: bool) -> PackManifest {
    let bytes: &[u8] = if compact {
        include_bytes!("../examples/compact/manifest.json")
    } else {
        include_bytes!("../examples/cinema/manifest.json")
    };
    PackManifest::parse_bytes_with_profile(bytes, ValidationProfile::HubStrict, None, None).unwrap()
}

#[test]
fn opt_in_keeps_the_native_page_for_both_new_and_old_users() {
    for compact in [true, false] {
        let m = example(compact);
        let hints = DesktopLayout::from_config(m.desktop.as_ref().unwrap());
        for prefs in [PackLayoutPrefs::FOLLOW, serde_json::from_str("{}").unwrap()] {
            assert!(hints.permitted(prefs).game_page.is_none());
            let mut enabled = prefs;
            enabled.game_page = true;
            let mut p = hints.permitted(enabled).game_page.unwrap();
            assert_eq!(p.header == Header::Compact, compact);
            assert_eq!(p.banner, !compact);
            assert!(!p.tracks(48.).0);
            assert!(p.tracks(100.).0);
            assert!(p.tracks(220.).1 <= 32.);
            let orig = p;
            assert!(p.reorder(0, 3));
            assert!(p.reorder(3, 0));
            assert_eq!(p, orig);
            assert!(!p.reorder(0, usize::MAX));
        }
    }
}

#[test]
fn malformed_regions_fall_back_atomically_and_do_not_change_other_data() {
    for (key, value) in [
        ("stack_below_rem", json!(50)),
        ("version", json!(2)),
        ("inspector_percent", json!(75)),
        ("script", json!("bad")),
        ("regions", json!([{"block":"media"}])),
        (
            "regions",
            json!([{"block":"media"},{"block":"media"},{"block":"achievements"},{"block":"information"}]),
        ),
        (
            "regions",
            json!([{"block":"media"},{"block":"extensions"},{"block":"achievements"},{"block":"information","hidden":true}]),
        ),
    ] {
        let mut m = example(false);
        let d = m.desktop.as_mut().unwrap();
        d.extra.get_mut("game_page").unwrap()[key] = value;
        let before = d.clone();
        let mut report = vec![];
        diagnose(d, &mut report);
        assert_eq!(report.len(), 1);
        assert!(DesktopLayout::from_config(d).game_page.is_none());
        assert_eq!(&before, d);
        m.validate_for_profile(ValidationProfile::HubStrict)
            .unwrap();
        m.extra
            .insert("requires_features".into(), json!(["desktop.game_page"]));
        assert!(
            m.validate_for_profile(ValidationProfile::HubStrict)
                .is_err()
        );
    }
}

#[test]
fn native_examples_survive_offline_build_and_clean_install() {
    use crate::cli::{
        PackBuildOptions, PackCheckOptions, PackNewOptions, handle_pack_build, handle_pack_check,
        handle_pack_new,
    };
    for name in ["cinema", "compact"] {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join(name);
        let zip = root.path().join(format!("{name}.irori-pack.zip"));
        let new = handle_pack_new(&PackNewOptions {
            dir: dir.clone(),
            name: Some(name.into()),
            author: Some("Irori".into()),
            id: Some(format!("community.{name}")),
        })
        .unwrap();
        assert_eq!(new.exit_code, 0, "{}", new.stderr);
        let sample = example(name == "compact");
        std::fs::write(
            dir.join("manifest.json"),
            serde_json::to_vec_pretty(&sample).unwrap(),
        )
        .unwrap();
        let check = handle_pack_check(&PackCheckOptions {
            target: dir.clone(),
            fix: false,
            hub: true,
            json: false,
        })
        .unwrap();
        assert_eq!(check.exit_code, 0, "{}", check.stderr);
        let build = handle_pack_build(&PackBuildOptions {
            source_dir: dir,
            output: Some(zip.clone()),
        })
        .unwrap();
        assert_eq!(build.exit_code, 0, "{}", build.stderr);
        let service = crate::PacksService::new(root.path().join("clean"));
        let pack = service.install_zip(&zip).unwrap();
        assert_eq!(pack.manifest.desktop, sample.desktop);
    }
}

#[test]
fn home_requires_a_visible_native_row_and_unique_groups() {
    let m = example(false);
    let bp = m.bigpicture.unwrap();
    let mut home = Home::read(&bp).unwrap().unwrap();
    assert_eq!(home.rows[0].shelf, Shelf::ContinuePlaying);
    assert!(home.reorder(1, 0));
    assert_eq!(home.rows[0].shelf, Shelf::Installed);
    assert!(!home.reorder(0, usize::MAX));
    home.rows[0].hidden = true;
    assert!(home.validate().is_err());
    home.rows[0].hidden = false;
    home.rows[1] = home.rows[0];
    assert!(home.validate().is_err());
}

#[test]
fn overlay_style_and_transitions_are_independent_opt_ins() {
    let m = example(false);
    let layout = DesktopLayout::from_config(m.desktop.as_ref().unwrap());
    for mut p in [PackLayoutPrefs::FOLLOW, serde_json::from_str("{}").unwrap()] {
        let original = layout.permitted(p);
        assert!(original.overlay.is_none() && original.transitions.is_none());
        p.overlay_style = true;
        let styled = layout.permitted(p);
        assert_eq!(styled.overlay.unwrap().accent, [239, 147, 106]);
        assert!(styled.transitions.is_none());
        p.transitions = true;
        p.overlay_style = false;
        let animated = layout.permitted(p);
        assert!(animated.overlay.is_none());
        assert_eq!(
            animated.transitions.unwrap().focus,
            crate::drawer::Effect::Tint
        );
    }
}

#[test]
fn malformed_drawer_requests_fail_per_feature_and_do_not_rewrite_the_pack() {
    for (feature, key, value) in [
        ("overlay", "accent", json!("#ffffff00")),
        ("overlay", "accent", json!("#😁00")),
        ("overlay", "radius_rem", json!(1)),
        ("overlay", "typography_scale", json!(0.7)),
        ("overlay", "version", json!(0)),
        ("overlay", "hide_resume", json!(true)),
        ("transitions", "content", json!("loop")),
        ("transitions", "duration_ms", json!(3000)),
        ("transitions", "version", json!(2)),
    ] {
        let mut m = example(true);
        let d = m.desktop.as_mut().unwrap();
        d.extra.get_mut(feature).unwrap()[key] = value;
        let before = d.clone();
        let mut report = vec![];
        crate::drawer::diagnose(d, &mut report);
        let path = format!("desktop.{feature}");
        assert_eq!(report.len(), 1);
        assert_eq!(report[0].field_path, path);
        let layout = DesktopLayout::from_config(d);
        assert_eq!(layout.overlay.is_none(), feature == "overlay");
        assert_eq!(layout.transitions.is_none(), feature == "transitions");
        assert!(layout.game_page.is_some());
        assert_eq!(&before, d);
        m.validate_for_profile(ValidationProfile::HubStrict)
            .unwrap();
        m.extra.insert("requires_features".into(), json!([path]));
        assert!(
            m.validate_for_profile(ValidationProfile::HubStrict)
                .is_err()
        );
    }
}
