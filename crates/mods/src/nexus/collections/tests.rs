use serde_json::json;

use super::*;

#[test]
fn collection_links_name_the_game_slug_and_revision() {
    let link = "https://www.nexusmods.com/starfield/collections/dbkxzq";
    assert_eq!(
        parse_collection_url(link),
        Some(CollectionRef {
            domain: "starfield".into(),
            slug: "dbkxzq".into(),
            revision: None,
        })
    );
    assert_eq!(
        parse_collection_url(
            "https://www.nexusmods.com/games/skyrimspecialedition/collections/ab-1/revisions/7?tab=mods"
        ),
        Some(CollectionRef {
            domain: "skyrimspecialedition".into(),
            slug: "ab-1".into(),
            revision: Some(7),
        })
    );
    assert_eq!(
        parse_collection_url(
            "https://next.nexusmods.com/cyberpunk2077/collections/xyz99/revisions/latest"
        ),
        Some(CollectionRef {
            domain: "cyberpunk2077".into(),
            slug: "xyz99".into(),
            revision: None,
        })
    );
    assert_eq!(
        parse_collection_url("nxm://skyrimspecialedition/collections/ab-1/revisions/4/download"),
        Some(CollectionRef {
            domain: "skyrimspecialedition".into(),
            slug: "ab-1".into(),
            revision: Some(4),
        })
    );
    assert_eq!(
        NxmCollectionLink::parse("nxm://starfield/collection/dbkxzq/revisions/latest"),
        Some(NxmCollectionLink {
            domain: "starfield".into(),
            slug: "dbkxzq".into(),
            revision: None,
        })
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

mod plan_tests {
    use super::super::manifest::parse;
    use super::super::plan::{Origin, plan};
    use super::super::{Revision, RevisionMod};

    fn revision() -> Revision {
        Revision {
            mods: vec![RevisionMod {
                domain: "skyrimspecialedition".into(),
                mod_id: 10,
                file_id: 100,
                mod_name: "Alpha Mod".into(),
                file_name: "Alpha-1.zip".into(),
                author: "Ann".into(),
                version: "1".into(),
                optional: false,
                size_bytes: 5000,
            }],
            ..Revision::default()
        }
    }

    fn manifest(rules: &str) -> anyhow::Result<super::super::manifest::Manifest> {
        parse(
            format!(
                r#"{{
          "info": {{ "name": "Pack", "domainName": "skyrimspecialedition", "author": "Zed", "gameVersions": ["1.6.1170.0"] }},
          "mods": [
            {{ "name": "Alpha", "version": "1", "optional": false, "phase": 1,
               "source": {{ "type": "nexus", "modId": 10, "fileId": 100, "md5": "m-a" }} }},
            {{ "name": "Beta", "optional": true, "phase": 0,
               "source": {{ "type": "nexus", "modId": 11, "fileId": 101, "md5": "m-b" }} }},
            {{ "name": "Gamma", "phase": 1,
               "source": {{ "type": "bundle", "md5": "m-c", "logicalFilename": "Gamma.7z" }} }},
            {{ "name": "Delta", "phase": 1,
               "source": {{ "type": "direct", "url": "https://example.org/d.zip", "md5": "m-d" }} }},
            {{ "name": "Echo",
               "source": {{ "type": "browse", "url": "https://example.org/e", "instructions": "Click" }} }}
          ],
          "modRules": [{rules}],
          "plugins": [ {{ "name": "A.esp", "enabled": true }}, {{ "name": "Off.esp", "enabled": false }},
                       {{ "name": "B.esp" }} ]
        }}"#
            )
            .as_bytes(),
        )
    }

    fn names(p: &super::super::plan::Plan) -> Vec<&str> {
        p.mods.iter().map(|m| m.name.as_str()).collect()
    }

    #[test]
    fn the_plan_keeps_the_game_versions_it_was_made_for() -> anyhow::Result<()> {
        let p = plan(&revision(), &manifest("")?);
        assert_eq!(p.game_versions, vec!["1.6.1170.0".to_string()]);
        Ok(())
    }

    #[test]
    fn mods_install_by_phase_then_manifest_order() -> anyhow::Result<()> {
        let p = plan(&revision(), &manifest("")?);
        assert_eq!(names(&p), ["Beta", "Echo", "Alpha", "Gamma", "Delta"]);
        assert_eq!(
            (p.name.as_str(), p.domain.as_str(), p.author.as_str()),
            ("Pack", "skyrimspecialedition", "Zed")
        );
        assert_eq!(p.required(), 4);
        Ok(())
    }

    #[test]
    fn each_mod_knows_where_it_comes_from() -> anyhow::Result<()> {
        let p = plan(&revision(), &manifest("")?);
        let by = |n: &str| {
            p.mods
                .iter()
                .find(|m| m.name == n)
                .map(|m| m.origin.clone())
        };
        assert_eq!(
            by("Alpha"),
            Some(Origin::Nexus {
                domain: "skyrimspecialedition".into(),
                mod_id: 10,
                file_id: 100
            })
        );
        assert_eq!(
            by("Gamma"),
            Some(Origin::Bundle {
                folder: "Gamma.7z".into()
            })
        );
        assert_eq!(
            by("Delta"),
            Some(Origin::Direct {
                url: "https://example.org/d.zip".into()
            })
        );
        assert_eq!(
            by("Echo"),
            Some(Origin::Manual {
                url: Some("https://example.org/e".into()),
                instructions: "Click".into()
            })
        );
        let alpha = p.mods.iter().find(|m| m.name == "Alpha");
        assert_eq!(
            alpha.map(|m| (m.size_bytes, m.file_name.as_str())),
            Some((5000, "Alpha-1.zip"))
        );
        assert_eq!(p.download_bytes(|m| !m.optional), 5000);
        Ok(())
    }

    #[test]
    fn a_smaller_second_file_of_a_mod_is_an_addition_to_it() -> anyhow::Result<()> {
        let file = |file_id, size_bytes| RevisionMod {
            mod_id: 10,
            file_id,
            size_bytes,
            ..RevisionMod::default()
        };
        let revision = Revision {
            mods: vec![file(100, 20), file(101, 5000)],
            ..Revision::default()
        };
        let m = parse(
            br#"{ "info": { "domainName": "skyrimspecialedition" }, "mods": [
              { "name": "Patch", "source": { "type": "nexus", "modId": 10, "fileId": 100 } },
              { "name": "Main", "source": { "type": "nexus", "modId": 10, "fileId": 101 } } ] }"#,
        )?;
        let p = plan(&revision, &m);
        let addons: Vec<_> = p.mods.iter().map(|m| (m.name.as_str(), m.addon)).collect();
        assert_eq!(addons, [("Patch", true), ("Main", false)]);
        Ok(())
    }

    #[test]
    fn rules_order_mods_within_a_phase() -> anyhow::Result<()> {
        // Delta must come before Alpha; Gamma after Delta: Delta, Alpha, Gamma.
        let rules = r#"
          { "type": "before", "source": { "fileMD5": "m-d" }, "reference": { "fileMD5": "m-a" } },
          { "type": "after", "source": { "logicalFileName": "Gamma.7z" }, "reference": { "md5Hint": "m-d" } }"#;
        let p = plan(&revision(), &manifest(rules)?);
        assert_eq!(names(&p), ["Beta", "Echo", "Delta", "Alpha", "Gamma"]);
        Ok(())
    }

    #[test]
    fn contradicting_rules_fall_back_to_manifest_order() -> anyhow::Result<()> {
        let rules = r#"
          { "type": "before", "source": { "fileMD5": "m-a" }, "reference": { "fileMD5": "m-c" } },
          { "type": "before", "source": { "fileMD5": "m-c" }, "reference": { "fileMD5": "m-a" } }"#;
        let p = plan(&revision(), &manifest(rules)?);
        assert_eq!(p.mods.len(), 5);
        assert_eq!(names(&p)[..2], ["Beta", "Echo"]);
        Ok(())
    }

    #[test]
    fn rules_naming_unknown_mods_or_other_phases_are_ignored() -> anyhow::Result<()> {
        let rules = r#"
          { "type": "after", "source": { "fileMD5": "nope" }, "reference": { "fileMD5": "m-a" } },
          { "type": "before", "source": { "fileMD5": "m-b" }, "reference": { "fileMD5": "m-d" } }"#;
        let p = plan(&revision(), &manifest(rules)?);
        assert_eq!(names(&p), ["Beta", "Echo", "Alpha", "Gamma", "Delta"]);
        Ok(())
    }

    #[test]
    fn plugins_keep_the_collections_order_without_the_disabled() -> anyhow::Result<()> {
        let p = plan(&revision(), &manifest("")?);
        assert_eq!(p.plugins, ["A.esp", "B.esp"]);
        Ok(())
    }
}

mod choices_tests {
    use super::super::choices::to_fomod;
    use super::super::manifest::{Choice, ChoiceGroup, ChoiceStep, Choices as Saved};
    use crate::fomod::{
        Condition, FileState, Group, GroupKind, ModuleConfig, Plugin, PluginKind, PluginType, Step,
    };

    fn plugin(name: &str) -> Plugin {
        Plugin {
            name: name.into(),
            description: String::new(),
            image: None,
            files: Vec::new(),
            flags: Vec::new(),
            kind: PluginKind::Fixed(PluginType::Optional),
        }
    }

    fn config() -> ModuleConfig {
        ModuleConfig {
            steps: vec![Step {
                name: "Main".into(),
                visible: Condition::All(Vec::new()),
                groups: vec![Group {
                    name: "Look".into(),
                    kind: GroupKind::ExactlyOne,
                    plugins: vec![plugin("Plain"), plugin("Fancy")],
                }],
            }],
            ..ModuleConfig::default()
        }
    }

    fn saved(idx: usize, name: &str) -> Saved {
        Saved {
            kind: "fomod".into(),
            options: Some(vec![ChoiceStep {
                name: "Main".into(),
                groups: vec![ChoiceGroup {
                    name: "look".into(),
                    choices: vec![Choice {
                        name: name.into(),
                        idx,
                    }],
                }],
            }]),
        }
    }

    fn files(_: &str) -> FileState {
        FileState::Missing
    }

    #[test]
    fn the_authors_pick_becomes_the_choice() {
        let c = to_fomod(&config(), &saved(1, "fancy"), &files);
        assert_eq!(c.map(|c| c.0), Some(vec![vec![vec![false, true]]]));
    }

    #[test]
    fn a_renamed_or_moved_option_does_not_fit() {
        assert!(to_fomod(&config(), &saved(1, "Plain"), &files).is_none());
        assert!(to_fomod(&config(), &saved(5, "Fancy"), &files).is_none());
    }

    #[test]
    fn steps_the_author_never_saw_get_their_defaults_and_a_broken_rule_is_refused() {
        let none = Saved {
            kind: "fomod".into(),
            options: None,
        };
        let c = to_fomod(&config(), &none, &files);
        assert_eq!(c.map(|c| c.0), Some(vec![vec![vec![true, false]]]));
        let two = Saved {
            kind: "fomod".into(),
            options: Some(vec![ChoiceStep {
                name: "Main".into(),
                groups: vec![ChoiceGroup {
                    name: "Look".into(),
                    choices: vec![
                        Choice {
                            name: "Plain".into(),
                            idx: 0,
                        },
                        Choice {
                            name: "Fancy".into(),
                            idx: 1,
                        },
                    ],
                }],
            }]),
        };
        assert!(to_fomod(&config(), &two, &files).is_none());
    }
}
