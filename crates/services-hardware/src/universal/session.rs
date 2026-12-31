//! One owner for a controller route. PadForge's profile selection is global,
//! so serialize external launches even when they use different physical pads.
use super::{TIMEOUT, check};
use anyhow::{Context, Result, ensure};
use irori_core::Paths;
use irori_core_io::json_store;
use irori_platform::controller_link::{self, Change, Snapshot};
use irori_settings_schema::controller_prefs::universal::{Mode, Preferences};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::time::timeout;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Native,
    Fallback,
    External,
    Off,
    Conflict,
}

impl Route {
    pub fn native(self) -> bool {
        matches!(self, Self::Native | Self::Fallback)
    }
}
#[derive(Serialize, Deserialize)]
struct Record {
    change: Change,
    pid: Option<u32>,
    confirmed: bool,
    #[serde(default)]
    pending_until: Option<u64>,
}
struct Lease {
    _guard: File,
    path: PathBuf,
    record: Record,
}
pub struct Session {
    pub route: Route,
    lease: Option<Lease>,
    native_guard: Option<File>,
}

trait Endpoint: Sync {
    fn read(&self, state: &Snapshot) -> impl Future<Output = Result<Snapshot>> + Send;
    fn set(&self, from: &Snapshot, state: &Snapshot) -> impl Future<Output = Result<()>> + Send;
}
struct Host;
impl Endpoint for Host {
    async fn read(&self, state: &Snapshot) -> Result<Snapshot> {
        controller_link::read(state).await
    }
    async fn set(&self, from: &Snapshot, state: &Snapshot) -> Result<()> {
        controller_link::set(from, state).await
    }
}
fn root() -> PathBuf {
    Paths::get().controller_dir()
}
fn journal(root: &Path) -> PathBuf {
    root.join(format!("session-{}.json", std::env::consts::OS))
}
fn lock_file(root: &Path) -> std::io::Result<File> {
    std::fs::create_dir_all(root)?;
    File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("external.lock"))
}
fn reserve(root: &Path) -> Result<File> {
    let lock = lock_file(root)?;
    lock.try_lock().context("controller already in use")?;
    Ok(lock)
}
async fn verified_set(endpoint: &impl Endpoint, from: &Snapshot, state: &Snapshot) -> Result<()> {
    timeout(TIMEOUT, async {
        endpoint.set(from, state).await?;
        // InputPlumber queues output recreation independently of the method reply.
        loop {
            if endpoint
                .read(state)
                .await
                .is_ok_and(|actual| actual == *state)
            {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
    })
    .await?
}

impl Lease {
    fn save_journal(&self) -> Result<()> {
        json_store::write(&self.path, &self.record)
    }
    // A server may acknowledge a delayed permission request after a failed launch.
    // Keep the exclusive lease until the reply has settled, even on cancellation.
    async fn settle(self, endpoint: &impl Endpoint) -> Result<()> {
        let deadline = self
            .record
            .pending_until
            .context("missing confirmation deadline")?;
        let mut backoff = Duration::from_millis(250);
        while irori_core::util::unix_now() < deadline {
            tokio::time::sleep(backoff).await;
            if self.restore(endpoint).await.is_ok() {
                return Ok(());
            }
            backoff = (backoff * 2).min(Duration::from_secs(4));
        }
        self.restore(endpoint).await
    }

    fn clear(&self) -> Result<()> {
        std::fs::remove_file(&self.path)?;
        Ok(())
    }
    async fn restore(&self, endpoint: &impl Endpoint) -> Result<()> {
        let change = &self.record.change;
        let live = timeout(TIMEOUT, endpoint.read(&change.after)).await??;
        if live == change.after {
            verified_set(endpoint, &change.after, &change.before).await?;
        } else if live == change.before {
            // An unanswered request can still apply later. Leave it for recovery.
            ensure!(
                self.record.confirmed
                    || self
                        .record
                        .pending_until
                        .is_some_and(|deadline| irori_core::util::unix_now() >= deadline),
                "unconfirmed change"
            );
        } else {
            // Another program or the user took over. Never undo their choice.
            ensure!(self.record.confirmed, "unknown controller state");
            tracing::info!("controller layout changed outside Irori");
        }
        self.clear()
    }
}

impl Session {
    fn plain(route: Route) -> Self {
        Self {
            route,
            lease: None,
            native_guard: None,
        }
    }

    pub fn native() -> Self {
        Self::shared(Route::Native)
    }
    fn shared(route: Route) -> Self {
        let Some(paths) = Paths::try_get() else {
            return Self::plain(route);
        };
        Self::shared_in(route, &paths.controller_dir())
    }
    fn shared_in(route: Route, root: &Path) -> Self {
        let Ok(lock) = lock_file(root) else {
            // Preserve native input on read-only installs only when no pending
            // external switch could be hidden by the failed lock open.
            return Self::plain(if matches!(journal(root).try_exists(), Ok(false)) {
                route
            } else {
                Route::Conflict
            });
        };
        if lock.try_lock_shared().is_err() || journal(root).try_exists().unwrap_or(true) {
            return Self::plain(Route::Conflict);
        }
        Self {
            route,
            lease: None,
            native_guard: Some(lock),
        }
    }
    pub async fn start(mode: Mode, prefs: &Preferences, profile: &str, can_follow: bool) -> Self {
        let session = Self::select(mode, prefs, profile, can_follow).await;
        if session.route.native() && session.native_guard.is_none() {
            return Self::shared(session.route);
        }
        session
    }
    async fn select(mode: Mode, prefs: &Preferences, profile: &str, can_follow: bool) -> Self {
        if mode == Mode::Off {
            return Self::plain(Route::Off);
        }
        if mode == Mode::Native {
            return Self::plain(Route::Native);
        }
        if !can_follow {
            return Self::plain(Route::Fallback);
        }
        let Some(layout) = prefs.resolve(profile) else {
            return Self::plain(Route::Fallback);
        };
        Self::external_in(&layout, &root()).await
    }

    async fn external_in(layout: &super::Layout, root: &Path) -> Self {
        let Ok(lock) = reserve(root) else {
            // A game using native remaps can coexist with another native game.
            // An exclusive owner or a pending journal still blocks both routes.
            return Self::shared_in(Route::Fallback, root);
        };
        let path = journal(root);
        if path.try_exists().unwrap_or(true) {
            return Self::plain(Route::Conflict);
        }
        let change = match check(layout).await {
            Ok(c) => c,
            Err(error) => {
                tracing::warn!("controller profile unavailable: {error:#}");
                return Self::plain(if error.is::<controller_link::Occupied>() {
                    Route::Conflict
                } else {
                    Route::Fallback
                });
            }
        };
        Self::apply(
            Lease {
                _guard: lock,
                path,
                record: Record {
                    change,
                    pid: None,
                    confirmed: false,
                    pending_until: None,
                },
            },
            &Host,
        )
        .await
    }

    async fn apply(mut lease: Lease, endpoint: &impl Endpoint) -> Self {
        let change = &lease.record.change;
        // Refuse to replace a profile that changed during preflight.
        if !matches!(timeout(TIMEOUT,endpoint.read(&change.before)).await,Ok(Ok(s)) if s==change.before)
        {
            return Self::plain(Route::Conflict);
        }
        if change.before != change.after {
            lease.record.pending_until =
                Some(irori_core::util::unix_now() + if cfg!(windows) { 130 } else { 12 });
            if lease.save_journal().is_err() {
                return Self::plain(Route::Fallback);
            }
            if let Err(err) = verified_set(endpoint, &change.before, &change.after).await {
                tracing::warn!("controller activation not confirmed: {err:#}");
                if err.is::<controller_link::Rejected>() {
                    // An explicit refusal is final. Still verify the old state.
                    lease.record.pending_until = Some(irori_core::util::unix_now());
                }
                let route = if lease.restore(endpoint).await.is_ok() {
                    Route::Fallback
                } else {
                    drop(irori_core::task::spawn(async move {
                        if let Err(err) = lease.settle(&Host).await {
                            tracing::warn!("late controller reply: {err:#}")
                        }
                    }));
                    Route::Conflict
                };
                return Self::plain(route);
            }
            lease.record.confirmed = true;
            lease.record.pending_until = None;
            if let Err(error) = lease.save_journal() {
                tracing::warn!("controller journal: {error:#}")
            }
        }
        Self {
            route: Route::External,
            lease: Some(lease),
            native_guard: None,
        }
    }

    /// A preview uses the exact saved revision and an existing local grant.
    /// Closing the editor drops the sender. The worker must finish the restore
    /// even when its UI receiver goes away during device negotiation.
    pub async fn trial(
        layout: super::Layout,
        cancel: tokio::sync::oneshot::Receiver<()>,
    ) -> Result<()> {
        let mut prefs = Preferences::default();
        if prefs.resolve(&layout.id).is_none() {
            ensure!(
                prefs.insert(serde_json::to_value(&layout)?),
                "invalid profile"
            );
        }
        ensure!(
            prefs.resolve(&layout.id).as_ref() == Some(&layout),
            "revision mismatch"
        );
        let mut cancel = cancel;
        if !matches!(
            cancel.try_recv(),
            Err(tokio::sync::oneshot::error::TryRecvError::Empty)
        ) {
            return Ok(());
        }
        let session = Self::start(Mode::External, &prefs, &layout.id, true).await;
        session
            .wait_for_trial(cancel, Duration::from_secs(15), &Host)
            .await
    }

    async fn wait_for_trial(
        mut self,
        cancel: tokio::sync::oneshot::Receiver<()>,
        limit: Duration,
        endpoint: &impl Endpoint,
    ) -> Result<()> {
        ensure!(self.route == Route::External, "controller unavailable");
        self.started(std::process::id());
        // Both explicit cancellation and a dropped sender release the controller.
        let _outcome = timeout(limit, cancel).await;
        self.finish_with(endpoint).await
    }

    pub fn started(&mut self, pid: u32) {
        if let Some(lease) = self.lease.as_mut()
            && lease.record.change.before != lease.record.change.after
        {
            lease.record.pid = Some(pid);
            if let Err(error) = lease.save_journal() {
                tracing::warn!("controller process journal: {error:#}")
            }
        }
    }

    /// A missing service does not stop a running game. Report a loss once,
    /// then recheck the original device before attempting cleanup on exit.
    pub async fn follow<T>(&self, game: impl Future<Output = T>, lost: impl FnOnce()) -> T {
        let Some(lease) = &self.lease else {
            return game.await;
        };
        let expected = &lease.record.change.after;
        let monitor = async {
            loop {
                tokio::time::sleep(Duration::from_secs(15)).await;
                if !matches!(timeout(TIMEOUT,Host.read(expected)).await,Ok(Ok(s)) if s==*expected) {
                    return;
                }
            }
        };
        tokio::pin!(game);
        tokio::select! {
            result=&mut game=>result,
            ()=Box::pin(monitor)=>{lost();game.await}
        }
    }
    pub async fn restore_after_game(self) -> Result<()> {
        self.finish_with(&Host).await
    }
    async fn finish_with(mut self, endpoint: &impl Endpoint) -> Result<()> {
        if let Some(lease) = self.lease.take()
            && lease.record.change.before != lease.record.change.after
        {
            lease.restore(endpoint).await?;
        }
        Ok(())
    }
}

/// Recovery is only attempted when the launching process has released its lock
/// and the original game is gone. A missing PID is not proof that it exited.
pub async fn recover() -> Result<()> {
    let root = root();
    let path = journal(&root);
    if !path.try_exists()? {
        return Ok(());
    }
    let guard = reserve(&root)?;
    let Some(record) = json_store::read::<Record>(&path)? else {
        return Ok(());
    };
    if !record.confirmed && record.pending_until.is_some() {
        return Lease {
            _guard: guard,
            path,
            record,
        }
        .settle(&Host)
        .await;
    }
    let pid = record.pid.context("unconfirmed controller session")?;
    ensure!(pid > 0 && pid <= i32::MAX as u32, "unknown owner");
    #[cfg(unix)]
    ensure!(
        !irori_core_io::process::group_alive(pid),
        "game group still active"
    );
    let mut sys = sysinfo::System::new()?;
    let id = sysinfo::Pid::from_u32(pid);
    sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[id]), true);
    ensure!(sys.process(id).is_none(), "game still active");
    Lease {
        _guard: guard,
        path,
        record,
    }
    .restore(&Host)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;
    struct Fake {
        live: Mutex<Snapshot>,
        lose_ack: bool,
    }
    impl Endpoint for Fake {
        async fn read(&self, _: &Snapshot) -> Result<Snapshot> {
            Ok(self.live.lock().clone())
        }
        async fn set(&self, from: &Snapshot, state: &Snapshot) -> Result<()> {
            assert_eq!(*self.live.lock(), *from);
            *self.live.lock() = state.clone();
            ensure!(!self.lose_ack || state.profile != "game", "reply lost");
            Ok(())
        }
    }
    fn setup(root: &Path, lose_ack: bool) -> (Lease, Fake) {
        let before = Snapshot {
            device: "a".into(),
            profile: "desktop".into(),
            outputs: vec![],
        };
        let after = Snapshot {
            profile: "game".into(),
            ..before.clone()
        };
        let fake = Fake {
            live: Mutex::new(before.clone()),
            lose_ack,
        };
        let lease = Lease {
            _guard: reserve(root).unwrap(),
            path: journal(root),
            record: Record {
                change: Change { before, after },
                pid: None,
                confirmed: false,
                pending_until: None,
            },
        };
        (lease, fake)
    }
    #[tokio::test]
    async fn no_external_calls_by_default() {
        for (mode, route) in [
            (Mode::Native, Route::Native),
            (Mode::Off, Route::Off),
            (Mode::External, Route::Fallback),
            (Mode::Auto, Route::Fallback),
        ] {
            let session = Session::start(mode, &Preferences::default(), "", false).await;
            assert_eq!(session.route, route);
        }
    }
    #[tokio::test]
    async fn late_approval_after_cancel_is_reversed() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut lease, host) = setup(tmp.path(), false);
        lease.record.pending_until = Some(irori_core::util::unix_now() + 12);
        lease.save_journal().unwrap();
        assert!(lease.restore(&host).await.is_err());
        assert!(journal(tmp.path()).exists());
        *host.live.lock() = lease.record.change.after.clone();
        lease.settle(&host).await.unwrap();
        assert_eq!(host.live.lock().profile, "desktop");
        assert!(!journal(tmp.path()).exists());
    }

    #[test]
    fn failed_lock_open_never_bypasses_an_existing_journal() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir(root.join("external.lock")).unwrap();
        std::fs::write(journal(root), b"pending").unwrap();
        assert_eq!(
            Session::shared_in(Route::Fallback, root).route,
            Route::Conflict
        );
    }

    #[test]
    fn shared_native_reservations_are_exclusive_with_external_sessions() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let native = Session::shared_in(Route::Native, root);
        assert_eq!(native.route, Route::Native);
        assert_eq!(
            Session::shared_in(Route::Fallback, root).route,
            Route::Fallback
        );
        assert!(reserve(root).is_err());
        drop(native);
        let _exclusive = reserve(root).unwrap();
        assert_eq!(
            Session::shared_in(Route::Native, root).route,
            Route::Conflict
        );
    }

    #[tokio::test]
    async fn a_native_game_allows_safe_fallback_but_external_ownership_blocks_it() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let layout = Preferences::default()
            .resolve(irori_settings_schema::controller_prefs::universal::SWAP)
            .unwrap();
        let first = Session::shared_in(Route::Native, root);
        let second = Session::external_in(&layout, root).await;
        assert_eq!(second.route, Route::Fallback);
        drop(first);
        assert!(reserve(root).is_err());
        drop(second);
        let (lease, _) = setup(root, false);
        assert_eq!(
            Session::external_in(&layout, root).await.route,
            Route::Conflict
        );
        lease.save_journal().unwrap();
        drop(lease);
        assert_eq!(
            Session::external_in(&layout, root).await.route,
            Route::Conflict
        );
        assert!(journal(root).exists());
    }

    #[tokio::test]
    async fn expired_request_clears_only_when_old_state_is_known() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut lease, host) = setup(tmp.path(), false);
        lease.record.pending_until = Some(irori_core::util::unix_now());
        lease.save_journal().unwrap();
        host.live.lock().profile = "manual".into();
        assert!(lease.restore(&host).await.is_err());
        assert_eq!(host.live.lock().profile, "manual");
        *host.live.lock() = lease.record.change.before.clone();
        lease.restore(&host).await.unwrap();
        assert!(!journal(tmp.path()).exists());
    }
    #[tokio::test]
    async fn lost_reply_restores_before_falling_back() {
        let tmp = tempfile::tempdir().unwrap();
        let (lease, host) = setup(tmp.path(), true);
        let session = Session::apply(lease, &host).await;
        assert_eq!(session.route, Route::Fallback);
        assert_eq!(host.live.lock().profile, "desktop");
        assert!(!journal(tmp.path()).exists());
    }
    #[tokio::test]
    async fn trial_restores_on_timeout_cancel_and_editor_drop_and_respects_manual_changes() {
        let tmp = tempfile::tempdir().unwrap();
        for case in ["timeout", "cancel", "drop", "manual"] {
            let (lease, host) = setup(tmp.path(), false);
            let session = Session::apply(lease, &host).await;
            assert_eq!(host.live.lock().profile, "game");
            if case == "manual" {
                host.live.lock().profile = "manual".into();
            }
            let (stop, cancel) = tokio::sync::oneshot::channel();
            match case {
                "cancel" => stop.send(()).unwrap(),
                "drop" => drop(stop),
                _ => {}
            }
            let limit = if matches!(case, "timeout" | "manual") {
                Duration::ZERO
            } else {
                Duration::from_secs(10)
            };
            timeout(
                Duration::from_secs(1),
                session.wait_for_trial(cancel, limit, &host),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(
                host.live.lock().profile,
                if case == "manual" {
                    "manual"
                } else {
                    "desktop"
                }
            );
            assert!(!journal(tmp.path()).exists());
            assert!(reserve(tmp.path()).is_ok());
        }
    }

    #[tokio::test]
    async fn repeated_sessions_restore_without_overwriting_user_changes() {
        let tmp = tempfile::tempdir().unwrap();
        for change in [false, false, true] {
            let (lease, host) = setup(tmp.path(), false);
            let mut session = Session::apply(lease, &host).await;
            assert_eq!(session.route, Route::External);
            assert!(reserve(tmp.path()).is_err());
            session.started(52);
            assert_eq!(
                json_store::read::<Record>(&journal(tmp.path()))
                    .unwrap()
                    .unwrap()
                    .pid,
                Some(52)
            );
            if change {
                host.live.lock().profile = "manual".into()
            }
            session.lease.take().unwrap().restore(&host).await.unwrap();
            assert_eq!(
                host.live.lock().profile,
                if change { "manual" } else { "desktop" }
            );
            assert!(!journal(tmp.path()).exists());
        }
    }
}
