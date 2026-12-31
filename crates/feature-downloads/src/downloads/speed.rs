//! Ring buffer of transfer-rate samples of the current download, for the
//! sparkline on the downloads page.

use std::collections::VecDeque;

#[cfg(test)]
use irori_core::GameId;
use irori_core::InstallProgress;

/// Samples kept; at the backend's 250 ms progress cadence this is the last
/// half minute or so.
pub(crate) const SPEED_SAMPLES: usize = 120;

/// One rate sample in bytes per second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct SpeedSample {
    pub download: u64,
    pub disk: u64,
}

/// Rate history of active transfers. Resets only when all active transfers stop.
#[derive(Debug, Clone)]
pub(crate) struct SpeedHistory {
    capacity: usize,
    samples: VecDeque<SpeedSample>,
    tracking: Option<String>,
    last: Option<InstallProgress>,
    last_agg: Option<(u64, u64, u64)>,
    last_web: Option<(u64, u64)>,
}

impl SpeedHistory {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(2),
            samples: VecDeque::with_capacity(capacity),
            tracking: None,
            last: None,
            last_agg: None,
            last_web: None,
        }
    }

    /// Record the latest progress of the download `id` (or `None` when
    /// nothing downloads). A sample is added only when progress changed, so
    /// repeated notifications for unrelated games do not stretch the graph.
    /// Returns whether the history changed.
    #[cfg(test)]
    pub fn record(&mut self, id: Option<&GameId>, progress: Option<InstallProgress>) -> bool {
        self.record_combined(id, progress, false, 0, 0)
    }

    /// Record aggregated transfer speed across one or more concurrent store
    /// downloads and active web/torrent downloads without clearing when one of
    /// several concurrent downloads finishes.
    pub fn record_multi(&mut self, store: (bool, u64, u64, u64), web: (bool, u64, u64)) -> bool {
        let (store_active, store_down, store_disk, store_bytes_done) = store;
        let (web_active, web_speed, web_bytes_done) = web;
        if !store_active && !web_active {
            let had = !self.samples.is_empty();
            self.samples.clear();
            self.tracking = None;
            self.last = None;
            self.last_agg = None;
            self.last_web = None;
            return had;
        }
        let store_sig = store_active.then_some((store_down, store_disk, store_bytes_done));
        let web_sig = web_active.then_some((web_speed, web_bytes_done));
        if self.tracking.as_deref() == Some("__multi__")
            && self.last_agg == store_sig
            && self.last_web == web_sig
        {
            return false;
        }
        self.tracking = Some("__multi__".to_string());
        self.last_agg = store_sig;
        self.last_web = web_sig;
        let total_down = (if store_active { store_down } else { 0 })
            .saturating_add(if web_active { web_speed } else { 0 });
        let disk = if store_active { store_disk } else { 0 };
        if total_down == 0 && disk == 0 && self.samples.is_empty() {
            return false;
        }
        if self.samples.len() == self.capacity {
            self.samples.pop_front();
        }
        self.samples.push_back(SpeedSample {
            download: total_down,
            disk,
        });
        true
    }

    /// Record aggregated transfer speed across the active store download and
    /// active web/torrent downloads.
    #[cfg(test)]
    pub fn record_combined(
        &mut self,
        store_id: Option<&GameId>,
        progress: Option<InstallProgress>,
        web_active: bool,
        web_speed: u64,
        web_bytes_done: u64,
    ) -> bool {
        let key = store_id
            .map(GameId::key)
            .or_else(|| web_active.then(|| "__web__".to_string()));
        if self.tracking != key {
            let had = !self.samples.is_empty();
            self.samples.clear();
            self.last = None;
            self.last_agg = None;
            self.last_web = None;
            self.tracking = key;
            if self.tracking.is_none() {
                return had;
            }
        }
        if store_id.is_some() {
            let web_sig = web_active.then_some((web_speed, web_bytes_done));
            let store_changed = progress.is_some() && self.last != progress;
            let web_changed = web_sig.is_some() && self.last_web != web_sig;
            if !store_changed && !web_changed {
                return false;
            }
            if let Some(p) = progress {
                self.last = Some(p);
            }
            self.last_web = web_sig;
            let effective = self.last.unwrap_or_default();
            let store_has_rates =
                effective.download_speed.is_some() || effective.disk_speed.is_some();
            if !store_has_rates && !web_active {
                return false;
            }
            let total_down = effective
                .download_speed
                .unwrap_or(0)
                .saturating_add(if web_active { web_speed } else { 0 });
            let disk = effective.disk_speed.unwrap_or(0);
            if self.samples.len() == self.capacity {
                self.samples.pop_front();
            }
            self.samples.push_back(SpeedSample {
                download: total_down,
                disk,
            });
            return true;
        }
        if web_active {
            let sig = (web_speed, web_bytes_done);
            if self.last_web == Some(sig) {
                return false;
            }
            self.last_web = Some(sig);
            if web_speed == 0 && self.samples.is_empty() {
                return false;
            }
            if self.samples.len() == self.capacity {
                self.samples.pop_front();
            }
            self.samples.push_back(SpeedSample {
                download: web_speed,
                disk: 0,
            });
            return true;
        }
        false
    }

    pub fn samples(&self) -> impl ExactSizeIterator<Item = &SpeedSample> {
        self.samples.iter()
    }

    /// Mean download rate over the kept window, steadier than the latest
    /// reading; `None` until a nonzero rate was seen. Estimates use it so a
    /// passing dip doesn't swing them.
    pub fn average_download(&self) -> Option<u64> {
        let (sum, n) = self
            .samples
            .iter()
            .filter(|s| s.download > 0)
            .fold((0u64, 0u64), |(sum, n), s| {
                (sum.saturating_add(s.download), n + 1)
            });
        (n > 0).then(|| sum / n)
    }

    /// Peak download rate over the kept window, or `None` until a nonzero rate
    /// was seen.
    pub fn peak_download(&self) -> Option<u64> {
        self.samples
            .iter()
            .map(|s| s.download)
            .filter(|&d| d > 0)
            .max()
    }

    /// Most recent recorded download rate in bytes per second, if any.
    pub fn latest_download(&self) -> Option<u64> {
        self.samples.back().map(|s| s.download)
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::Runner;

    fn p(down: u64, disk: u64) -> Option<InstallProgress> {
        Some(InstallProgress {
            download_speed: Some(down),
            disk_speed: Some(disk),
            ..Default::default()
        })
    }

    #[test]
    fn keeps_a_bounded_window() {
        let id = GameId::new(Runner::Gog, "a");
        let mut h = SpeedHistory::new(3);
        for i in 1..=5 {
            assert!(h.record(Some(&id), p(i * 10, i)));
        }
        assert_eq!(h.len(), 3);
        let downs: Vec<u64> = h.samples().map(|s| s.download).collect();
        assert_eq!(downs, vec![30, 40, 50]);
    }

    #[test]
    fn ignores_repeats_and_resets_on_new_download() {
        let a = GameId::new(Runner::Gog, "a");
        let b = GameId::new(Runner::Zoom, "b");
        let mut h = SpeedHistory::new(10);
        assert!(h.record(Some(&a), p(5, 5)));
        assert!(!h.record(Some(&a), p(5, 5)));
        assert!(!h.record(Some(&a), None));
        assert_eq!(h.len(), 1);
        assert!(h.record(Some(&b), p(7, 1)));
        assert_eq!(h.len(), 1);
        assert_eq!(h.samples().next().unwrap().download, 7);
        assert!(h.record(None, None));
        assert_eq!(h.len(), 0);
        assert!(!h.record(None, None));
    }

    #[test]
    fn averages_nonzero_download_rates() {
        let a = GameId::new(Runner::Gog, "a");
        let mut h = SpeedHistory::new(10);
        assert_eq!(h.average_download(), None);
        h.record(Some(&a), p(0, 5));
        assert_eq!(h.average_download(), None, "a stall alone says nothing");
        h.record(Some(&a), p(100, 5));
        h.record(Some(&a), p(300, 5));
        assert_eq!(h.average_download(), Some(200));
    }

    #[test]
    fn progress_without_rates_adds_nothing() {
        let a = GameId::new(Runner::Gog, "a");
        let mut h = SpeedHistory::new(10);
        let pct = Some(InstallProgress {
            percent: Some(10.0),
            ..Default::default()
        });
        assert!(!h.record(Some(&a), pct));
        assert_eq!(h.len(), 0);
    }

    #[test]
    fn records_web_only_and_combined_store_plus_web_speeds() {
        let mut h = SpeedHistory::new(5);
        assert!(h.record_combined(None, None, true, 1_000, 100));
        assert!(h.record_combined(None, None, true, 2_000, 300));
        assert_eq!(h.len(), 2);
        assert_eq!(h.average_download(), Some(1_500));

        let id = GameId::new(Runner::Gog, "a");
        assert!(h.record_combined(Some(&id), p(3_000, 500), true, 1_000, 400));
        assert_eq!(h.len(), 1);
        let sample = h.samples().next().copied().unwrap();
        assert_eq!(sample.download, 4_000);
        assert_eq!(sample.disk, 500);
    }

    #[test]
    fn tracks_peak_download_rate_across_window() {
        let id = GameId::new(Runner::Gog, "a");
        let mut h = SpeedHistory::new(3);
        assert_eq!(h.peak_download(), None);
        assert_eq!(h.latest_download(), None);

        h.record(Some(&id), p(0, 10));
        assert_eq!(h.peak_download(), None, "zero samples are not a peak");
        assert_eq!(h.latest_download(), Some(0));

        h.record(Some(&id), p(500, 10));
        h.record(Some(&id), p(1_200, 10));
        h.record(Some(&id), p(800, 10));
        assert_eq!(h.peak_download(), Some(1_200));
        assert_eq!(h.latest_download(), Some(800));

        // Sliding window evicts 500, then 1_200.
        h.record(Some(&id), p(600, 10));
        h.record(Some(&id), p(700, 10));
        assert_eq!(h.peak_download(), Some(800));
        assert_eq!(h.latest_download(), Some(700));
    }

    #[test]
    fn record_multi_aggregates_without_clearing_on_slot_completion() {
        let mut h = SpeedHistory::new(10);
        // Two store downloads (300 + 200) + web (100) = 600.
        assert!(h.record_multi((true, 500, 100, 1_000), (true, 100, 200)));
        // One store download finishes, the other continues (200) + web (100) = 300;
        // history is preserved rather than cleared.
        assert!(h.record_multi((true, 200, 50, 1_500), (true, 100, 300)));
        assert_eq!(h.len(), 2);
        assert_eq!(h.average_download(), Some(450));
        // All stop -> clears.
        assert!(h.record_multi((false, 0, 0, 0), (false, 0, 0)));
        assert_eq!(h.len(), 0);
    }
}
