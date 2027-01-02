//! Web direct downloads, BitTorrent (`aria2c`) supervision, cloud debrid
//! resolution, and archive/setup installation services for Irori.

#![forbid(unsafe_code)]

pub mod debrid;
pub mod web_downloads;

use std::future::Future;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use irori_core::EventBus;
use irori_services_userdata::{LibrarySnapshot, SettingsService};
use parking_lot::{Mutex, RwLock};
use tokio::runtime::Runtime;
use tokio::sync::Notify;

pub use web_downloads::{
    Aria2Status, DebridAccountInfo, DownloadSource, PostAction, SideloadBridge, SideloadCandidate,
    TorrentFileEntry, TorrentPreview, WebDownload, WebDownloadId, WebDownloadKind,
    WebDownloadRequest, WebDownloadSnapshot, WebDownloadState, WebDownloadTransport,
};

/// Shared handle to the web/BitTorrent/debrid download subsystem.
#[derive(Clone)]
pub struct WebDownloadsService(Arc<WebDownloadsInner>);

pub struct WebDownloadsInner {
    pub(crate) rt: &'static Runtime,
    pub bus: EventBus,
    pub settings: Arc<SettingsService>,
    pub(crate) library: Arc<RwLock<Arc<LibrarySnapshot>>>,
    pub(crate) online: Arc<AtomicBool>,
    pub(crate) isolated: bool,
    pub(crate) rate_limiter: irori_depot::SharedRateLimiter,
    pub web_downloads: Mutex<web_downloads::WebDownloadsState>,
    pub(crate) web_downloads_wake: Notify,
    pub(crate) web_downloads_progress_wake: Notify,
    pub(crate) web_extract_slots: Arc<tokio::sync::Semaphore>,
    pub aria2: Arc<web_downloads::aria2::Aria2Supervisor>,
    pub(crate) sideload_bridge: RwLock<Option<Arc<dyn web_downloads::SideloadBridge>>>,
    pub(crate) debrid: debrid::DebridState,
    pub(crate) on_reconcile_bandwidth: OnceLock<Arc<dyn Fn() + Send + Sync>>,
    pub(crate) on_current_aria2_cap: OnceLock<Arc<dyn Fn() -> u64 + Send + Sync>>,
    pub(crate) on_queue_ran: OnceLock<Arc<dyn Fn() + Send + Sync>>,
    pub(crate) on_stop_countdown: OnceLock<Arc<dyn Fn() + Send + Sync>>,
}

impl Deref for WebDownloadsService {
    type Target = WebDownloadsInner;
    fn deref(&self) -> &WebDownloadsInner {
        &self.0
    }
}

/// Shared runtime handles required to construct [`WebDownloadsService`].
pub struct WebDownloadsDeps {
    pub rt: &'static Runtime,
    pub bus: EventBus,
    pub settings: Arc<SettingsService>,
    pub library: Arc<RwLock<Arc<LibrarySnapshot>>>,
    pub online: Arc<AtomicBool>,
    pub isolated: bool,
    pub rate_limiter: irori_depot::SharedRateLimiter,
    pub allow_auto_start: bool,
}

impl WebDownloadsService {
    pub fn load(deps: WebDownloadsDeps) -> Self {
        Self(Arc::new(WebDownloadsInner {
            rt: deps.rt,
            bus: deps.bus,
            settings: deps.settings,
            library: deps.library,
            online: deps.online,
            isolated: deps.isolated,
            rate_limiter: deps.rate_limiter,
            web_downloads: Mutex::new(web_downloads::WebDownloadsState::load(
                deps.allow_auto_start,
            )),
            web_downloads_wake: Notify::new(),
            web_downloads_progress_wake: Notify::new(),
            web_extract_slots: Arc::new(tokio::sync::Semaphore::new(1)),
            aria2: web_downloads::aria2::Aria2Supervisor::new(),
            sideload_bridge: RwLock::new(None),
            debrid: Default::default(),
            on_reconcile_bandwidth: OnceLock::new(),
            on_current_aria2_cap: OnceLock::new(),
            on_queue_ran: OnceLock::new(),
            on_stop_countdown: OnceLock::new(),
        }))
    }

    pub fn set_reconcile_bandwidth(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        if self.on_reconcile_bandwidth.set(cb).is_err() {
            tracing::warn!("WebDownloadsService reconcile_bandwidth callback already wired");
        }
    }

    pub fn set_current_aria2_cap(&self, cb: Arc<dyn Fn() -> u64 + Send + Sync>) {
        if self.on_current_aria2_cap.set(cb).is_err() {
            tracing::warn!("WebDownloadsService current_aria2_cap callback already wired");
        }
    }

    pub fn set_queue_ran(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        if self.on_queue_ran.set(cb).is_err() {
            tracing::warn!("WebDownloadsService queue_ran callback already wired");
        }
    }

    pub fn set_stop_countdown(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        if self.on_stop_countdown.set(cb).is_err() {
            tracing::warn!("WebDownloadsService stop_countdown callback already wired");
        }
    }

    pub(crate) fn reconcile_bandwidth_limits(&self) {
        if let Some(cb) = self.on_reconcile_bandwidth.get() {
            cb();
        }
    }

    pub(crate) fn current_aria2_cap(&self) -> u64 {
        self.on_current_aria2_cap.get().map_or(0, |cb| cb())
    }

    pub(crate) fn queue_ran(&self) {
        if let Some(cb) = self.on_queue_ran.get() {
            cb();
        }
    }

    pub(crate) fn stop_power_countdown(&self) {
        if let Some(cb) = self.on_stop_countdown.get() {
            cb();
        }
    }

    pub(crate) fn working_offline(&self) -> bool {
        self.settings.app().network_mode == irori_core::NetworkMode::Offline
    }

    pub(crate) fn is_online(&self) -> bool {
        self.online.load(Ordering::Relaxed) && !self.working_offline()
    }

    pub(crate) fn library(&self) -> Arc<LibrarySnapshot> {
        self.library.read().clone()
    }

    pub(crate) fn ensure_online(&self) -> anyhow::Result<()> {
        if self.working_offline() {
            return Err(irori_core_io::net::WorkingOffline.into());
        }
        Ok(())
    }

    pub(crate) fn spawn<F>(&self, fut: F) -> irori_core::task::TaskHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        irori_core::task::spawn_on(self.rt.handle(), fut)
    }

    pub(crate) fn spawn_blocking<F, R>(&self, f: F) -> irori_core::task::TaskHandle<R>
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        irori_core::task::spawn_blocking_on(self.rt.handle(), f)
    }

    pub fn notify_wake(&self) {
        self.web_downloads_wake.notify_one();
    }

    pub fn has_active(&self) -> bool {
        self.web_downloads.lock().has_active()
    }

    pub fn has_busy_or_unpaused_work(&self) -> bool {
        self.web_downloads.lock().has_busy_or_unpaused_work()
    }

    pub fn has_running_direct(&self) -> bool {
        self.web_downloads.lock().has_running_direct()
    }

    pub fn has_running_bt(&self) -> bool {
        self.web_downloads.lock().has_running_bt()
    }

    pub fn has_offline_pausable_work(&self) -> bool {
        let web = self.web_downloads.lock();
        !web.paused
            && web.active.iter().any(|w| {
                !w.user_paused
                    && matches!(
                        w.state,
                        WebDownloadState::Queued
                            | WebDownloadState::FetchingMetadata
                            | WebDownloadState::CloudResolving
                            | WebDownloadState::CloudCaching
                            | WebDownloadState::Running
                    )
            })
    }

    pub fn clear_keyring_caches(&self) {
        self.debrid.clear_cache();
    }
}
