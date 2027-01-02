use std::sync::Arc;

use irori_core::{GameId, GameInfo, game::PlaytimeRecord};
use irori_services_userdata::userdata::{UserData, apply_play_count_updates, grown_play_counts};

use super::*;

#[test]
fn merge_store_play_count_keeps_higher_values_and_skips_dlc() {
    let mut data = UserData::default();
    let game = Arc::new(GameInfo {
        runner: Some(Runner::Psn),
        app_name: "PPSA01341_00".into(),
        title: "Astro's Playroom".into(),
        ..Default::default()
    });
    let dlc = Arc::new(GameInfo {
        runner: Some(Runner::Psn),
        app_name: "PPSA01341_DLC".into(),
        title: "DLC".into(),
        is_dlc: true,
        ..Default::default()
    });
    let games = vec![game, dlc];

    let counts = HashMap::from([
        ("PPSA01341_00".to_string(), 14),
        ("PPSA01341_DLC".to_string(), 99),
    ]);
    let updates = grown_play_counts(&data, Runner::Psn, &games, &counts);
    assert_eq!(updates.len(), 1);
    apply_play_count_updates(&mut data, &updates);
    assert_eq!(data.playtime["psn:PPSA01341_00"].play_count, Some(14));
    assert!(!data.playtime.contains_key("psn:PPSA01341_DLC"));

    // Lower count does not overwrite higher count.
    let lower = HashMap::from([("PPSA01341_00".to_string(), 5)]);
    assert!(grown_play_counts(&data, Runner::Psn, &games, &lower).is_empty());

    // Higher count updates cleanly.
    let higher = HashMap::from([("PPSA01341_00".to_string(), 22)]);
    let updates = grown_play_counts(&data, Runner::Psn, &games, &higher);
    assert_eq!(updates.len(), 1);
    apply_play_count_updates(&mut data, &updates);
    assert_eq!(data.playtime["psn:PPSA01341_00"].play_count, Some(22));
}

struct FakePlaytimeStore {
    runner: Runner,
    active: std::sync::atomic::AtomicBool,
    refreshes: std::sync::atomic::AtomicUsize,
    account_refreshes: std::sync::atomic::AtomicUsize,
    games: parking_lot::Mutex<Vec<Arc<GameInfo>>>,
    playtime: parking_lot::Mutex<HashMap<String, u64>>,
    last_played: parking_lot::Mutex<HashMap<String, String>>,
}

impl FakePlaytimeStore {
    fn new(runner: Runner, active: bool) -> Arc<Self> {
        Arc::new(Self {
            runner,
            active: std::sync::atomic::AtomicBool::new(active),
            refreshes: std::sync::atomic::AtomicUsize::new(0),
            account_refreshes: std::sync::atomic::AtomicUsize::new(0),
            games: parking_lot::Mutex::new(Vec::new()),
            playtime: parking_lot::Mutex::new(HashMap::new()),
            last_played: parking_lot::Mutex::new(HashMap::new()),
        })
    }
}

#[irori_core::async_trait]
impl irori_core::Store<irori_settings_schema::GameSettings> for FakePlaytimeStore {
    fn runner(&self) -> Runner {
        self.runner.clone()
    }
    async fn init(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<irori_core::UserInfo> {
        self.active
            .load(std::sync::atomic::Ordering::SeqCst)
            .then(irori_core::UserInfo::default)
    }
    fn login_flow(&self) -> irori_core::LoginFlow {
        irori_core::LoginFlow::None
    }
    async fn login(&self, _: &str) -> anyhow::Result<irori_core::UserInfo> {
        anyhow::bail!("unused")
    }
    async fn logout(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn set_active(&self, active: bool) -> anyhow::Result<()> {
        self.active
            .store(active, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
    async fn refresh(&self, _: bool) -> anyhow::Result<()> {
        self.refreshes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
    async fn refresh_account(&self, _: &str, _: bool) -> anyhow::Result<()> {
        self.account_refreshes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.games.lock().clone()
    }
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.games
            .lock()
            .iter()
            .find(|g| g.app_name == app_name)
            .cloned()
    }
    async fn extra_info(&self, _: &str) -> anyhow::Result<irori_core::ExtraInfo> {
        Ok(irori_core::ExtraInfo::default())
    }
    async fn install_info(
        &self,
        _: &str,
        _: irori_core::InstallPlatform,
        _: &irori_core::InstallInfoQuery,
    ) -> anyhow::Result<irori_core::InstallInfo> {
        anyhow::bail!("unused")
    }
    async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(
        &self,
        _: &str,
        _: &irori_core::InstallRequest,
        _: irori_settings_schema::OpContext,
    ) -> anyhow::Result<irori_core::Outcome> {
        anyhow::bail!("unused")
    }
    async fn update(
        &self,
        _: &str,
        _: &irori_core::UpdateRequest,
        _: irori_settings_schema::OpContext,
    ) -> anyhow::Result<irori_core::Outcome> {
        anyhow::bail!("unused")
    }
    async fn repair(
        &self,
        _: &str,
        _: irori_settings_schema::OpContext,
    ) -> anyhow::Result<irori_core::Outcome> {
        anyhow::bail!("unused")
    }
    async fn uninstall(&self, _: &str, _: irori_core::RemoveArgs) -> anyhow::Result<()> {
        Ok(())
    }
    async fn import(
        &self,
        _: &str,
        _: &std::path::Path,
        _: irori_core::InstallPlatform,
    ) -> anyhow::Result<()> {
        anyhow::bail!("unused")
    }
    async fn set_install_path(&self, _: &str, _: &std::path::Path) -> anyhow::Result<()> {
        anyhow::bail!("unused")
    }
    async fn launch(
        &self,
        _: &str,
        _: &irori_settings_schema::LaunchRequest,
        _: irori_settings_schema::OpContext,
    ) -> anyhow::Result<irori_core::LaunchPlan> {
        anyhow::bail!("unused")
    }
    async fn remote_playtime(&self) -> anyhow::Result<HashMap<String, u64>> {
        Ok(self.playtime.lock().clone())
    }
    async fn remote_last_played(&self) -> anyhow::Result<HashMap<String, String>> {
        Ok(self.last_played.lock().clone())
    }
}

fn steam_game(app_id: &str, title: &str) -> Arc<GameInfo> {
    Arc::new(GameInfo {
        runner: Some(Runner::Steam),
        app_name: app_id.into(),
        title: title.into(),
        is_installed: true,
        ..Default::default()
    })
}

#[test]
fn connect_steam_local_and_refresh_account_sync_playtime() {
    crate::tests::isolate_paths();
    let steam = FakePlaytimeStore::new(Runner::Steam, false);
    steam.games.lock().push(steam_game("620", "Portal 2"));
    steam.playtime.lock().insert("620".into(), 180);
    steam
        .last_played
        .lock()
        .insert("620".into(), "2026-01-10T12:00:00Z".into());

    let s = steam.clone();
    let b = Backend::start_for_tests(move |_, _| vec![s as DynStore]).unwrap();
    let rt = b.runtime();
    let key = GameId::new(Runner::Steam, "620").key();

    assert!(rt.block_on(b.connect_steam_local()).unwrap());
    let after_connect = b.userdata.snapshot();
    assert_eq!(after_connect.playtime[&key].total_minutes, 180);
    assert_eq!(
        after_connect.playtime[&key].last_played.as_deref(),
        Some("2026-01-10T12:00:00Z")
    );

    // Account refresh pulls higher playtime and later last_played immediately.
    steam.playtime.lock().insert("620".into(), 240);
    steam
        .last_played
        .lock()
        .insert("620".into(), "2026-02-01T15:30:00Z".into());
    rt.block_on(b.refresh_account(&Runner::Steam, "main", true))
        .unwrap();
    assert_eq!(
        steam
            .account_refreshes
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );
    let after_account = b.userdata.snapshot();
    assert_eq!(after_account.playtime[&key].total_minutes, 240);
    assert_eq!(
        after_account.playtime[&key].last_played.as_deref(),
        Some("2026-02-01T15:30:00Z")
    );
}

#[test]
fn sync_store_playtime_now_and_for_report_counts_and_work_offline_for_steam() {
    crate::tests::isolate_paths();
    let steam = FakePlaytimeStore::new(Runner::Steam, true);
    steam.games.lock().push(steam_game("400", "Portal"));
    steam.playtime.lock().insert("400".into(), 95);

    let gog = FakePlaytimeStore::new(Runner::Gog, true);
    gog.games.lock().push(Arc::new(GameInfo {
        runner: Some(Runner::Gog),
        app_name: "100".into(),
        title: "Witcher".into(),
        ..Default::default()
    }));
    gog.playtime.lock().insert("100".into(), 300);

    let s = steam.clone();
    let g = gog.clone();
    let b = Backend::start_for_tests(move |_, _| vec![s as DynStore, g as DynStore]).unwrap();
    let rt = b.runtime();
    let steam_key = GameId::new(Runner::Steam, "400").key();
    let gog_key = GameId::new(Runner::Gog, "100").key();

    // Force offline mode: Steam still syncs local playtime, GOG is skipped.
    // Restore `NetworkMode::Auto` on drop so sibling tests in the same process
    // (when run under `cargo test` instead of `nextest`) are not left offline.
    struct RestoreNetworkMode(Backend);
    impl Drop for RestoreNetworkMode {
        fn drop(&mut self) {
            self.0
                .settings
                .update_app(|a| a.network_mode = irori_core::NetworkMode::Auto);
        }
    }
    let _restore_network = RestoreNetworkMode(b.clone());
    b.settings
        .update_app(|a| a.network_mode = irori_core::NetworkMode::Offline);
    rt.block_on(b.refresh_all(false));
    let snap = b.userdata.snapshot();
    assert_eq!(snap.playtime[&steam_key].total_minutes, 95);
    assert!(!snap.playtime.contains_key(&gog_key));

    // Explicit sync_store_playtime_now refreshes Steam and returns updated count.
    steam.playtime.lock().insert("400".into(), 120);
    let report = rt
        .block_on(b.sync_store_playtime_now(&Runner::Steam))
        .unwrap();
    assert_eq!(report.playtime_games, 1);
    assert_eq!(report.updated_games(), 1);
    assert!(report.changed());
    assert_eq!(steam.refreshes.load(std::sync::atomic::Ordering::SeqCst), 2);

    // Second call with no new playtime reports 0 updated games.
    let again = rt
        .block_on(b.sync_store_playtime_now(&Runner::Steam))
        .unwrap();
    assert!(!again.changed());
    assert_eq!(again.updated_games(), 0);

    // sync_store_playtime_for pulls newly loaded playtime without re-refreshing.
    let before = steam.refreshes.load(std::sync::atomic::Ordering::SeqCst);
    steam.playtime.lock().insert("400".into(), 150);
    let loaded = rt
        .block_on(b.sync_store_playtime_for(&Runner::Steam))
        .unwrap();
    assert_eq!(loaded.playtime_games, 1);
    assert_eq!(
        steam.refreshes.load(std::sync::atomic::Ordering::SeqCst),
        before
    );
    assert_eq!(
        b.userdata.snapshot().playtime[&steam_key].total_minutes,
        150
    );
}

#[test]
fn steam_playtime_sync_surfaces_newer_game_in_recent_and_undismisses_on_new_play() {
    crate::tests::isolate_paths();
    let steam = FakePlaytimeStore::new(Runner::Steam, true);
    steam
        .games
        .lock()
        .push(steam_game("620991", "Portal 2 Sync Test"));
    let gog = FakePlaytimeStore::new(Runner::Gog, true);
    gog.games.lock().push(Arc::new(GameInfo {
        runner: Some(Runner::Gog),
        app_name: "900991".into(),
        title: "Witcher Sync Test".into(),
        is_installed: true,
        ..Default::default()
    }));

    let s = steam.clone();
    let g = gog.clone();
    let b = Backend::start_for_tests(move |_, _| vec![s as DynStore, g as DynStore]).unwrap();
    let rt = b.runtime();
    rt.block_on(b.refresh_all(false));

    let gog_id = GameId::new(Runner::Gog, "900991");
    let steam_id = GameId::new(Runner::Steam, "620991");

    // User launched Witcher in Irori earlier.
    b.userdata.update(Some(&gog_id), |d| {
        d.recent = vec![gog_id.key()];
        d.playtime.insert(
            gog_id.key(),
            PlaytimeRecord {
                total_minutes: 60,
                last_played: Some("2026-02-01T10:00:00Z".into()),
                ..Default::default()
            },
        );
    });

    // User plays Portal 2 on Steam more recently, then syncs playtime.
    steam
        .last_played
        .lock()
        .insert("620991".into(), "2026-02-01T15:00:00Z".into());
    let report = rt
        .block_on(b.sync_store_playtime_for(&Runner::Steam))
        .unwrap();
    assert_eq!(report.last_played_games, 1);

    let recent_ids: Vec<GameId> = b.recent_games(false).into_iter().map(|g| g.id()).collect();
    assert_eq!(recent_ids, vec![steam_id.clone(), gog_id.clone()]);

    // Dismissing Portal 2 keeps it out across re-syncs with the same timestamp.
    b.userdata.remove_recent(&steam_id);
    let again = rt
        .block_on(b.sync_store_playtime_for(&Runner::Steam))
        .unwrap();
    assert_eq!(again.last_played_games, 0);
    let after_dismiss: Vec<GameId> = b.recent_games(false).into_iter().map(|g| g.id()).collect();
    assert_eq!(after_dismiss, vec![gog_id.clone()]);

    // Playing Portal 2 again on Steam (strictly newer timestamp) brings it back to Recent.
    steam
        .last_played
        .lock()
        .insert("620991".into(), "2026-02-02T12:00:00Z".into());
    let newer = rt
        .block_on(b.sync_store_playtime_for(&Runner::Steam))
        .unwrap();
    assert_eq!(newer.last_played_games, 1);
    let after_replay: Vec<GameId> = b.recent_games(false).into_iter().map(|g| g.id()).collect();
    assert_eq!(after_replay, vec![steam_id, gog_id]);
}
