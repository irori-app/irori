//! One clock per composed page and one replaceable track per visible leaf.
//! A changed order is already committed when we sample its short visual cue.
use crate::scenes::{
    Kind,
    geometry::{GameFlow, Placed, Rect},
    motion::{Event, Frame, Safety, Track},
};
use std::{collections::BTreeMap, time::Instant};

/// Retained by one host while its composed page is mounted.
#[derive(Default)]
pub struct LayoutMotion {
    page: Option<Box<Page>>,
    quiet: bool,
}

struct Page {
    origin: Instant,
    leaves: BTreeMap<String, Leaf>,
}

struct Leaf {
    kind: Kind,
    rect: Rect,
    last_move: Option<u64>,
    track: Track<(f32, f32)>,
    visible: bool,
}

impl LayoutMotion {
    /// Forget every queued delay and previous position without waiting for
    /// another draw. The first visible pass establishes the new baseline.
    pub fn interrupt(&mut self) -> bool {
        self.quiet = true;
        self.page.take().is_some()
    }

    /// Start a visible render. Restoring motion never replays old entries.
    pub fn begin(&mut self, flow: &GameFlow<'_>, safety: Safety) -> Option<Pass<'_>> {
        if !flow.motion
            || flow.intensity == 0
            || safety.immediate()
            || flow
                .scene
                .motion
                .as_ref()
                .is_none_or(|m| m.rules.is_empty())
        {
            self.interrupt();
            return None;
        }
        let resume = std::mem::take(&mut self.quiet);
        let page = self.page.get_or_insert_with(|| {
            Box::new(Page {
                origin: Instant::now(),
                leaves: BTreeMap::new(),
            })
        });
        Some(Pass {
            now: page.origin.elapsed().as_millis() as u64,
            page,
            resume,
            safety,
        })
    }
}

/// A shared timestamp for every visible leaf. Dropping it removes stale tracks.
pub struct Pass<'a> {
    page: &'a mut Page,
    now: u64,
    resume: bool,
    safety: Safety,
}

impl Pass<'_> {
    /// Sample an entry or move and return only frames that need another draw.
    pub fn sample(&mut self, flow: &GameFlow<'_>, item: &Placed<'_>) -> Option<Frame> {
        if item.kind.container() {
            return None;
        }
        let leaves = &mut self.page.leaves;
        if leaves
            .get(item.id)
            .is_none_or(|leaf| leaf.kind != item.kind)
        {
            let mut track = Track::default();
            if !self.resume {
                track.replace(self.now, flow.playback(item, self.safety), None);
            }
            leaves.insert(
                item.id.to_owned(),
                Leaf {
                    kind: item.kind,
                    rect: item.rect,
                    last_move: None,
                    track,
                    visible: true,
                },
            );
        }
        let leaf = leaves.get_mut(item.id)?;
        leaf.visible = true;
        let old = std::mem::replace(&mut leaf.rect, item.rect);
        let dx = old.x - item.rect.x;
        let dy = old.y - item.rect.y;
        if dx.abs().max(dy.abs()) > 0.01 {
            let repeating = leaf.last_move.replace(self.now).is_some_and(|last| {
                self.now.saturating_sub(last) < u64::from(Event::Move.limit_ms())
            });
            let policy = Safety {
                repeating,
                ..self.safety
            };
            let next = flow.plan.playback(
                item,
                flow.scene,
                flow.facts,
                Some(Event::Move),
                flow.intensity,
                policy,
            );
            leaf.track.replace(self.now, next, Some((dx, dy)));
        }
        let (mut frame, from) = leaf.track.frame(self.now, self.safety)?;
        if let Some(&(dx, dy)) = from {
            // Shift defines the maximum distance. Point back towards the old
            // origin, never past it, including a change from row to column.
            let length = dx.hypot(dy);
            let fraction = (frame.y_rem / length).clamp(0., 1.);
            frame.x_rem = dx * fraction;
            frame.y_rem = dy * fraction;
        }
        Some(if item.kind.interactive() {
            frame.for_control()
        } else {
            frame
        })
    }
}

impl Drop for Pass<'_> {
    fn drop(&mut self) {
        self.page
            .leaves
            .retain(|_, leaf| std::mem::take(&mut leaf.visible));
    }
}

#[cfg(test)]
mod tests;
