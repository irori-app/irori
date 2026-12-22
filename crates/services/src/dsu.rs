//! Lifecycle supervisor for the built-in Cemuhook DSU UDP motion server and
//! opt-in emulator motion configuration.

use irori_gamepad::{DsuServer, DsuStatus};
use parking_lot::Mutex;

use crate::Backend;

/// Owns the optional loopback-only [`DsuServer`] inside [`Backend`].
#[derive(Default)]
pub(crate) struct DsuService {
    server: Mutex<Option<DsuServer>>,
    last_error: Mutex<Option<String>>,
}

impl DsuService {
    pub(crate) fn reconcile(&self, isolated: bool, enabled: bool, port: u16) {
        let mut slot = self.server.lock();
        if isolated || !enabled {
            drop(slot.take());
            *self.last_error.lock() = None;
            return;
        }
        if slot
            .as_ref()
            .is_some_and(|srv| srv.local_addr().port() == port && srv.status().running)
        {
            return;
        }
        // Stop any server bound to a previous port before rebinding.
        drop(slot.take());
        match DsuServer::start(port) {
            Ok(srv) => {
                tracing::info!(
                    port = srv.local_addr().port(),
                    "started loopback Cemuhook DSU motion server on 127.0.0.1"
                );
                *self.last_error.lock() = None;
                *slot = Some(srv);
            }
            Err(err) => {
                tracing::warn!(port, error = %err, "failed to start loopback DSU motion server");
                *self.last_error.lock() = Some(format!("Port {port} unavailable"));
            }
        }
    }

    pub(crate) fn status(&self, isolated: bool, configured_port: u16) -> DsuStatus {
        if isolated {
            return DsuStatus {
                running: false,
                port: configured_port,
                imu_slots: 0,
                slot_names: Vec::new(),
                error: None,
            };
        }
        if let Some(srv) = self.server.lock().as_ref() {
            return srv.status();
        }
        DsuStatus {
            running: false,
            port: configured_port,
            imu_slots: 0,
            slot_names: Vec::new(),
            error: self.last_error.lock().clone(),
        }
    }
}

impl Backend {
    /// Probe Linux `/dev/uinput` accessibility for virtual Xbox 360 pads.
    pub fn uinput_status(&self) -> irori_gamepad::UinputStatus {
        if self.isolated {
            return irori_gamepad::UinputStatus::Unsupported;
        }
        irori_gamepad::check_uinput_access()
    }

    /// Start, restart, or stop the loopback DSU motion server to match `app.controller`.
    pub fn sync_dsu_server(&self) {
        let app = self.settings.app();
        self.dsu.reconcile(
            self.isolated,
            app.controller.dsu_server_enabled,
            app.controller.effective_dsu_port(),
        );
    }

    /// Current loopback DSU motion server status (running state, port, IMU slots).
    pub fn dsu_status(&self) -> DsuStatus {
        let port = self.settings.app().controller.effective_dsu_port();
        self.dsu.status(self.isolated, port)
    }

    /// Non-destructively configure all installed supported emulators (`dolphin`,
    /// `cemu`, `azahar`, `pcsx2`, `rpcs3`) to point at `127.0.0.1:<dsuPort>`.
    /// Returns the display names of emulators updated.
    pub async fn configure_emulators_for_dsu(&self) -> Vec<String> {
        if self.isolated {
            return Vec::new();
        }
        let port = self.settings.app().controller.effective_dsu_port();
        let statuses = self.engine_statuses().await;
        let installs: Vec<(String, irori_engines::Installation)> = statuses
            .into_iter()
            .filter(|st| irori_engines::dsu::SUPPORTED.contains(&st.manifest.id.as_str()))
            .filter_map(|st| {
                let install = st.default_installation()?.clone();
                Some((st.manifest.id.clone(), install))
            })
            .collect();
        if installs.is_empty() {
            return Vec::new();
        }
        self.spawn_blocking(move || {
            let roots = irori_engines::cheevos::Roots::current();
            let mut updated = Vec::new();
            for res in irori_engines::dsu::configure_installed(&installs, port, &roots) {
                match res {
                    Ok(outcome) => {
                        tracing::info!(
                            engine = %outcome.engine,
                            path = %outcome.path.display(),
                            port,
                            "configured emulator for Irori loopback DSU motion server"
                        );
                        updated.push(outcome.engine);
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "failed to configure emulator for DSU motion");
                    }
                }
            }
            updated
        })
        .await
        .unwrap_or_default()
    }
}
