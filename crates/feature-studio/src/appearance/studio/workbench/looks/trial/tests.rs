use super::*;
#[test]
fn bundled_editions_install_every_desktop_surface_and_keep_the_originals() {
    let tmp = tempfile::tempdir().unwrap();
    let service = PacksService::new(tmp.path().join("packs"));
    for n in 0..3 {
        let d = market::edition(n).unwrap();
        let expected: Vec<_> = irori_packs::surfaces::EDITABLE
            .iter()
            .map(|&(id, _)| id)
            .filter(|id| id.starts_with("desktop."))
            .collect();
        assert_eq!(
            d.scenes.keys().map(String::as_str).collect::<Vec<_>>(),
            expected
        );
        assert_eq!(d.draft.scope, Scope::Desktop);
        assert!(d.allow_remix);
        assert_ne!(
            install(d.clone(), &service).unwrap(),
            install(d, &service).unwrap()
        );
    }
    assert_eq!(service.inventory().entries().len(), 6);
}

#[test]
fn repeated_studio_install_preserves_the_first_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let service = PacksService::new(tmp.path().join("packs"));
    let mut design = Design::starter(Preset::Cinema).unwrap();
    let first = install(design.clone(), &service).unwrap();
    design.draft.desktop.seed = palette(2).unwrap();
    let second = install(design, &service).unwrap();
    assert_ne!(first, second);
    assert_eq!(service.inventory().entries().len(), 2);
}
