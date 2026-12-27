//! Bounded command queue and device recovery for short Windows sounds.
//! The UI, decoders and WASAPI worker share this state. Device and file I/O
//! always happen outside the queue lock.

use super::cue_mix::{Command, CueGroup};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Capture before scheduling a decode so Stop can invalidate in-flight reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CueRequest {
    pub(super) group: CueGroup,
    generation: u64,
}

pub(super) struct Sound {
    pub request: CueRequest,
    pub samples: Arc<[f32]>,
    pub path: PathBuf,
}

pub(super) enum Dispatch {
    Done,
    Start,
    Fallback(Sound),
}

const FIRST_RETRY: Duration = Duration::from_secs(1);
const MAX_RETRY: Duration = Duration::from_secs(30);

pub(super) struct CueQueue {
    pending: Vec<Command<Sound>>,
    running: bool,
    retry_at: Option<Instant>,
    delay: Duration,
    navigation: u64,
    intro: u64,
    shuffle: u64,
}

impl CueQueue {
    pub const fn new() -> Self {
        Self {
            pending: Vec::new(),
            running: false,
            retry_at: None,
            delay: FIRST_RETRY,
            navigation: 0,
            intro: 0,
            shuffle: 0,
        }
    }

    pub fn request(&self, group: CueGroup) -> CueRequest {
        let generation = match group {
            CueGroup::Navigation => self.navigation,
            CueGroup::Intro => self.intro,
            CueGroup::Shuffle => self.shuffle,
        };
        CueRequest { group, generation }
    }

    pub fn accepts(&self, request: CueRequest) -> bool {
        self.request(request.group) == request
    }

    pub fn stop(&mut self, group: CueGroup) {
        let generation = match group {
            CueGroup::Navigation => &mut self.navigation,
            CueGroup::Intro => &mut self.intro,
            CueGroup::Shuffle => &mut self.shuffle,
        };
        *generation = generation.wrapping_add(1);
        if self.running {
            self.enqueue(Command::Stop(group));
        }
    }

    /// Keep at most one warm-up, one stop and one subsequent play per group.
    /// An older play waiting for the device must never survive a later stop.
    fn enqueue(&mut self, command: Command<Sound>) {
        match &command {
            Command::Warm => {
                if self.pending.iter().any(|c| matches!(c, Command::Warm)) {
                    return;
                }
            }
            Command::Play(group, _) => self
                .pending
                .retain(|c| !matches!(c, Command::Play(other, _) if other == group)),
            Command::Stop(group) => self.pending.retain(
                |c| !matches!(c, Command::Play(other, _) | Command::Stop(other) if other == group),
            ),
        }
        self.pending.push(command);
    }

    pub fn submit(&mut self, command: Command<Sound>, now: Instant) -> Dispatch {
        if let Command::Play(_, sound) = &command
            && !self.accepts(sound.request)
        {
            return Dispatch::Done;
        }
        if !self.running && self.retry_at.is_some_and(|at| now < at) {
            return match command {
                Command::Play(_, sound) => Dispatch::Fallback(sound),
                _ => Dispatch::Done,
            };
        }
        self.enqueue(command);
        if self.running {
            return Dispatch::Done;
        }
        self.running = true;
        Dispatch::Start
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn take(&mut self) -> Vec<Command<Sound>> {
        std::mem::take(&mut self.pending)
    }

    /// A failed ReleaseBuffer must precede any inputs that arrived while
    /// writing. Reapply newer commands so a concurrent Stop still wins.
    pub fn restore(&mut self, batch: Vec<Command<Sound>>) {
        let newer = std::mem::replace(&mut self.pending, batch);
        for command in newer {
            self.enqueue(command);
        }
    }

    /// Called under the same lock as submit, after checking mixer inactivity.
    pub fn close_if_empty(&mut self) -> bool {
        if self.has_pending() {
            return false;
        }
        self.running = false;
        true
    }

    pub fn ready(&mut self) {
        self.delay = FIRST_RETRY;
        self.retry_at = None;
    }

    /// Wait for subsequent activity to retry. PlaySound can play only one
    /// sound, so select the newest uncancelled request across all groups.
    pub fn failed(&mut self, now: Instant) -> Option<Sound> {
        self.running = false;
        self.retry_at = Some(now + self.delay);
        self.delay = (self.delay * 2).min(MAX_RETRY);
        self.take()
            .into_iter()
            .rev()
            .find_map(|command| match command {
                Command::Play(_, sound) if self.accepts(sound.request) => Some(sound),
                _ => None,
            })
    }
}
