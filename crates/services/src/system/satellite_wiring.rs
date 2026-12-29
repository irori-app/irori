//! Weak-handle callback wiring between [`Backend`] and its service satellites
//! (`metadata`, `hw`, `web`) so satellites can query backend state without
//! creating reference cycles.

use std::sync::Arc;

use crate::Backend;

impl Backend {
    pub(crate) fn wire_satellites(&self) {
        let weak_rebuild = Arc::downgrade(&self.0);
        self.metadata.set_rebuild_callback(Arc::new(move || {
            if let Some(inner) = weak_rebuild.upgrade() {
                Backend(inner).rebuild_library();
            }
        }));
        let weak_running = Arc::downgrade(&self.0);
        self.metadata.set_running_games_check(Arc::new(move || {
            weak_running
                .upgrade()
                .is_some_and(|inner| !inner.running.lock().is_empty())
        }));
        let weak_gp = Arc::downgrade(&self.0);
        self.hw.set_game_process_lookup(move |id| {
            weak_gp
                .upgrade()
                .and_then(|inner| Backend(inner).game_process(id))
        });
        let weak_rg = Arc::downgrade(&self.0);
        self.hw.set_running_games_lookup(move || {
            weak_rg
                .upgrade()
                .map_or_else(Vec::new, |inner| Backend(inner).running_games())
        });
        let weak_sb = Arc::downgrade(&self.0);
        self.hw.set_active_sandbox_lookup(move |exclude| {
            weak_sb.upgrade().map_or((None, None), |inner| {
                let b = Backend(inner);
                (
                    b.active_no_network_sandbox_game(exclude),
                    b.active_app_firewall_game(exclude),
                )
            })
        });
        let weak_sbof = Arc::downgrade(&self.0);
        self.hw.set_sandbox_of_lookup(move |id| {
            weak_sbof
                .upgrade()
                .map_or_else(Default::default, |inner| Backend(inner).sandbox_of(id))
        });
        let weak_bw = Arc::downgrade(&self.0);
        self.web.set_reconcile_bandwidth(Arc::new(move || {
            if let Some(inner) = weak_bw.upgrade() {
                Backend(inner).reconcile_bandwidth_limits();
            }
        }));
        let weak_cap = Arc::downgrade(&self.0);
        self.web.set_current_aria2_cap(Arc::new(move || {
            weak_cap
                .upgrade()
                .map_or(0, |inner| Backend(inner).current_aria2_cap())
        }));
        let weak_qr = Arc::downgrade(&self.0);
        self.web.set_queue_ran(Arc::new(move || {
            if let Some(inner) = weak_qr.upgrade() {
                Backend(inner).queue_ran();
            }
        }));
        let weak_cd = Arc::downgrade(&self.0);
        self.web.set_stop_countdown(Arc::new(move || {
            if let Some(inner) = weak_cd.upgrade() {
                inner.downloads.lock().when_done.stop_countdown();
            }
        }));
        if !self.isolated && cfg!(windows) {
            let weak_fw = Arc::downgrade(&self.0);
            self.settings
                .set_firewall_reconcile(Arc::new(move |action| {
                    if let Some(inner) = weak_fw.upgrade() {
                        inner.hw.reconcile_sandbox_firewall_async(action);
                    }
                }));
        }
    }
}
