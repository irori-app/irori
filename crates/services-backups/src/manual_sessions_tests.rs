use std::collections::BTreeSet;

use chrono::NaiveDate;
use irori_core::{GameId, Runner};
use irori_services::sessions::{self, Session, SessionPrecision};
use irori_services::{Backend, UserData};

use crate::sync::merge::{Local, Registers, Scope, Shared, merge};
use crate::{BackupsServiceExt as _, ManualSessionDate};

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

#[test]
fn add_edit_remove_manual_sessions_reconciles_playtime_and_bounds() {
    let _guard = crate::sync::SYNC_TEST_LOCK.lock();
    crate::tests::isolate_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    sessions::replace_all(&[]).unwrap();

    let id = GameId::new(Runner::Gog, "manual-playtime-crud");
    let day_entry = backend
        .add_manual_session(&id, ManualSessionDate::Day(d("2026-03-15")), 5400)
        .unwrap();
    assert_eq!(day_entry.seconds, 5400);
    assert_eq!(day_entry.started, "2026-03-15T12:00:00Z");

    let month_entry = backend
        .add_manual_session(
            &id,
            ManualSessionDate::Month {
                year: 2026,
                month: 2,
            },
            7200,
        )
        .unwrap();
    assert_eq!(month_entry.started, "2026-02-01T12:00:00Z");

    // Two entries in the same month stay distinct via manual_id.
    let second_month = backend
        .add_manual_session(
            &id,
            ManualSessionDate::Month {
                year: 2026,
                month: 2,
            },
            1800,
        )
        .unwrap();
    assert_ne!(month_entry.id, second_month.id);

    let list = backend.list_manual_sessions(&id);
    assert_eq!(list.len(), 3);
    assert_eq!(list[0].id, day_entry.id);

    let snap = backend.userdata.snapshot();
    let rec = snap.playtime.get(&id.key()).unwrap();
    assert_eq!(rec.total_minutes, (5400 + 7200 + 1800) / 60);
    assert_eq!(rec.first_played.as_deref(), Some("2026-02-01T12:00:00Z"));
    assert_eq!(rec.last_played.as_deref(), Some("2026-03-15T12:00:00Z"));

    // Edit the day entry to a larger duration and newer date.
    let edited = backend
        .edit_manual_session(
            &id,
            &day_entry.id,
            ManualSessionDate::Day(d("2026-04-10")),
            9000,
        )
        .unwrap();
    assert_ne!(edited.id, day_entry.id);
    let snap = backend.userdata.snapshot();
    let rec = snap.playtime.get(&id.key()).unwrap();
    assert_eq!(rec.total_minutes, (9000 + 7200 + 1800) / 60);
    assert_eq!(rec.last_played.as_deref(), Some("2026-04-10T12:00:00Z"));

    // Remove all three entries; playtime returns cleanly to absent.
    assert!(backend.remove_manual_session(&id, &edited.id).unwrap());
    assert!(backend.remove_manual_session(&id, &month_entry.id).unwrap());
    assert!(
        backend
            .remove_manual_session(&id, &second_month.id)
            .unwrap()
    );
    assert!(
        !backend
            .remove_manual_session(&id, "nonexistent-id")
            .unwrap()
    );
    assert!(backend.list_manual_sessions(&id).is_empty());
    assert!(!backend.userdata.snapshot().playtime.contains_key(&id.key()));
}

#[test]
fn manual_session_respects_existing_playtime_adjust() {
    let _guard = crate::sync::SYNC_TEST_LOCK.lock();
    crate::tests::isolate_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    sessions::replace_all(&[]).unwrap();

    let id = GameId::new(Runner::Gog, "manual-with-adjust");
    // User had set total override to 10h when counted was 0h -> adjust = +10h.
    backend.set_playtime(&id, Some(10 * 3600));
    let entry = backend
        .add_manual_session(&id, ManualSessionDate::Day(d("2026-05-01")), 2 * 3600)
        .unwrap();
    assert_eq!(
        backend
            .userdata
            .snapshot()
            .playtime
            .get(&id.key())
            .unwrap()
            .total_minutes,
        12 * 60
    );
    assert_eq!(backend.userdata.snapshot().counted_seconds(&id.key()), 7200);

    backend.remove_manual_session(&id, &entry.id).unwrap();
    assert_eq!(
        backend
            .userdata
            .snapshot()
            .playtime
            .get(&id.key())
            .unwrap()
            .total_minutes,
        10 * 60
    );
    assert_eq!(backend.userdata.snapshot().counted_seconds(&id.key()), 0);
}

#[test]
fn sync_tombstones_deleted_manual_sessions_and_prevents_resurrection() {
    let key = "gog:sync-manual";
    let manual = Session {
        game: key.into(),
        started: "2026-03-01T12:00:00Z".into(),
        seconds: 7200,
        manual: true,
        precision: SessionPrecision::Month,
        manual_id: Some("m-sync-1".into()),
        ..Default::default()
    };
    let manual_second_same_month = Session {
        game: key.into(),
        started: "2026-03-01T12:00:00Z".into(),
        seconds: 3600,
        manual: true,
        precision: SessionPrecision::Month,
        manual_id: Some("m-sync-2".into()),
        ..Default::default()
    };

    // Device B still has both manual sessions locally.
    let mut b_data = UserData::default();
    b_data.playtime.insert(
        key.into(),
        irori_core::game::PlaytimeRecord {
            total_minutes: 180,
            first_played: Some("2026-03-01T12:00:00Z".into()),
            last_played: Some("2026-03-01T12:00:00Z".into()),
            ..Default::default()
        },
    );
    let b_sessions = vec![manual.clone(), manual_second_same_month.clone()];

    // Device A deleted m-sync-1 and published its tombstone.
    let mut a_regs = Registers::default();
    crate::sync::merge::mark_deleted_manual_session(&mut a_regs, "m-sync-1", 5_000, "dev-a");
    let a_shared = Shared {
        registers: a_regs,
        playtime: Default::default(),
        sessions: vec![manual_second_same_month.clone()],
        status_history: Default::default(),
    };
    // Verify PlaytimeOnly scope carries deleted_manual_sessions tombstones too.
    let filtered = Scope::PlaytimeOnly.filter(&a_shared);
    assert!(
        filtered
            .registers
            .deleted_manual_sessions
            .contains_key("m-sync-1")
    );

    let merged = merge(
        Local {
            device: "dev-b",
            data: &b_data,
            sessions: &b_sessions,
            registers: &Registers::default(),
            known_playtime: &BTreeSet::from([key.to_string()]),
            now: 6_000,
            clock: 1_000,
            synced: Some(1_000),
        },
        &[&filtered],
    );

    assert_eq!(merged.sessions, vec![manual_second_same_month]);
    assert_eq!(merged.data.playtime.get(key).unwrap().total_minutes, 60);
}

#[test]
fn backup_restore_keeps_multiple_manual_entries_in_same_month_without_duplicating() {
    let _guard = crate::sync::SYNC_TEST_LOCK.lock();
    crate::tests::isolate_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    sessions::replace_all(&[]).unwrap();

    let id = GameId::new(Runner::Gog, "backup-manual");
    let first = backend
        .add_manual_session(
            &id,
            ManualSessionDate::Month {
                year: 2026,
                month: 6,
            },
            3600,
        )
        .unwrap();
    let second = backend
        .add_manual_session(
            &id,
            ManualSessionDate::Month {
                year: 2026,
                month: 6,
            },
            5400,
        )
        .unwrap();
    let backup = backend.create_backup(crate::BackupParts::ALL).unwrap();

    // Restore on top of current state: no duplicates, exact total preserved.
    backend
        .restore_backup(&backup, crate::BackupParts::ALL)
        .unwrap();
    let list = backend.list_manual_sessions(&id);
    assert_eq!(list.len(), 2);
    assert!(list.iter().any(|e| e.id == first.id && e.seconds == 3600));
    assert!(list.iter().any(|e| e.id == second.id && e.seconds == 5400));
    assert_eq!(
        backend
            .userdata
            .snapshot()
            .playtime
            .get(&id.key())
            .unwrap()
            .total_minutes,
        150
    );
}
