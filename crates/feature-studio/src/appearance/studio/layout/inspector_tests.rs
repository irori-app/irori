use super::*;

#[test]
fn inspector_presets_round_trip_with_bounded_edits_and_history() {
    for preset in [Preset::Cinema, Preset::Compact, Preset::Showcase] {
        let mut design = desktop_project(Design::template().unwrap());
        let page = preset.build().unwrap();
        design.draft.desktop.game_page = Some(page);
        assert!(preset_matches(preset, &design.draft, &Pages::default()));
        assert!(!page.tracks(60.).0);
        assert!(page.tracks(120.).0);
        let mut session = Session::new(design.clone());
        assert!(session.change(|d| Field::Banner.apply(&mut d.draft, true)));
        assert!(session.step(false));
        assert_eq!(session.current(), &design);
        assert!(session.step(true));
        assert_ne!(session.current(), &design);
        for forward in [false, true] {
            for _ in 0..50 {
                for field in [Field::Column, Field::Stack, Field::Align] {
                    field.apply(&mut design.draft, forward);
                }
            }
            let page = design.draft.desktop.game_page.unwrap();
            page.validate().unwrap();
            assert_eq!(
                (page.inspector_percent, page.stack_below_rem),
                if forward { (40, 95) } else { (25, 62) }
            );
        }
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("layout.irori-project.json");
        design.save_new(&path).unwrap();
        assert_eq!(Design::load(&path, false).unwrap(), design);
        let (zip, _) = design.review().unwrap().build_with_preview().unwrap();
        let m = zip.manifest();
        assert_eq!(
            GamePage::read(m.desktop.as_ref().unwrap()).unwrap(),
            design.draft.desktop.game_page
        );
        assert!(m.bigpicture.is_none());
    }
}
