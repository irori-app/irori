use serde_json::json;

use super::*;

#[test]
fn collection_links_name_the_game_slug_and_revision() {
    let link = "https://www.nexusmods.com/starfield/collections/dbkxzq";
    assert_eq!(
        parse_collection_url(link),
        Some(("starfield".into(), "dbkxzq".into(), None))
    );
    assert_eq!(
        parse_collection_url(
            "https://nexusmods.com/skyrimspecialedition/collections/ab-1/revisions/7?tab=mods"
        ),
        Some(("skyrimspecialedition".into(), "ab-1".into(), Some(7)))
    );
    assert_eq!(
        parse_collection_url("https://example.com/starfield/collections/x"),
        None
    );
    assert_eq!(
        parse_collection_url("https://www.nexusmods.com/starfield/mods/12"),
        None
    );
    assert_eq!(
        parse_collection_url("https://www.nexusmods.com/starfield/collections/a%2Fb"),
        None
    );
}

#[test]
fn a_search_page_reads_sizes_sent_as_text() -> Result<()> {
    let v = json!({ "data": { "collectionsV2": { "totalCount": 288, "nodes": [{
        "slug": "dbkxzq", "name": "Fox's", "summary": "s", "endorsements": 10,
        "totalDownloads": 481, "game": { "domainName": "starfield" },
        "user": { "name": "FloralFox" },
        "tileImage": { "url": "https://media.nexusmods.com/e/x.webp" },
        "latestPublishedRevision": { "revisionNumber": 4, "modCount": 27,
            "totalSize": "17485521583", "adultContent": false }
    }] } } });
    let page = parse_page(&v)?;
    assert_eq!(page.total, 288);
    let c = &page.items[0];
    assert_eq!((c.slug.as_str(), c.revision, c.mods), ("dbkxzq", 4, 27));
    assert_eq!(c.size_bytes, 17_485_521_583);
    assert_eq!(c.domain, "starfield");
    assert!(c.image.is_some() && !c.adult);
    Ok(())
}

#[test]
fn a_revision_lists_its_mod_files_and_skips_ones_without_a_file() -> Result<()> {
    let v = json!({ "data": { "collectionRevision": {
        "revisionNumber": 4, "downloadLink": "/v2/collections/1/revisions/2/download_link",
        "installationInfo": "Read me", "modCount": 2, "totalSize": "100",
        "collection": { "slug": "dbkxzq", "name": "Fox's" },
        "modFiles": [
            { "fileId": 788, "optional": true, "version": "1v1", "file": {
                "name": "Motion Blur", "fileId": 788, "modId": 290, "sizeInBytes": "7708",
                "mod": { "name": "Performance BOOST", "author": "vito", "modId": 290,
                         "game": { "domainName": "starfield" } } } },
            { "fileId": 9, "optional": false, "version": "1", "file": null }
        ] } } });
    let rev = parse_revision(&v)?;
    assert_eq!((rev.number, rev.summary.slug.as_str()), (4, "dbkxzq"));
    assert_eq!(rev.instructions, "Read me");
    let [m] = rev.mods.as_slice() else {
        panic!("one mod expected, got {:?}", rev.mods);
    };
    assert_eq!((m.mod_id, m.file_id, m.size_bytes), (290, 788, 7708));
    assert_eq!(m.domain, "starfield");
    assert!(m.optional);
    Ok(())
}

#[test]
fn a_missing_collection_is_an_error() {
    let v = json!({ "data": { "collectionRevision": null } });
    assert!(parse_revision(&v).is_err());
    let v = json!({ "errors": [{ "message": "NOT_FOUND" }] });
    assert!(parse_page(&v).is_err());
}

mod manifest_tests {
    use super::super::manifest::*;

    #[test]
    fn a_manifest_reads_sources_choices_rules_and_plugins() -> anyhow::Result<()> {
        let json = br#"{
            "info": { "name": "Fox's", "domainName": "starfield", "author": "F" },
            "mods": [
              { "name": "A", "version": "1.0", "optional": false, "phase": 1,
                "source": { "type": "nexus", "modId": 290, "fileId": "788",
                            "md5": "abc", "fileSize": 7708.0 },
                "choices": { "type": "fomod", "options": [ { "name": "Step",
                    "groups": [ { "name": "G", "choices": [ { "name": "Opt", "idx": 2 } ] } ] } ] } },
              { "name": "B", "source": { "type": "bundle" }, "choices": null, "newField": 1 }
            ],
            "modRules": [ { "type": "after", "source": { "fileMD5": "abc" },
                            "reference": { "logicalFileName": "B.esp" } } ],
            "plugins": [ { "name": "A.esp", "enabled": true }, { "name": "B.esp" } ]
        }"#;
        let m = parse(json)?;
        assert_eq!(m.info.domain_name, "starfield");
        assert_eq!(m.mods.len(), 2);
        let a = &m.mods[0];
        assert_eq!(
            (a.source.mod_id, a.source.file_id, a.source.file_size),
            (Some(290), Some(788), Some(7708))
        );
        assert_eq!(a.phase, Some(1));
        let step = &a
            .choices
            .as_ref()
            .and_then(|c| c.options.as_ref())
            .map(|o| o[0].clone());
        assert_eq!(step.as_ref().map(|s| s.groups[0].choices[0].idx), Some(2));
        assert_eq!(m.mods[1].source.kind, "bundle");
        assert!(m.mods[1].choices.is_none());
        assert_eq!(m.mod_rules[0].kind, "after");
        assert_eq!(
            m.mod_rules[0].reference.logical_file_name.as_deref(),
            Some("B.esp")
        );
        assert_eq!(m.plugins.len(), 2);
        assert_eq!(m.plugins[1].enabled, None);
        Ok(())
    }

    #[test]
    fn an_empty_or_odd_manifest_still_reads() -> anyhow::Result<()> {
        assert_eq!(parse(b"{}")?, Manifest::default());
        assert!(parse(b"not json").is_err());
        Ok(())
    }
}
