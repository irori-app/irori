//! Irori's games in Sunshine, the game-streaming host Moonlight connects to.
//!
//! With `iroriSunshine.enabled`, the installed games the library shows (or
//! its favourites) are kept among Sunshine's applications through Sunshine's
//! web API on this computer, each with its cover and the command
//! `irori --launch <runner>/<app> --wait`, plus one that opens Big Picture.
//! The waiting command lasts as long as the game's session, and ending it
//! (Moonlight's Quit) stops the game. Irori marks its applications with
//! [`plan::MARK`] and changes no others; whatever the user sets on them in
//! Sunshine (preparation commands, output, timeout) stays. The login to
//! Sunshine's web UI is kept with `irori_secrets`.
//!
//! A sync follows library and settings changes after a quiet moment, and
//! only talks to Sunshine when what Irori wants there differs from what it
//! last put there, or the last attempt failed.
//!
//! Sunshine may run on another computer (`iroriSunshine.address`): its
//! applications then start `irori` from that computer's `PATH`, and its
//! certificate is trusted on first use (`remote`).

pub use irori_sunshine::plan;
use irori_sunshine::{client, detect, remote};

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context as _, Result};
use irori_core::{Event, GameId, Paths};
use irori_core_io::json_store;
use serde::{Deserialize, Serialize};

pub use client::SunshineLogin;
pub use detect::{StreamHost, SunshineInstall};
pub use irori_services::StreamClient;
pub use remote::{CertificateChanged, parse_address as parse_sunshine_address};

use crate::Svc;
use client::{Client, Tls};
use plan::Wanted;
use remote::{Address, PinVerifier};

mod sync;
#[cfg(test)]
use sync::sync;
use sync::sync_for_target;

/// Changes are gathered this long before a sync.
const QUIET: Duration = Duration::from_secs(3);
/// A failed automatic sync is tried again after this long.
const RETRY: Duration = Duration::from_secs(10 * 60);

/// How the last sync went.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SunshineReport {
    /// Unix seconds.
    pub at: u64,
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    /// Applications that couldn't be changed, with why.
    pub failed: Vec<String>,
    /// Why the sync couldn't run at all.
    pub error: Option<String>,
    /// The host the sync talked to.
    pub host: Option<StreamHost>,
}

impl SunshineReport {
    /// When the sync ran, in local time.
    pub fn local_time(&self) -> String {
        chrono::DateTime::from_timestamp(self.at as i64, 0)
            .map(|t| {
                t.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_default()
    }
}

/// What the Sunshine panel shows.
#[derive(Debug, Clone, Default)]
pub struct SunshineStatus {
    /// Sunshine's configuration, once Sunshine ran here.
    pub install: Option<SunshineInstall>,
    /// Sunshine's program is installed, even if it never ran.
    pub program_installed: bool,
    /// The saved user name of Sunshine's web UI.
    pub username: Option<String>,
    /// The port Irori talks to.
    pub port: u16,
    /// Applications Irori keeps in Sunshine.
    pub applications: usize,
    pub last: Option<SunshineReport>,
    pub syncing: bool,
    /// Sunshine on another computer: `host:port`.
    pub remote: Option<String>,
    /// The address setting can't be read, and why.
    pub address_error: Option<String>,
    /// The fingerprint of the remote certificate Irori trusts.
    pub pinned: Option<String>,
    /// The remote certificate changed: the new one's fingerprint, waiting
    /// for the user to accept it.
    pub changed_certificate: Option<String>,
    /// Whether the target Sunshine runs inside Flatpak (detected locally or
    /// learned from its cover paths), so commands run via `flatpak-spawn`.
    pub host_flatpak: bool,
}

impl SunshineStatus {
    /// The host as far as Irori knows: what the last sync found, else what
    /// the configuration folder suggests.
    pub fn host(&self) -> StreamHost {
        self.last
            .as_ref()
            .and_then(|l| l.host)
            .or(self.install.as_ref().map(|i| i.host))
            .unwrap_or_default()
    }
}

/// A cover Irori gave Sunshine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct CoverRecord {
    /// The art it was made from.
    url: String,
    /// Where Sunshine keeps it.
    path: String,
}

/// A remote certificate that differs from the trusted one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct ChangedCertificate {
    /// `host:port`.
    address: String,
    fingerprint: String,
}

/// `state/sunshine.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct SunshineState {
    /// What the last successful sync left in Sunshine.
    synced: Vec<Wanted>,
    covers: BTreeMap<String, CoverRecord>,
    last: Option<SunshineReport>,
    /// Certificates trusted on first use, by `host:port`. Fingerprints
    /// aren't secret, so they live here rather than with the login.
    pins: BTreeMap<String, String>,
    changed_certificate: Option<ChangedCertificate>,
    /// Whether each target (`"local"` or `host:port`) was observed running as
    /// Sunshine Flatpak via its returned cover/image paths.
    host_flatpak: BTreeMap<String, bool>,
}

impl SunshineState {
    /// Remember how connecting to `address` went: the first certificate it
    /// met is trusted from now on, and a changed one waits for the user.
    fn note_certificate(&mut self, address: &Address, outcome: Result<Option<String>, String>) {
        match outcome {
            Ok(seen) => {
                if let Some(fingerprint) = seen {
                    self.pins.entry(address.key()).or_insert(fingerprint);
                }
                self.changed_certificate = None;
            }
            Err(fingerprint) => {
                self.changed_certificate = Some(ChangedCertificate {
                    address: address.key(),
                    fingerprint,
                })
            }
        }
    }

    /// Trust the changed certificate of `address`; false when none waits.
    fn accept_certificate(&mut self, address: &Address) -> bool {
        match self.changed_certificate.take() {
            Some(changed) if changed.address == address.key() => {
                self.pins.insert(changed.address, changed.fingerprint);
                true
            }
            other => {
                self.changed_certificate = other;
                false
            }
        }
    }
}

fn state_file() -> PathBuf {
    Paths::get().state_dir().join("sunshine.json")
}

fn login_file() -> PathBuf {
    Paths::get().config.join("sunshine.json")
}

/// How Sunshine should invoke Irori: on another computer it starts that
/// computer's `irori` from `PATH`; locally it uses the shared external command
/// (Flatpak, AppImage, `IRORI_LAUNCHER`, `irori` on NixOS/`PATH`, else the
/// current executable).
fn launcher(remote: bool) -> Option<irori_core_io::host::ExternalCommand> {
    if remote {
        return Some(irori_core_io::host::ExternalCommand {
            program: "irori".to_string(),
            args: Vec::new(),
            working_dir: None,
        });
    }
    irori_core_io::host::external_command()
}

fn program(remote: bool) -> Option<String> {
    launcher(remote).map(|cmd| cmd.program)
}

fn command_line(
    launcher: &irori_core_io::host::ExternalCommand,
    args: &[&str],
    flatpak_host: bool,
) -> Option<String> {
    let full_args: Vec<&str> = launcher
        .args
        .iter()
        .map(String::as_str)
        .chain(args.iter().copied())
        .collect();
    let cmd = plan::command_line(&launcher.program, &full_args)?;
    Some(if flatpak_host {
        plan::wrap_flatpak_host(&cmd)
    } else {
        cmd
    })
}

fn target_key(remote: Option<&Address>) -> String {
    remote.map_or_else(|| "local".to_string(), Address::key)
}

fn use_flatpak_host(
    remote: Option<&Address>,
    install: Option<&SunshineInstall>,
    state: &SunshineState,
) -> bool {
    if let Some(addr) = remote {
        return state
            .host_flatpak
            .get(&addr.key())
            .copied()
            .unwrap_or(false);
    }
    if !cfg!(target_os = "linux") {
        return false;
    }
    // Live server observation beats static filesystem heuristics when a stale
    // `~/.config/sunshine` or dual install exists.
    if let Some(&observed) = state.host_flatpak.get("local") {
        return observed;
    }
    install.is_some_and(|i| i.flatpak)
}

/// The Sunshine side of the backend.
#[derive(Default)]
pub(crate) struct SunshineService {
    /// One sync at a time.
    lock: tokio::sync::Mutex<()>,
    syncing: std::sync::atomic::AtomicBool,
    /// Apollo's session from the last sync, so the next doesn't sign in
    /// again (which signs a browser out of Apollo's web UI).
    session: parking_lot::Mutex<Option<String>>,
    /// The last automatic sync that failed, and when.
    failed: parking_lot::Mutex<Option<(Vec<Wanted>, std::time::Instant)>>,
}

impl Svc {
    /// Sunshine (on this computer, or the one the address names) and how
    /// Irori's games there are doing.
    pub async fn sunshine_status(&self) -> SunshineStatus {
        let prefs = self.settings.app().sunshine.clone();
        let address = remote::parse_address(&prefs.address);
        let remote = address
            .as_ref()
            .ok()
            .and_then(Option::as_ref)
            .filter(|a| !a.is_loopback())
            .cloned();
        let (install, program_installed) =
            irori_core::task::spawn_blocking(|| (detect::detect(), detect::program_installed()))
                .await
                .unwrap_or_default();
        let login = self.sunshine_login().await.ok().flatten();
        let state = read_state().await;
        let key = remote.as_ref().map(Address::key);
        let host_flatpak = use_flatpak_host(remote.as_ref(), install.as_ref(), &state);
        SunshineStatus {
            pinned: key.as_ref().and_then(|k| state.pins.get(k).cloned()),
            changed_certificate: state
                .changed_certificate
                .as_ref()
                .filter(|c| key.as_deref() == Some(c.address.as_str()))
                .map(|c| c.fingerprint.clone()),
            remote: key,
            address_error: address.err().map(|e| format!("{e:#}")),
            port: port(&prefs, install.as_ref()),
            program_installed: program_installed || install.is_some(),
            install,
            username: login.map(|l| l.username),
            applications: state.synced.len(),
            last: state.last,
            syncing: self
                .sunshine()
                .syncing
                .load(std::sync::atomic::Ordering::Relaxed),
            host_flatpak,
        }
    }

    /// The saved login of Sunshine's web UI.
    pub async fn sunshine_login(&self) -> Result<Option<SunshineLogin>> {
        irori_core::task::spawn_blocking(
            || irori_secrets::read_json::<SunshineLogin>(&login_file()),
        )
        .await
        .context("Could not read Sunshine's login")?
    }

    /// Save (or with `None` forget) the login of Sunshine's web UI, then
    /// sync with it.
    pub async fn set_sunshine_login(&self, login: Option<SunshineLogin>) -> Result<()> {
        irori_core::task::spawn_blocking(move || match login {
            Some(login) => irori_secrets::write_json(&login_file(), &login),
            None => match std::fs::remove_file(login_file()) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                _ => Ok(()),
            },
        })
        .await
        .context("Could not save Sunshine's login")??;
        self.bus.emit(Event::SunshineChanged);
        if self.settings.app().sunshine.enabled {
            let _ = self.sync_sunshine().await;
        }
        Ok(())
    }

    /// Bring Sunshine's applications in line with the library now
    /// ("Sync now"), or take Irori's out of it while the setting is off.
    pub async fn sync_sunshine(&self) -> Result<SunshineReport> {
        let enabled = self.settings.app().sunshine.enabled;
        let wanted = if enabled {
            self.sunshine_wanted_now().await
        } else {
            Vec::new()
        };
        self.apply_to_sunshine(wanted, enabled).await
    }

    /// Take every application Irori added out of Sunshine.
    pub async fn remove_from_sunshine(&self) -> Result<SunshineReport> {
        self.apply_to_sunshine(Vec::new(), false).await
    }

    /// Trust the certificate Sunshine on the other computer shows now, in
    /// place of the one it showed first, then sync.
    pub async fn accept_sunshine_certificate(&self) -> Result<SunshineReport> {
        let prefs = self.settings.app().sunshine.clone();
        let address = remote::parse_address(&prefs.address)?
            .filter(|a| !a.is_loopback())
            .context("Sunshine runs on this computer: there is no certificate to trust")?;
        let mut state = read_state().await;
        if !state.accept_certificate(&address) {
            anyhow::bail!("Sunshine's certificate hasn't changed");
        }
        let saved = state.clone();
        irori_core::task::spawn_blocking(move || json_store::write(&state_file(), &saved))
            .await
            .context("Could not save Sunshine's certificate")??;
        self.bus.emit(Event::SunshineChanged);
        self.sync_sunshine().await
    }

    /// What Irori wants in Sunshine now. Blocking.
    fn sunshine_wanted(&self, state: &SunshineState) -> Vec<Wanted> {
        let prefs = self.settings.app().sunshine.clone();
        let remote = remote::parse_address(&prefs.address)
            .ok()
            .flatten()
            .filter(|a| !a.is_loopback());
        let install = remote.is_none().then(detect::detect).flatten();
        let flatpak_host = use_flatpak_host(remote.as_ref(), install.as_ref(), state);
        let Some(launcher) = launcher(remote.is_some()) else {
            return Vec::new();
        };
        let library = self.library();
        let user = self.userdata.snapshot();
        let big_picture = prefs
            .big_picture
            .then(|| command_line(&launcher, &["--big-picture", "--wait"], flatpak_host))
            .flatten();
        plan::wanted(
            &library.games,
            &user.hidden,
            &user.favourites,
            prefs.games,
            big_picture,
            |id: &GameId| {
                // A game the user left out of Sunshine gets no application.
                if !self.settings.game(id).in_sunshine {
                    return None;
                }
                let target = format!("{}/{}", id.runner.id(), id.app_name);
                command_line(&launcher, &["--launch", &target, "--wait"], flatpak_host)
            },
        )
    }

    /// [`Self::sunshine_wanted`] off the async workers: it reads each game's
    /// settings file the first time.
    async fn sunshine_wanted_now(&self) -> Vec<Wanted> {
        let state = read_state().await;
        let b = self.clone();
        irori_core::task::spawn_blocking(move || b.sunshine_wanted(&state))
            .await
            .unwrap_or_default()
    }

    /// Sync when what Irori wants in Sunshine differs from what it last put
    /// there (turning the setting off counts: Irori's applications leave).
    /// A sync that failed waits [`RETRY`] before the same one is tried again.
    pub(crate) async fn sync_sunshine_if_changed(&self) {
        let enabled = self.settings.app().sunshine.enabled;
        let wanted = if enabled {
            self.sunshine_wanted_now().await
        } else {
            Vec::new()
        };
        let state = read_state().await;
        let clean = state.last.as_ref().is_none_or(|l| l.error.is_none());
        if wanted == state.synced && clean {
            return;
        }
        if !enabled && state.synced.is_empty() {
            return;
        }
        if let Some((tried, at)) = &*self.sunshine().failed.lock()
            && *tried == wanted
            && at.elapsed() < RETRY
        {
            return;
        }
        if self.sunshine_login().await.ok().flatten().is_none() {
            return;
        }
        match self.apply_to_sunshine(wanted.clone(), enabled).await {
            Ok(_) => *self.sunshine().failed.lock() = None,
            Err(e) => {
                *self.sunshine().failed.lock() = Some((wanted, std::time::Instant::now()));
                tracing::info!("syncing with Sunshine: {e:#}");
            }
        }
    }

    /// Follow the library and settings, syncing after each quiet moment.
    pub(crate) fn watch_for_sunshine(&self) {
        let b = self.clone();
        let mut rx = self.bus.subscribe();
        self.spawn(async move {
            // The first library build counts as a change.
            let mut pending = true;
            loop {
                let event = if pending {
                    match tokio::time::timeout(QUIET, rx.recv()).await {
                        Ok(event) => Some(event),
                        Err(_) => {
                            pending = false;
                            b.sync_sunshine_if_changed().await;
                            continue;
                        }
                    }
                } else {
                    Some(rx.recv().await)
                };
                match event {
                    Some(Ok(
                        Event::LibraryUpdated(_)
                        | Event::SettingsChanged
                        | Event::GameSettingsChanged(_),
                    )) => pending = true,
                    Some(Err(tokio::sync::broadcast::error::RecvError::Closed)) => break,
                    Some(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => {
                        pending = true
                    }
                    _ => {}
                }
            }
        });
    }

    /// Retry a failed sync from the periodic tick; Sunshine may run now.
    pub(crate) async fn sync_sunshine_when_due(&self) {
        let due = self
            .sunshine()
            .failed
            .lock()
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() >= RETRY);
        if due {
            self.sync_sunshine_if_changed().await;
        }
    }

    async fn apply_to_sunshine(
        &self,
        wanted: Vec<Wanted>,
        preserve_extensions: bool,
    ) -> Result<SunshineReport> {
        let sunshine = self.sunshine();
        let _guard = sunshine.lock.lock().await;
        let set = |on: bool| {
            self.sunshine()
                .syncing
                .store(on, std::sync::atomic::Ordering::Relaxed);
            self.bus.emit(Event::SunshineChanged);
        };
        set(true);
        let mut state = read_state().await;
        let result = async {
            let login = self
                .sunshine_login()
                .await?
                .context("Enter the user name and password of Sunshine's web UI first")?;
            let prefs = self.settings.app().sunshine.clone();
            let address = remote::parse_address(&prefs.address)?;
            let remote = address.clone().filter(|a| !a.is_loopback());
            let base = match &address {
                Some(a) => a.base(),
                None => {
                    let install = irori_core::task::spawn_blocking(detect::detect)
                        .await
                        .unwrap_or_default();
                    format!("https://127.0.0.1:{}", port(&prefs, install.as_ref()))
                }
            };
            let tls = match &remote {
                Some(a) => Tls::Pinned(PinVerifier::new(state.pins.get(&a.key()).cloned())),
                None => Tls::Local,
            };
            let remembered = self.sunshine().session.lock().clone();
            let connected = Client::connect(base, tls, login, remembered).await;
            if let Some(a) = &remote {
                let outcome = match &connected {
                    Ok(client) => Ok(client.certificate()),
                    Err(e) => match e.downcast_ref::<CertificateChanged>() {
                        Some(changed) => Err(changed.fingerprint.clone()),
                        // Not reached: nothing to learn about the certificate.
                        None => Ok(None),
                    },
                };
                state.note_certificate(a, outcome);
            }
            let client = connected?;
            *self.sunshine().session.lock() = client.session();
            let program =
                program(remote.is_some()).context("Irori couldn't find its own program")?;
            let host_key = target_key(remote.as_ref());
            let (suppressed, pending_consent) = if preserve_extensions {
                (
                    self.boot_guard.is_suppressed() || self.ext_host.is_suppressed(),
                    self.stores_registry().pending_consent_extensions(),
                )
            } else {
                (false, std::collections::HashSet::new())
            };
            let (report, applied_wanted) = sync_for_target(
                &client,
                &wanted,
                &program,
                &host_key,
                sync::ExtensionPreserve {
                    suppressed,
                    pending_consent: &pending_consent,
                },
                &mut state,
            )
            .await?;
            anyhow::Ok((
                SunshineReport {
                    host: Some(client.host()),
                    ..report
                },
                applied_wanted,
            ))
        }
        .await;
        let report = match result {
            Ok((report, applied_wanted)) => {
                state.synced = applied_wanted;
                report
            }
            Err(e) => SunshineReport {
                error: Some(format!("{e:#}")),
                ..Default::default()
            },
        };
        let report = SunshineReport {
            at: irori_core::util::unix_now(),
            ..report
        };
        state.last = Some(report.clone());
        let saved = state.clone();
        let _ = irori_core::task::spawn_blocking(move || json_store::write(&state_file(), &saved))
            .await;
        set(false);
        match &report.error {
            Some(e) => Err(anyhow::anyhow!("{e}")),
            None => Ok(report),
        }
    }
}

/// The port of Sunshine's web UI: the address's, the setting, else
/// Sunshine's own.
fn port(prefs: &irori_settings_schema::SunshinePrefs, install: Option<&SunshineInstall>) -> u16 {
    if let Ok(Some(address)) = remote::parse_address(&prefs.address) {
        return address.port;
    }
    if prefs.port != 0 {
        return prefs.port;
    }
    install.map_or(detect::web_port(""), |i| i.web_port)
}

/// Sunshine runs on another computer.
#[cfg(test)]
fn is_remote(prefs: &irori_settings_schema::SunshinePrefs) -> bool {
    remote::parse_address(&prefs.address).is_ok_and(|a| a.is_some_and(|a| !a.is_loopback()))
}

async fn read_state() -> SunshineState {
    irori_core::task::spawn_blocking(|| json_store::read_or_default::<SunshineState>(&state_file()))
        .await
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
