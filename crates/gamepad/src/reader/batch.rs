//! Coalesces same-timestamp X/Y stick axis events before recording circularity
//! telemetry sectors.

use std::time::SystemTime;

use super::super::telemetry::{CIRCULARITY_SECTORS, record_circularity_sector};

/// Pending stick sample awaiting end-of-packet coalescing.
#[derive(Clone, Copy)]
struct PendingStickSample {
    pad_key: usize,
    time: SystemTime,
    left: (f32, f32),
    right: (f32, f32),
}

/// Coalesces X and Y axis events sharing the same hardware report timestamp
/// (e.g. one Linux `evdev` `SYN_REPORT` packet) before committing the stick
/// coordinates into the high-rate circularity sector arrays. Prevents phantom
/// `(new_x, old_y)` corner spikes while capturing every real 125 Hz - 1000 Hz report.
#[derive(Default)]
pub(super) struct StickSampleBatch {
    pending: Option<PendingStickSample>,
}

impl StickSampleBatch {
    pub(super) fn push(
        &mut self,
        pad_key: usize,
        time: SystemTime,
        left: (f32, f32),
        right: (f32, f32),
        left_sectors: &mut [f32; CIRCULARITY_SECTORS],
        right_sectors: &mut [f32; CIRCULARITY_SECTORS],
    ) {
        if let Some(prev) = self.pending
            && (prev.pad_key != pad_key || prev.time != time)
        {
            record_circularity_sector(left_sectors, prev.left);
            record_circularity_sector(right_sectors, prev.right);
        }
        self.pending = Some(PendingStickSample {
            pad_key,
            time,
            left,
            right,
        });
    }

    pub(super) fn flush(
        &mut self,
        left_sectors: &mut [f32; CIRCULARITY_SECTORS],
        right_sectors: &mut [f32; CIRCULARITY_SECTORS],
    ) {
        if let Some(sample) = self.pending.take() {
            record_circularity_sector(left_sectors, sample.left);
            record_circularity_sector(right_sectors, sample.right);
        }
    }

    pub(super) fn clear(&mut self) {
        self.pending = None;
    }
}
