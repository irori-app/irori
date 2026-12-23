use super::*;

#[test]
fn installed_entries_map_to_detail_cards_without_pinning_old_file_ids() {
    let ts = new_entry(
        "BepInExPack".into(),
        Some("5.4.2100".into()),
        ModSource::Thunderstore {
            community: "20-minutes-till-dawn".into(),
            namespace: "BepInEx".into(),
            name: "BepInExPack".into(),
        },
    );
    let ts_card = build_store_card_from_installed(&ts, false).unwrap();
    assert_eq!(ts_card.provider, irori_mods::ModProviderKind::Thunderstore);
    assert_eq!(ts_card.installed_mod_id.as_deref(), Some(ts.id.as_str()));
    assert!(matches!(
        ts_card.action,
        StoreModAction::DirectThunderstore { ref community, .. }
            if community == "20-minutes-till-dawn"
    ));

    let gb = new_entry(
        "Custom Skin".into(),
        Some("1.0".into()),
        ModSource::GameBanana {
            game_id: 7569,
            mod_id: 42001,
            file_id: 9988,
        },
    );
    let gb_card = build_store_card_from_installed(&gb, false).unwrap();
    assert!(matches!(
        gb_card.action,
        StoreModAction::DirectGameBanana {
            game_id: 7569,
            mod_id: 42001,
            file_id: None,
            ..
        }
    ));

    let nexus = new_entry(
        "SkyUI".into(),
        Some("5.2".into()),
        ModSource::Nexus {
            domain: "skyrimspecialedition".into(),
            mod_id: 12604,
            file_id: 35407,
        },
    );
    let free_card = build_store_card_from_installed(&nexus, false).unwrap();
    assert!(matches!(
        free_card.action,
        StoreModAction::NexusBrowser { mod_id: 12604, .. }
    ));
    let prem_card = build_store_card_from_installed(&nexus, true).unwrap();
    assert!(matches!(
        prem_card.action,
        StoreModAction::DirectNexus {
            mod_id: 12604,
            file_id: None,
            ..
        }
    ));

    let local = new_entry(
        "ManualZip".into(),
        None,
        ModSource::Archive {
            file_name: "manual.zip".into(),
        },
    );
    assert!(build_store_card_from_installed(&local, true).is_none());
}

#[test]
fn installed_dependency_version_lookups_and_natural_sort() {
    let mut list = ModList::default();
    list.mods.push(new_entry(
        "BepInExPack".into(),
        Some("5.4.2100".into()),
        ModSource::Thunderstore {
            community: "20-minutes-till-dawn".into(),
            namespace: "BepInEx".into(),
            name: "BepInExPack".into(),
        },
    ));
    list.mods.push(new_entry(
        "Address Library".into(),
        Some("11.0".into()),
        ModSource::Nexus {
            domain: "skyrimspecialedition".into(),
            mod_id: 32444,
            file_id: 1,
        },
    ));
    assert_eq!(
        find_installed_ts_version(&list, "bepinex", "bepinexpack").as_deref(),
        Some("5.4.2100")
    );
    assert_eq!(
        find_installed_nexus_version(&list, "skyrimspecialedition", 32444).as_deref(),
        Some("11.0")
    );
    assert_eq!(gamebanana::format_unix_date(0), None);
    assert_eq!(
        gamebanana::format_unix_date(1_700_000_000).as_deref(),
        Some("2023-11-14")
    );
    assert_eq!(
        natural_version_cmp("1.10.0", "1.9.0"),
        std::cmp::Ordering::Greater
    );
    assert_eq!(
        natural_version_cmp("10.0", "9.0"),
        std::cmp::Ordering::Greater
    );
}

#[test]
fn mixed_provider_updated_timestamps_sort_chronologically() {
    let gb_old = gamebanana::format_unix_iso(1_700_000_000).unwrap();
    let ts_mid = "2024-06-01T12:00:00Z".to_string();
    let gb_new = gamebanana::format_unix_iso(1_735_689_600).unwrap();
    let mut timestamps = vec![Some(gb_old), Some(gb_new.clone()), Some(ts_mid.clone())];
    timestamps.sort_by(|a, b| b.cmp(a));
    assert_eq!(
        timestamps,
        vec![
            Some(gb_new),
            Some(ts_mid),
            Some("2023-11-14T22:13:20Z".into()),
        ]
    );
}

#[test]
fn thunderstore_version_override_validation_rejects_untrusted_inputs() {
    assert!(thunderstore::validate_version("1.2.3").is_ok());
    assert!(thunderstore::validate_version("../evil").is_err());
    assert!(thunderstore::is_trusted_download_url(
        "https://thunderstore.io/package/download/a/b/1.2.3/"
    ));
    assert!(!thunderstore::is_trusted_download_url(
        "https://evil.example/a/b/1.2.3/"
    ));
}
