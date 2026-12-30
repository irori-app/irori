use std::io::Cursor;

use irori_settings_schema::controller_prefs::{ConfirmButton, ControllerPrefs, GlyphStyle};

use super::*;

const CLEAN_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/></svg>"#;
const ALT_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><rect x="4" y="4" width="16" height="16"/></svg>"#;
const THIRD_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path d="M4 12h16"/></svg>"#;

fn small_png() -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(32, 32, image::Rgba([255, 255, 255, 255]));
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

#[test]
fn supports_all_eight_families_and_ps5_to_playstation_to_generic_inheritance() {
    for (name, expected) in [
        ("xbox", GlyphFamily::Xbox),
        ("playstation", GlyphFamily::PlayStation),
        ("playstation4", GlyphFamily::PlayStation4),
        ("playstation5", GlyphFamily::PlayStation5),
        ("nintendo", GlyphFamily::Nintendo),
        ("steam_controller", GlyphFamily::SteamController),
        ("steam_deck", GlyphFamily::SteamDeck),
        ("generic", GlyphFamily::Generic),
        ("keyboard", GlyphFamily::Keyboard),
    ] {
        assert_eq!(GlyphFamily::parse(name), Some(expected));
        assert_eq!(expected.id(), name);
    }
    assert_eq!(
        GlyphFamily::from_controller_kind(ControllerKind::SteamController),
        GlyphFamily::SteamController
    );
    assert_eq!(
        GlyphFamily::SteamController.default_parent(),
        Some(GlyphFamily::Xbox)
    );

    let mut cache = GlyphPackCache::new("community.glyphs");
    // PS5 overrides Select ("create"), PlayStation provides South ("cross"),
    // Generic provides Guide ("guide").
    cache
        .insert_svg(GlyphFamily::PlayStation5, "create", CLEAN_SVG)
        .unwrap();
    cache
        .insert_svg(GlyphFamily::PlayStation, "cross", ALT_SVG)
        .unwrap();
    cache
        .insert_svg(GlyphFamily::Generic, "guide", THIRD_SVG)
        .unwrap();
    cache
        .insert_svg(GlyphFamily::Keyboard, "enter", CLEAN_SVG)
        .unwrap();

    assert_eq!(
        cache.inheritance_chain(GlyphFamily::PlayStation5),
        vec![
            GlyphFamily::PlayStation5,
            GlyphFamily::PlayStation,
            GlyphFamily::Generic,
        ]
    );

    // PS5 resolves its own Create button directly.
    let select = cache
        .resolve_button(GlyphFamily::PlayStation5, PadButton::Select)
        .unwrap();
    assert_eq!(select.family, GlyphFamily::PlayStation5);
    assert_eq!(select.button_key, "create");

    // PS5 inherits Cross from PlayStation.
    let south = cache
        .resolve_button(GlyphFamily::PlayStation5, PadButton::South)
        .unwrap();
    assert_eq!(south.family, GlyphFamily::PlayStation);
    assert_eq!(south.button_key, "cross");

    // PS5 falls back through PlayStation to Generic for Guide.
    let guide = cache
        .resolve_button(GlyphFamily::PlayStation5, PadButton::Guide)
        .unwrap();
    assert_eq!(guide.family, GlyphFamily::Generic);
    assert_eq!(guide.button_key, "guide");

    // Keyboard does NOT inherit controller Generic glyphs.
    assert!(cache.resolve_keyboard(GamepadInput::Confirm).is_some());
    assert!(cache.resolve_keyboard(GamepadInput::Guide).is_none());
}

#[test]
fn rejects_direct_and_indirect_inheritance_cycles_safely() {
    let mut cache = GlyphPackCache::new("community.cycles");

    // Self-loop rejected.
    assert!(
        cache
            .set_parent(GlyphFamily::PlayStation, Some(GlyphFamily::PlayStation))
            .is_err()
    );

    // 2-node cycle rejected (PlayStation5 -> PlayStation -> PlayStation5).
    assert!(
        cache
            .set_parent(GlyphFamily::PlayStation, Some(GlyphFamily::PlayStation5))
            .is_err()
    );

    // 3-node atomic cycle rejected without mutating existing graph.
    let before = cache.inheritance_chain(GlyphFamily::PlayStation5);
    assert!(
        cache
            .with_parents([
                (GlyphFamily::PlayStation5, Some(GlyphFamily::PlayStation)),
                (GlyphFamily::PlayStation, Some(GlyphFamily::Generic)),
                (GlyphFamily::Generic, Some(GlyphFamily::PlayStation5)),
            ])
            .is_err()
    );
    assert_eq!(cache.inheritance_chain(GlyphFamily::PlayStation5), before);
}

#[test]
fn respects_user_button_remappings_and_glyph_style_override() {
    let mut cache = GlyphPackCache::new("community.remaps");
    cache.insert_svg(GlyphFamily::Xbox, "a", CLEAN_SVG).unwrap();
    cache.insert_svg(GlyphFamily::Xbox, "b", ALT_SVG).unwrap();
    cache
        .insert_svg(GlyphFamily::PlayStation, "circle", THIRD_SVG)
        .unwrap();

    // Default Xbox: Confirm is South ("a").
    let default_map = ButtonMap::default();
    let confirm_default = cache
        .resolve_input(
            GamepadInput::Confirm,
            Some(ControllerKind::Xbox),
            &default_map,
        )
        .unwrap();
    assert_eq!(confirm_default.button_key, "a");

    // User swaps Confirm to East (Nintendo-style confirm on an Xbox pad):
    // Confirm must now resolve East ("b"), NOT South ("a")!
    let swapped_prefs = ControllerPrefs {
        confirm_button: ConfirmButton::East,
        ..Default::default()
    };
    let swapped_map = ButtonMap::from_prefs(&swapped_prefs);
    let confirm_swapped = cache
        .resolve_input(
            GamepadInput::Confirm,
            Some(ControllerKind::Xbox),
            &swapped_map,
        )
        .unwrap();
    assert_eq!(confirm_swapped.family, GlyphFamily::Xbox);
    assert_eq!(confirm_swapped.button_key, "b");

    // User forces PlayStation glyph display on an Xbox controller with East confirm:
    // resolves PlayStation's Circle glyph!
    let forced_ps_prefs = ControllerPrefs {
        confirm_button: ConfirmButton::East,
        glyphs: GlyphStyle::PlayStation,
        ..Default::default()
    };
    let forced_ps_map = ButtonMap::from_prefs(&forced_ps_prefs);
    let confirm_ps = cache
        .resolve_input(
            GamepadInput::Confirm,
            Some(ControllerKind::Xbox),
            &forced_ps_map,
        )
        .unwrap();
    assert_eq!(confirm_ps.family, GlyphFamily::PlayStation);
    assert_eq!(confirm_ps.button_key, "circle");
}

#[tokio::test]
async fn enforces_svg_guard_and_raster_limits_on_insert_and_pack_dir_load() {
    let mut cache = GlyphPackCache::new("community.guard");
    // Script, XXE DOCTYPE, <text>, and external image references must all fail.
    for bad in [
        br#"<svg viewBox="0 0 24 24"><script>alert(1)</script></svg>"#.as_slice(),
        br#"<!DOCTYPE svg [<!ENTITY x SYSTEM "file:///etc/passwd">]><svg viewBox="0 0 24 24"><path d="M0 0"/></svg>"#,
        br#"<svg viewBox="0 0 24 24"><text x="0" y="10">A</text></svg>"#,
        br#"<svg viewBox="0 0 24 24"><image href="https://evil.test/a.png"/></svg>"#,
        br#"<svg width="512" height="512" viewBox="0 0 512 512"><path d="M0 0"/></svg>"#,
    ] {
        assert!(cache.insert_svg(GlyphFamily::Xbox, "a", bad).is_err());
    }
    assert!(cache.is_empty());

    // Valid directory with SVG + PNG loads cleanly; malicious SVG fails load.
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::create_dir_all(dir.join("glyphs/xbox")).unwrap();
    std::fs::create_dir_all(dir.join("glyphs/playstation")).unwrap();
    std::fs::write(dir.join("glyphs/xbox/a.svg"), CLEAN_SVG).unwrap();
    std::fs::write(dir.join("glyphs/playstation/cross.png"), small_png()).unwrap();

    let loaded = GlyphPackCache::load_from_pack_dir("community.ok", dir)
        .await
        .unwrap();
    assert_eq!(loaded.len(), 2);
    assert_eq!(
        loaded
            .resolve_button(GlyphFamily::Xbox, PadButton::South)
            .unwrap()
            .format,
        GlyphAssetFormat::Svg
    );
    assert_eq!(
        loaded
            .resolve_button(GlyphFamily::PlayStation5, PadButton::South)
            .unwrap()
            .format,
        GlyphAssetFormat::Png
    );

    // Injecting a forbidden SVG causes load_from_pack_dir to reject.
    std::fs::write(
        dir.join("glyphs/xbox/b.svg"),
        br#"<svg viewBox="0 0 24 24"><script>bad()</script></svg>"#,
    )
    .unwrap();
    assert!(
        GlyphPackCache::load_from_pack_dir("community.bad", dir)
            .await
            .is_err()
    );
}
