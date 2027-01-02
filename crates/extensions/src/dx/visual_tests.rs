use super::*;
#[test]
fn every_visual_layout_round_trips_and_preserves_edits() {
    for layout in [Layout::Badge, Layout::Collection, Layout::Panel] {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("community.first");
        let r = Recipe {
            layout,
            title: "First play".into(),
            ..Default::default()
        };
        assert_eq!(r.preview(), vec!["Aurora", "Solstice"]);
        r.save_as(&p).unwrap();
        assert_eq!(Recipe::reopen(&p).unwrap(), Some(r.clone()));
        assert!(r.save_as(&p).is_err());
        let file = p.join("index.js");
        let mut js = std::fs::read_to_string(&file).unwrap();
        js.push_str("// my edit");
        std::fs::write(file, js).unwrap();
        assert_eq!(Recipe::reopen(&p).unwrap(), None);
    }
}
