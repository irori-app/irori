use super::*;
#[test]
fn applying_a_whole_theme_preserves_unsupplied_resources_and_scene_switches() {
    let mut p = ThemeProfile::capture(String::new(), &Default::default());
    p.slots.primary_pack = Some("old".into());
    p.slots.icon_pack = Some("pinned".into());
    let old = p.clone();
    let flags = PackAssetFlags {
        has_desktop_theme: true,
        has_icons: true,
        ..Default::default()
    };
    set(&mut p, "new", &flags, Some(Slot::Desktop));
    assert_eq!(p.slots.effective_icon_pack(), Some("pinned"));
    set(&mut p, "new", &flags, None);
    assert_eq!(p.slots.effective_icon_pack(), Some("new"));
    assert_eq!(p.slots.effective_bigpicture_pack(), Some("old"));
    assert_eq!(p.slots.effective_glyph_pack(), Some("old"));
    assert_eq!(p.scenes, old.scenes);
    set(&mut p, PackSlotsPrefs::BUILTIN, &Default::default(), None);
    assert!(p.slots.is_empty());
}
