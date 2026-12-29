//! Opt-in, process-local diagnostics. No sampler, files, user identifiers or paths.
//! Emit cumulative totals only on transitions, never at frame frequency.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

#[derive(Default)]
pub struct Metrics {
    epoch: OnceLock<Instant>,
    pub home: AtomicU64,
    pub library: AtomicU64,
    pub sections: AtomicU64,
    pub frames: AtomicU64,
    pub shell_frames: AtomicU64,
    pub prefetch: AtomicU64,
    pub decodes: AtomicU64,
    pub decoded_bytes: AtomicU64,
    pub discarded: AtomicU64,
    pub deferred: AtomicU64,
    pub scans: AtomicU64,
    pub metadata: AtomicU64,
    pub first_input: AtomicU64,
    desktop: AtomicU64,
    big_picture: AtomicU64,
    overlay: AtomicU64,
    pub steam_reads: AtomicU64,
    pub program_scans: AtomicU64,
    pub liveness_checks: AtomicU64,
}

static METRICS: OnceLock<Option<Metrics>> = OnceLock::new();

/// Configure once at startup, before any UI work. Disabled is one read.
pub fn init() {
    METRICS.get_or_init(|| {
        (std::env::var_os("IRORI_ACTIVITY_METRICS").as_deref() == Some("1".as_ref()))
            .then(Metrics::default)
    });
    mark("startup");
}

#[inline]
pub fn count(counter: impl FnOnce(&Metrics) -> &AtomicU64) {
    if let Some(Some(m)) = METRICS.get() {
        counter(m).fetch_add(1, Relaxed);
    }
}

pub fn decoded(bytes: usize) {
    if let Some(Some(m)) = METRICS.get() {
        m.decoded_bytes.fetch_add(bytes as u64, Relaxed);
    }
}

pub fn input() {
    if let Some(Some(m)) = METRICS.get()
        && m.first_input.fetch_add(1, Relaxed) == 0
    {
        mark("first_input");
    }
}

pub fn image_retention(before: usize, after: usize) {
    if let Some(Some(_)) = METRICS.get() {
        tracing::info!(target:"irori_activity", before,after,"hidden image bytes");
    }
}

pub enum Surface {
    Desktop,
    BigPicture,
    Overlay,
}

/// The first composition of a session revision. This is distinct from the
/// display server presenting pixels, measured by the external harness.
pub fn composed(surface: Surface, revision: impl FnOnce() -> u64) {
    let Some(Some(m)) = METRICS.get() else { return };
    let (slot, event) = match surface {
        Surface::Desktop => (&m.desktop, "desktop_composed"),
        Surface::BigPicture => (&m.big_picture, "bp_composed"),
        Surface::Overlay => (&m.overlay, "overlay_composed"),
    };
    let revision = revision();
    if slot.swap(revision.wrapping_add(1), Relaxed) != revision.wrapping_add(1) {
        report(event, 0, revision);
    }
}

/// Extra per-window attribution is independent from the inexpensive counters.
pub fn window_event(window: impl std::fmt::Debug, epoch: u64, stage: &'static str) {
    static DETAILS: OnceLock<bool> = OnceLock::new();
    if let Some(Some(m)) = METRICS.get()
        && *DETAILS.get_or_init(|| {
            std::env::var_os("IRORI_ACTIVITY_TRACE").as_deref() == Some("1".as_ref())
        })
    {
        let elapsed_us = m.epoch.get_or_init(Instant::now).elapsed().as_micros() as u64;
        tracing::info!(target:"irori_activity", ?window,epoch,stage,elapsed_us,"window activity");
    }
}

pub fn mark(event: &'static str) {
    report(event, 0, 0);
}

pub(crate) fn session(event: &'static str, generation: u64) {
    report(event, generation, 0);
}

fn report(event: &'static str, generation: u64, revision: u64) {
    if let Some(Some(m)) = METRICS.get() {
        let elapsed_us = m.epoch.get_or_init(Instant::now).elapsed().as_micros() as u64;
        tracing::info!(
            target: "irori_activity", event, elapsed_us, generation, revision,
            steam_reads = m.steam_reads.load(Relaxed), program_scans = m.program_scans.load(Relaxed),
            liveness_checks = m.liveness_checks.load(Relaxed),
            home = m.home.load(Relaxed), library = m.library.load(Relaxed),
            sections = m.sections.load(Relaxed), frames = m.frames.load(Relaxed),
            shell_frames = m.shell_frames.load(Relaxed),
            prefetch = m.prefetch.load(Relaxed), decodes = m.decodes.load(Relaxed),
            decoded_bytes = m.decoded_bytes.load(Relaxed),
            discarded = m.discarded.load(Relaxed), deferred = m.deferred.load(Relaxed),
            scans = m.scans.load(Relaxed), metadata = m.metadata.load(Relaxed),
            "activity"
        );
    }
}
