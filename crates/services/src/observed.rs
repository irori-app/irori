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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pass {
    Discover,
    Signal,
    Validate,
    Recover,
}

/// Keep an absolute time: a three-second heartbeat must not starve
/// discovery of a second game. With a healthy event source no timer runs.
#[derive(Default)]
struct Recovery {
    deadline: Option<tokio::time::Instant>,
    misses: u32,
}
impl Recovery {
    fn update(
        &mut self,
        origin: Origin,
        degraded: bool,
        pass: Pass,
        changed: bool,
        now: tokio::time::Instant,
    ) {
        if !degraded {
            *self = Self::default();
            return;
        }
        if pass == Pass::Validate && self.deadline.is_some() {
            return;
        }
        // Only a live program index with incomplete event coverage needs
        // this safety net. A targeted signal must not postpone it indefinitely.
        if origin == Origin::External {
            if self.deadline.is_none() || matches!(pass, Pass::Recover | Pass::Discover) {
                self.deadline = Some(now + Duration::from_secs(5));
            }
            return;
        }
        self.misses = if pass == Pass::Recover && !changed {
            (self.misses + 1).min(2)
        } else {
            0
        };
        self.deadline = Some(now + Duration::from_secs(15 << self.misses));
    }
    async fn wait(&self) {
        if let Some(at) = self.deadline {
            tokio::time::sleep_until(at).await
        } else {
            std::future::pending::<()>().await
        }
    }
}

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

    fn allows_observation(&self, id: &GameId) -> bool {
        !self.concealed(id)
            && !self
                .settings
                .overrides(id)
                .0
                .get("iroriIgnoreExternal")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
    }

    fn observer(&self, origin: Origin, wake: Arc<Notify>) -> Option<Box<dyn Observer>> {
        match origin {
            Origin::Steam => {
                if !self.library().all_games().any(|game| {
                    game.runner_ref() == &Runner::Steam
                        && game.is_installed
                        && !game.is_dlc
                        && self.allows_observation(&game.id())
                }) {
                    return None;
                }
                self.store(&Runner::Steam)?
                    .observe_activity(ObserverOptions {
                        wake,
                        local_time: timestamp,
                    })
            }
            Origin::External => {
                let lib = self.library();
                irori_platform::external::Programs::build(
                    lib.all_games(),
                    |id| self.settings.game_string_override(id, "targetExe"),
                    |id| self.allows_observation(id),
                    wake,
                    || {
                        let state = irori_engines::state::load();
                        let mut programs: Vec<_> = state.custom.into_values().collect();
                        programs.extend(state.managed.into_values().flatten().map(|i| i.program));
                        let packages = irori_engines::engines()
                            .iter()
                            .filter_map(|m| m.flatpak_id().map(str::to_owned))
                            .collect();
                        (programs, packages)
                    },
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
        let mut recovery = Recovery::default();
        let mut pass = Pass::Discover;
        #[cfg(windows)]
        let mut native =
            irori_platform::external::NativeSignals::start(wake.clone(), origin == Origin::Steam);
        loop {
            // notify_waiters does not store a permit. Register before the
            // scan so activation or resume during a long scan is not lost.
            let refresh = self.activity_refresh.notified();
            let b = self.clone();
            #[cfg(windows)]
            let (targets, apps) = {
                if pass == Pass::Recover && !native.available() {
                    native = irori_platform::external::NativeSignals::start(
                        wake.clone(),
                        origin == Origin::Steam,
                    );
                }
                native.drain(pass != Pass::Validate)
            };
            #[cfg(not(windows))]
            let targets: Vec<u32> = Vec::new();
            let result = self
                .spawn_blocking(move || {
                    let lib = b.library();
                    #[cfg(windows)]
                    observer.running_apps(&apps);
                    let mut found = match pass {
                        Pass::Signal => observer.signal(&targets),
                        Pass::Validate => observer.scan(false),
                        Pass::Recover => observer.recover(),
                        Pass::Discover => observer.scan(true),
                    };
                    found.retain(|(id, _)| {
                        lib.get(id).is_some_and(|g| g.is_installed && !g.is_dlc)
                            && b.allows_observation(id)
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
            let changed = found.iter().any(|(id, _)| !leases.0.contains_key(id));
            #[cfg(windows)]
            native.watch(found.iter().map(|(_, pid)| *pid));
            recovery.update(
                origin,
                observer.degraded(),
                pass,
                changed,
                tokio::time::Instant::now(),
            );
            // Mark before claiming so a concurrent release is never missed.
            changes.mark_unchanged();
            leases.apply(&self.session_events, origin, found);
            pass = tokio::select! {
                ()=wake.notified()=>Pass::Signal,
                ()=refresh=>Pass::Discover,
                ()=recovery.wait()=>Pass::Recover,
                Ok(())=leases.recheck(&mut changes),if active=>Pass::Validate,
            };
            if pass == Pass::Signal {
                // Retain a focus or resume signal during the coalescing delay.
                tokio::select! {
                    ()=self.activity_refresh.notified()=>pass=Pass::Discover,
                    ()=tokio::time::sleep(Duration::from_millis(120))=>{}
                }
            }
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
                        Ok(Event::EnginesChanged) if origin==Origin::External && key.is_some()=>break,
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
