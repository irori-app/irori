use super::{Ed25519SigningKey, Mutex, PackSlotsPrefs, PacksService, ready_to_keep, signed_entry};

#[test]
fn keep_recovery_uses_persisted_selection_and_never_replays_stale_preferences() {
    for saved in [false, true] {
        let (_tmp, service, trial) = ready_to_keep();
        let root = service.packs_root().to_owned();
        let mut slots = trial.rollback.pack_slots.clone();
        let crash = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            service
                .commit_trial(
                    |_| Ok(()),
                    |pack| {
                        assert!(pack.dir.is_dir());
                        assert!(root.join(".irori-keep.json").is_file());
                        if saved {
                            slots.primary_pack = Some(pack.manifest.id.clone());
                        }
                        panic!("simulate a process exit between rename and receipt removal")
                    },
                )
                .unwrap();
        }));
        assert!(crash.is_err());
        let restarted = PacksService::new(root.clone());
        let recovered = restarted.recover_keep(&slots).unwrap();
        assert_eq!(recovered, saved.then(|| trial.pack_id.clone()));
        assert_eq!(restarted.inventory().get(&trial.pack_id).is_some(), saved);
        assert!(!root.join(".irori-keep.json").exists());
        assert!(restarted.recover_keep(&slots).unwrap().is_none());
        if saved {
            assert!(
                std::fs::read_dir(root.join(trial.pack_id))
                    .unwrap()
                    .all(|e| !e
                        .unwrap()
                        .file_name()
                        .to_string_lossy()
                        .starts_with(".irori-keep-"))
            );
        }
    }
}

#[test]
fn keep_rejects_reentrant_change_and_rolls_back_config_write_failure() {
    let (_tmp, service, trial) = ready_to_keep();
    let before = service.inventory();
    let err = service
        .commit_trial(
            |_| Ok(()),
            |_| {
                assert!(service.discard_trial(None).is_err());
                anyhow::bail!("config read-only")
            },
        )
        .unwrap_err();
    assert_eq!(err.to_string(), "config read-only");
    assert!(!service.packs_root().join(&trial.pack_id).exists());
    assert!(!service.packs_root().join(".irori-keep.json").exists());
    assert!(std::sync::Arc::ptr_eq(&before, &service.inventory()));
    assert!(service.active_trial().is_none());
}

#[test]
fn stale_or_malformed_keep_receipt_cannot_move_an_existing_local_folder() {
    let (_tmp, service, trial) = ready_to_keep();
    let root = service.packs_root();
    let dest = root.join(&trial.pack_id);
    std::fs::create_dir_all(&dest).unwrap();
    let local = dest.join("note.txt");
    std::fs::write(&local, b"private edits").unwrap();
    let receipt = root.join(".irori-keep.json");
    for (id, valid) in [("../other", false), (trial.pack_id.as_str(), true)] {
        std::fs::write(
            &receipt,
            serde_json::to_vec(&serde_json::json!({
                "id": id, "nonce": uuid::Uuid::new_v4().to_string()
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(service.recover_keep(&Default::default()).is_ok(), valid);
        assert_eq!(std::fs::read(&local).unwrap(), b"private edits");
    }
}

#[test]
fn keep_requires_the_approved_bytes_and_publishes_once_after_saving_slots() {
    struct Prefs(Mutex<PackSlotsPrefs>);
    impl crate::PackPreferences for Prefs {
        fn save_slots(&self, change: impl FnOnce(&mut PackSlotsPrefs)) -> anyhow::Result<()> {
            change(&mut self.0.lock().unwrap());
            Ok(())
        }
    }
    let (_tmp, service, trial) = ready_to_keep();
    let prefs = Prefs(Mutex::new(trial.rollback.pack_slots.clone()));
    let before = service.inventory_revision();
    let key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let (mut entry, _) = signed_entry(&trial.pack_id, &trial.version, "#0b1234", &key);
    assert!(
        service
            .keep_trial(&entry, &prefs, |_| panic!("unapproved write"))
            .is_err()
    );
    assert_eq!(service.inventory_revision(), before);
    entry.sha256 = trial.sha256.clone();
    service
        .keep_trial(&entry, &prefs, |slots| {
            assert_eq!(service.inventory_revision(), before);
            slots.icon_pack = None;
        })
        .unwrap();
    assert_eq!(service.inventory_revision(), before + 1);
    let slots = prefs.0.into_inner().unwrap();
    assert_eq!(slots.primary_pack, Some(trial.pack_id));
    assert_eq!(slots.icon_pack, None);
    assert_eq!(slots.sound_pack, trial.rollback.pack_slots.sound_pack);
}

#[test]
fn removing_a_dependency_during_review_prevents_keep_without_saving() {
    struct NeverSave;
    impl crate::PackPreferences for NeverSave {
        fn save_slots(&self, _: impl FnOnce(&mut PackSlotsPrefs)) -> anyhow::Result<()> {
            panic!("an incomplete theme changed the profile");
        }
    }
    let (tmp, service, trial) = ready_to_keep();
    let key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let (mut entry, _) = signed_entry(&trial.pack_id, &trial.version, "#0b1234", &key);
    entry.sha256 = trial.sha256.clone();
    let id = "community.covers";
    let zip = tmp.path().join("covers.irori-pack.zip");
    std::fs::write(&zip, super::build_pack_zip_bytes(id, "1.3.0", "#FFC788")).unwrap();
    service.install_zip(&zip).unwrap();
    entry.details = Some(crate::catalog::types::ReleaseDetails {
        dependencies: vec![format!("{id}@^2.0.0")],
        ..Default::default()
    });
    assert!(service.check_pack_requirements(&entry).is_err());
    entry.details.as_mut().unwrap().dependencies[0] = format!("{id}@^1.0.0");
    service.check_pack_requirements(&entry).unwrap();
    service.uninstall(id).unwrap();
    let err = service
        .keep_trial(&entry, &NeverSave, |_| panic!("unexpected change"))
        .unwrap_err();
    assert!(err.to_string().contains("missing community.covers"));
    assert!(service.get_installed(&entry.id).is_none());
    assert!(trial.trial_dir.exists());
}
