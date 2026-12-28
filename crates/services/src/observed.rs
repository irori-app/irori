//! Optional read-only activity. A disabled source has no timer, file
//! watch, process scan or index. Each origin owns only its observation
//! leases. Dropping them cannot stop a process or run session teardown.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::{Local, NaiveDateTime, TimeZone};
use irori_core::activity::{
    Observer, ObserverOptions, Origin, Phase, ProcessId, Publisher, Session, Snapshot,
};
use irori_core::{Event, GameId, Runner};
use tokio::sync::{Notify, broadcast, watch};

use crate::Backend;

type Matches = Vec<(GameId, ProcessId)>;

fn timestamp(value: &str) -> Option<u64> {
    let local = NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S").ok()?;
    Local
        .from_local_datetime(&local)
        .single()?
        .timestamp()
        .try_into()
        .ok()
}

#[derive(Default)]
struct Observations(HashMap<GameId, Session>);

impl Observations {
    async fn recheck(
        &self,
        changes: &mut watch::Receiver<Arc<Snapshot>>,
    ) -> Result<(), watch::error::RecvError> {
        if self.0.is_empty() {
            // Another session already owns these matches. Its watcher
            // handles liveness. Revalidate the known PIDs on release.
            changes.changed().await
        } else {
            tokio::time::sleep(Duration::from_secs(3)).await;
            Ok(())
        }
    }

    fn apply(&mut self, source: &Publisher, origin: Origin, mut matches: Matches) {
        matches.sort_by_key(|(_, id)| (id.started, id.pid));
        let mut owners = HashMap::new();
        for (game, pid) in &matches {
            owners
                .entry(*pid)
                .and_modify(|owner: &mut Option<&GameId>| {
                    if *owner != Some(game) {
                        *owner = None;
                    }
                })
                .or_insert(Some(game));
        }
        let mut next = HashMap::new();
        for (game, id) in &matches {
            if owners.get(id) == Some(&Some(game)) {
                next.entry(game.clone()).or_insert(*id);
            }
        }
        // Keep a single lease across a launcher handoff. The publisher
        // rejects games already being prepared, played or finalized locally.
        self.0.retain(|_, lease| lease.current());
        for (game, id) in &next {
            if let Some(session) = self.0.get(game) {
                session.updater().transition(Phase::Playing, Some(*id));
            } else if let Some(session) = source.begin(game, origin, Some(*id)) {
                self.0.insert(game.clone(), session);
            }
        }
        self.0.retain(|game, _| next.contains_key(game));
    }
}

#[derive(PartialEq, Eq)]
struct Config {
    library: u64,
    overrides: u64,
    steam_path: String,
}

impl Backend {
    pub(crate) async fn follow_games(&self) {
        self.adopt_sessions().await;
        self.sessions_adopted_tx.send_replace(true);
        if !self.isolated {
            tokio::join!(
                self.observe_games(Origin::Steam),
                self.observe_games(Origin::External)
            );
        }
    }

    fn observation_config(&self, origin: Origin) -> Option<Config> {
        let app = self.settings.app();
        match origin {
            Origin::Steam if app.observe_steam && app.steam_local => {}
            Origin::External if app.observe_programs => {}
            _ => return None,
        }
        Some(Config {
            library: self.library().revision,
            overrides: self.settings.game_settings_revision(),
            steam_path: app.default_steam_path.clone(),
        })
    }

    fn observer(&self, origin: Origin, wake: Arc<Notify>) -> Option<Box<dyn Observer>> {
        match origin {
            Origin::Steam => self
                .store(&Runner::Steam)?
                .observe_activity(ObserverOptions {
                    wake,
                    local_time: timestamp,
                }),
            Origin::External => {
                let lib = self.library();
                irori_platform::external::Programs::build(
                    lib.all_games(),
                    |id| self.settings.game_string_override(id, "targetExe"),
                    wake,
                )
            }
            _ => None,
        }
    }

    async fn run_observer(&self, origin: Origin, leases: &mut Observations, enabled: bool) {
        if !enabled {
            leases.0.clear();
            return std::future::pending().await;
        }
        let wake = Arc::new(Notify::new());
        let signal = wake.clone();
        let b = self.clone();
        let Ok(Some(mut observer)) = self
            .spawn_blocking(move || b.observer(origin, signal))
            .await
        else {
            leases.0.clear();
            return std::future::pending().await;
        };
        let mut changes = self.activity.subscribe();
        let mut full = true;
        loop {
            // notify_waiters does not store a permit. Register before the
            // scan so activation or resume during a long scan is not lost.
            let refresh = self.activity_refresh.notified();
            let b = self.clone();
            let result = self
                .spawn_blocking(move || {
                    let lib = b.library();
                    let mut found = observer.scan(full);
                    found.retain(|(id, _)| {
                        lib.get(id).is_some_and(|g| g.is_installed && !g.is_dlc)
                            && !b.concealed(id)
                            && !b
                                .settings
                                .overrides(id)
                                .0
                                .get("iroriIgnoreExternal")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false)
                    });
                    (observer, found)
                })
                .await;
            let Ok((source, found)) = result else {
                leases.0.clear();
                return std::future::pending().await;
            };
            observer = source;
            if self.observation_config(origin).is_none() {
                leases.0.clear();
                return;
            }
            let active = !found.is_empty();
            // Mark before claiming so a concurrent release is never missed.
            changes.mark_unchanged();
            leases.apply(&self.session_events, origin, found);
            full = tokio::select! {
                ()=wake.notified()=>{tokio::time::sleep(Duration::from_millis(120)).await;true}
                ()=refresh=>true,
                Ok(())=leases.recheck(&mut changes),if active=>false,
            };
        }
    }

    /// Restart on data invalidation, not every UI preference edit. A
    /// concurrent disable cancels the receiver of an in-flight scan before
    /// its stale result could be published.
    pub(crate) async fn observe_games(&self, origin: Origin) {
        let mut events = self.subscribe();
        let mut leases = Observations::default();
        loop {
            let key = self.observation_config(origin);
            let work = self.run_observer(origin, &mut leases, key.is_some());
            tokio::pin!(work);
            loop {
                tokio::select! {
                    biased;
                    event=events.recv()=>match event {
                        Err(broadcast::error::RecvError::Closed)=>return,
                        Ok(Event::SystemResumed)=>self.activity_refresh.notify_waiters(),
                        Err(broadcast::error::RecvError::Lagged(_))|Ok(Event::AccountChanged(_))=>break,
                        Ok(Event::LibraryUpdated(_) | Event::SettingsChanged | Event::GameSettingsChanged(_))
                            if self.observation_config(origin) != key => break,
                        _=>{}
                    },
                    ()=&mut work=>break,
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "observed_tests.rs"]
mod tests;
