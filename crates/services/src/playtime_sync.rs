//! Store-side playtime, last-played, and play-count synchronization.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use irori_core::game::PlaytimeRecord;
use irori_core::{DynStore, GameId, GameInfo, Runner};

use crate::Backend;
use crate::userdata::{UserData, UserDataService};

/// Merge carried-over playtime from `old` into `new` (summing durations and play counts,
/// keeping the widest first/last played span).
pub(crate) fn carry_over_playtime(new: &mut PlaytimeRecord, old: PlaytimeRecord) {
    let seconds = new.extra_seconds + old.extra_seconds;
    new.total_minutes += old.total_minutes + seconds / 60;
    new.extra_seconds = seconds % 60;
    new.last_played = new.last_played.take().max(old.last_played);
    new.first_played = match (new.first_played.take(), old.first_played) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    new.play_count = match (new.play_count, old.play_count) {
        (Some(a), Some(b)) => Some(a.saturating_add(b)),
        (a, b) => a.or(b),
    };
}

/// Merge a backup's playtime fields into `c` at `seconds` (widest first/last span and max play count).
pub fn merge_backup_playtime_record(c: &mut PlaytimeRecord, b: &PlaytimeRecord, seconds: u64) {
    c.total_minutes = seconds / 60;
    c.extra_seconds = seconds % 60;
    c.last_played = c.last_played.clone().max(b.last_played.clone());
    c.first_played = match (c.first_played.take(), b.first_played.clone()) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (x, y) => x.or(y),
    };
    c.play_count = c.play_count.max(b.play_count);
}

fn grown_play_counts(
    data: &UserData,
    runner: Runner,
    games: &[Arc<GameInfo>],
    counts: &HashMap<String, u32>,
) -> Vec<(String, u32)> {
    let dlc: HashSet<&str> = games
        .iter()
        .filter(|g| g.is_dlc)
        .map(|g| g.app_name.as_str())
        .collect();
    let mut updates: Vec<(String, u32)> = Vec::new();
    for (app, &count) in counts {
        if count == 0 || dlc.contains(app.as_str()) {
            continue;
        }
        let key = GameId::new(runner.clone(), app.as_str()).key();
        let current = data
            .playtime
            .get(&key)
            .and_then(|r| r.play_count)
            .unwrap_or(0);
        if count > current {
            updates.push((key, count));
        }
    }
    updates
}

fn apply_play_count_updates(data: &mut UserData, updates: &[(String, u32)]) {
    for (key, count) in updates {
        let rec = data.playtime.entry(key.clone()).or_default();
        rec.play_count = Some(rec.play_count.unwrap_or(0).max(*count));
    }
}

impl UserDataService {
    /// Take a store's play counts (launches reported by the store, by app name)
    /// into account, keeping the larger count per game and ignoring DLC.
    /// Writes only when at least one count grew; returns how many did.
    fn merge_store_play_count(
        &self,
        runner: Runner,
        games: &[Arc<GameInfo>],
        counts: &HashMap<String, u32>,
    ) -> usize {
        let data = self.snapshot();
        let updates = grown_play_counts(&data, runner, games, counts);
        if !updates.is_empty() {
            self.update(None, |d| apply_play_count_updates(d, &updates));
        }
        updates.len()
    }
}

/// Result of pulling playtime totals, last-played timestamps, and play counts
/// from a store into Irori's user data.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PlaytimeSyncReport {
    /// Games whose total playtime grew from the store's records.
    pub playtime_games: usize,
    /// Games whose last-played timestamp moved forward from the store's records.
    pub last_played_games: usize,
    /// Games whose play count grew from the store's records.
    pub play_count_games: usize,
}

impl PlaytimeSyncReport {
    /// Whether any playtime field changed for any game.
    pub(crate) fn changed(self) -> bool {
        self.playtime_games > 0 || self.last_played_games > 0 || self.play_count_games > 0
    }

    /// Best summary count of updated games for user-facing feedback.
    pub fn updated_games(self) -> usize {
        self.playtime_games
            .max(self.last_played_games)
            .max(self.play_count_games)
    }
}

impl Backend {
    /// Take one store's own playtime totals, last-played times, and play counts
    /// into Irori's user data.
    pub(crate) async fn sync_single_store_playtime(&self, store: &DynStore) -> PlaytimeSyncReport {
        let mut report = PlaytimeSyncReport::default();
        let games = store.games();
        match store.remote_playtime().await {
            Ok(totals) if !totals.is_empty() => {
                let grown = self
                    .userdata
                    .merge_store_playtime(store.runner(), &games, &totals);
                if grown > 0 {
                    report.playtime_games = grown;
                    tracing::info!(
                        "{} playtime: {grown} games had more time recorded there",
                        store.runner().store_name()
                    );
                }
            }
            Ok(_) => {}
            Err(e) => tracing::warn!("{} playtime: {e:#}", store.runner().store_name()),
        }
        match store.remote_last_played().await {
            Ok(times) if !times.is_empty() => {
                let updated = self
                    .userdata
                    .merge_store_last_played(store.runner(), &games, &times);
                if updated > 0 {
                    report.last_played_games = updated;
                }
            }
            Ok(_) => {}
            Err(e) => tracing::warn!("{} last played: {e:#}", store.runner().store_name()),
        }
        let counts: HashMap<String, u32> = games
            .iter()
            .filter(|g| !g.is_dlc)
            .filter_map(|g| {
                store
                    .remote_play_count(&g.app_name)
                    .map(|count| (g.app_name.clone(), count))
            })
            .collect();
        if !counts.is_empty() {
            let updated = self
                .userdata
                .merge_store_play_count(store.runner(), &games, &counts);
            if updated > 0 {
                report.play_count_games = updated;
            }
        }
        report
    }

    /// Take every logged-in store's own playtime totals, last-played times,
    /// and play counts into Irori's user data. When `offline` is true, only
    /// stores whose local data can be read offline are synced.
    pub(crate) async fn sync_store_playtime(&self, offline: bool) -> bool {
        let mut changed = false;
        for store in self
            .stores()
            .into_iter()
            .filter(|s| s.is_logged_in())
            .filter(|s| !offline || s.descriptor().capabilities.refreshes_offline)
        {
            if self.sync_single_store_playtime(&store).await.changed() {
                changed = true;
            }
        }
        changed
    }

    /// Pull already-loaded playtime, last-played timestamps, and play counts
    /// from `runner` without triggering a full store refresh, rebuilding the
    /// library if any game changed.
    pub async fn sync_store_playtime_for(
        &self,
        runner: &Runner,
    ) -> anyhow::Result<PlaytimeSyncReport> {
        let store = self
            .store(runner)
            .ok_or_else(|| anyhow::anyhow!("{runner} is not available"))?;
        if !store.is_logged_in() {
            return Ok(PlaytimeSyncReport::default());
        }
        let report = self.sync_single_store_playtime(&store).await;
        if report.changed() {
            self.rebuild_library();
        }
        Ok(report)
    }

    /// Refresh `runner` and immediately pull its playtime, last-played
    /// timestamps, and play counts into Irori's user data.
    pub async fn sync_store_playtime_now(
        &self,
        runner: &Runner,
    ) -> anyhow::Result<PlaytimeSyncReport> {
        let store = self
            .store(runner)
            .ok_or_else(|| anyhow::anyhow!("{runner} is not available"))?;
        let refreshes_offline = store.descriptor().capabilities.refreshes_offline;
        if !refreshes_offline {
            self.ensure_online()?;
        }
        let result = store.refresh(true).await;
        self.note_login(runner, result.as_ref().err());
        result?;
        let report = if (!self.working_offline() || refreshes_offline) && store.is_logged_in() {
            self.sync_single_store_playtime(&store).await
        } else {
            PlaytimeSyncReport::default()
        };
        self.rebuild_library();
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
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
    impl irori_core::Store for FakePlaytimeStore {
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
            _: irori_core::OpContext,
        ) -> anyhow::Result<irori_core::Outcome> {
            anyhow::bail!("unused")
        }
        async fn update(
            &self,
            _: &str,
            _: &irori_core::UpdateRequest,
            _: irori_core::OpContext,
        ) -> anyhow::Result<irori_core::Outcome> {
            anyhow::bail!("unused")
        }
        async fn repair(
            &self,
            _: &str,
            _: irori_core::OpContext,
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
            _: &irori_core::LaunchRequest,
            _: irori_core::OpContext,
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
        b.settings
            .update_app(|a| a.network_mode = irori_core::net::NetworkMode::Offline);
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
        let after_dismiss: Vec<GameId> =
            b.recent_games(false).into_iter().map(|g| g.id()).collect();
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
}
