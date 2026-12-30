use irori_packs::{PackManifest, PacksService};

#[test]
fn existing_v1_short_ids_remain_readable_but_are_not_publishable() {
    let tmp = tempfile::tempdir().unwrap();
    let service = PacksService::new(tmp.path().into());
    for (id, version) in [("midnight", 1), ("modern", 2)] {
        let dir = tmp.path().join(id);
        std::fs::create_dir(&dir).unwrap();
        let raw = format!(
            r#"{{"manifest_version":{version},"id":"{id}","name":"Theme","version":"1.0","targets":["desktop"]}}"#
        );
        std::fs::write(dir.join("manifest.json"), &raw).unwrap();
        assert!(PackManifest::parse_bytes(raw.as_bytes()).is_err());
    }
    let packs = service.list_installed();
    assert_eq!(packs.len(), 1);
    assert_eq!(packs[0].manifest.id, "midnight");
    assert_eq!(service.get_installed("midnight").as_ref(), packs.first());
    assert!(service.get_installed("modern").is_none());
}
