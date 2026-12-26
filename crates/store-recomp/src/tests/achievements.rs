use std::path::PathBuf;
use std::sync::Arc;

use irori_core::{
    AchievementSignal, AchievementSource, AppSettings, EventBus, InstallPlatform, Store as _,
};

use crate::records::InstalledRecord;
use crate::{Layout, RecompStore};

const WINDOWS_EPOCH_TO_UNIX_TICKS: u64 = 116_444_736_000_000_000;
const TICKS_PER_SECOND: u64 = 10_000_000;

fn filetime(rfc3339: &str) -> u64 {
    let unix = irori_core::util::parse_rfc3339(rfc3339).unwrap() as u64;
    WINDOWS_EPOCH_TO_UNIX_TICKS + unix * TICKS_PER_SECOND
}

fn test_store(root: &std::path::Path) -> (Arc<RecompStore>, Layout) {
    let layout = Layout {
        config: root.join("config"),
        cache: root.join("cache"),
        data: root.join("recomp-data"),
        catalog_url: None,
        github_api_base: None,
    };
    let settings = Arc::new(|| Arc::new(AppSettings::default()));
    let store = RecompStore::with_layout(EventBus::new(), settings, layout.clone());
    (store, layout)
}

async fn install_record(
    store: &RecompStore,
    app: &str,
    title: &str,
    origin: Option<&str>,
    install_dir: &std::path::Path,
) {
    std::fs::create_dir_all(install_dir).unwrap();
    store
        .update_installed(|m| {
            m.insert(
                app.to_string(),
                InstalledRecord {
                    title: title.to_string(),
                    origin: origin.map(str::to_owned),
                    platform: InstallPlatform::Linux,
                    install_path: install_dir.to_string_lossy().into_owned(),
                    executable: "game".into(),
                    ..Default::default()
                },
            );
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn reads_rexglue_unlocks_and_preserves_them_when_file_breaks_or_vanishes() {
    let tmp = tempfile::tempdir().unwrap();
    let (store, layout) = test_store(tmp.path());
    let install_dir = tmp.path().join("games").join("sonic");
    install_record(
        &store,
        "sonic-rex",
        "Sonic Recomp",
        Some("x360"),
        &install_dir,
    )
    .await;

    // Port without ReXGlue files returns Ok(vec![]).
    assert!(
        store
            .achievements("sonic-rex", "en")
            .await
            .unwrap()
            .is_empty()
    );

    // Create ReXGlue unlock file in per-port app_data_dir.
    let ach_dir = layout.app_data_dir("sonic-rex").join("achievements");
    std::fs::create_dir_all(&ach_dir).unwrap();
    let unlock_file = ach_dir.join("534507D4.toml");
    std::fs::write(
        &unlock_file,
        format!(
            "[unlocked.1]\nfiletime = {}\n\n[unlocked.3]\nfiletime = {}\n",
            filetime("2026-06-15T12:00:00Z"),
            filetime("2026-06-16T18:30:00Z"),
        ),
    )
    .unwrap();

    let list = store.achievements("sonic-rex", "en").await.unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].id, "1");
    assert_eq!(list[0].unlocked_at.as_deref(), Some("2026-06-15T12:00:00Z"));
    assert_eq!(list[0].source, Some(AchievementSource::LocalFile));
    assert_eq!(list[1].id, "3");
    assert_eq!(list[1].unlocked_at.as_deref(), Some("2026-06-16T18:30:00Z"));

    // Corrupting the file returns Ok(...) with previously recorded unlocks preserved.
    std::fs::write(&unlock_file, "[unlocked.1\nfiletime = BROKEN").unwrap();
    let after_corrupt = store.achievements("sonic-rex", "en").await.unwrap();
    assert_eq!(after_corrupt, list);

    // Emptying the file preserves previously recorded unlocks.
    std::fs::write(&unlock_file, "").unwrap();
    let after_empty = store.achievements("sonic-rex", "en").await.unwrap();
    assert_eq!(after_empty, list);

    // Deleting the file preserves previously recorded unlocks.
    std::fs::remove_file(&unlock_file).unwrap();
    let after_delete = store.achievements("sonic-rex", "en").await.unwrap();
    assert_eq!(after_delete, list);

    // A later file with a new unlock (#5) but missing #1 merges and keeps all three.
    std::fs::write(
        &unlock_file,
        format!(
            "[unlocked.3]\nfiletime = {}\n\n[unlocked.5]\nfiletime = {}\n",
            filetime("2026-07-01T00:00:00Z"),
            filetime("2026-07-02T00:00:00Z"),
        ),
    )
    .unwrap();
    let merged = store.achievements("sonic-rex", "en").await.unwrap();
    let ids: Vec<&str> = merged.iter().map(|a| a.id.as_str()).collect();
    assert!(ids.contains(&"1"), "prior unlock #1 preserved");
    assert!(ids.contains(&"3"), "unlock #3 kept");
    assert!(ids.contains(&"5"), "new unlock #5 added");
    let three = merged.iter().find(|a| a.id == "3").unwrap();
    assert_eq!(
        three.unlocked_at.as_deref(),
        Some("2026-06-16T18:30:00Z"),
        "earlier unlock date preserved"
    );
}

#[tokio::test]
async fn isolates_achievements_across_multiple_installed_rexglue_ports() {
    let tmp = tempfile::tempdir().unwrap();
    let (store, layout) = test_store(tmp.path());
    let dir_a = tmp.path().join("games").join("port-a");
    let dir_b = tmp.path().join("games").join("port-b");
    install_record(&store, "port-a", "Port A", Some("x360"), &dir_a).await;
    install_record(&store, "port-b", "Port B", Some("x360"), &dir_b).await;

    let ach_a = layout.app_data_dir("port-a").join("achievements");
    let ach_b = dir_b.join("user").join("achievements");
    std::fs::create_dir_all(&ach_a).unwrap();
    std::fs::create_dir_all(&ach_b).unwrap();

    std::fs::write(
        ach_a.join("4D5307E6.toml"),
        format!(
            "[unlocked.10]\nfiletime = {}\n",
            filetime("2026-06-01T00:00:00Z")
        ),
    )
    .unwrap();
    std::fs::write(
        ach_b.join("4541080F.toml"),
        format!(
            "[unlocked.20]\nfiletime = {}\n",
            filetime("2026-06-02T00:00:00Z")
        ),
    )
    .unwrap();

    let list_a = store.achievements("port-a", "en").await.unwrap();
    let list_b = store.achievements("port-b", "en").await.unwrap();
    assert_eq!(
        list_a.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        ["10"]
    );
    assert_eq!(
        list_b.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        ["20"]
    );
}

#[tokio::test]
async fn achievement_signal_targets_x360_ports_and_skips_unrelated_origins() {
    let tmp = tempfile::tempdir().unwrap();
    let (store, layout) = test_store(tmp.path());
    let x360_dir = tmp.path().join("games").join("halo3");
    let n64_dir = tmp.path().join("games").join("soh");
    install_record(&store, "halo3", "Halo 3", Some("x360"), &x360_dir).await;
    install_record(&store, "soh", "Ocarina of Time", Some("n64"), &n64_dir).await;

    let AchievementSignal::Files(paths) = store.achievement_signal("halo3").await else {
        panic!("expected AchievementSignal::Files for x360 port");
    };
    let expected_data_ach: PathBuf = layout.app_data_dir("halo3").join("achievements");
    assert!(paths.contains(&expected_data_ach));
    assert!(paths.contains(&x360_dir.join("achievements")));
    assert!(paths.contains(&x360_dir.join("user").join("achievements")));

    assert_eq!(
        store.achievement_signal("soh").await,
        AchievementSignal::None
    );
    assert_eq!(
        store.achievement_signal("uninstalled").await,
        AchievementSignal::None
    );
}
