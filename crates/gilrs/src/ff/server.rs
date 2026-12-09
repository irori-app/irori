// Copyright 2016-2018 Mateusz Sieczko and other GilRs Developers
//
// Licensed under the Apache License, Version 2.0, <LICENSE-APACHE or
// http://apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT or
// http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

use super::effect_source::{DistanceModel, EffectSource, EffectState, Magnitude};
use super::time::{Repeat, Ticks, TICK_DURATION};

use std::ops::{Deref, DerefMut};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crate::gamepad::GamepadId;
use crate::Event;
use gilrs_core::FfDevice;

use vec_map::VecMap;

#[derive(Debug)]
pub(crate) enum Message {
    Create {
        id: usize,
        effect: Box<EffectSource>,
    },
    HandleCloned {
        id: usize,
    },
    HandleDropped {
        id: usize,
    },
    Play {
        id: usize,
    },
    Stop {
        id: usize,
    },
    Open {
        id: usize,
        device: FfDevice,
    },
    Close {
        id: usize,
    },
    SetListenerPosition {
        id: usize,
        position: [f32; 3],
    },
    SetGamepads {
        id: usize,
        gamepads: VecMap<()>,
    },
    AddGamepad {
        id: usize,
        gamepad_id: GamepadId,
    },
    SetRepeat {
        id: usize,
        repeat: Repeat,
    },
    SetDistanceModel {
        id: usize,
        model: DistanceModel,
    },
    SetPosition {
        id: usize,
        position: [f32; 3],
    },
    SetGain {
        id: usize,
        gain: f32,
    },
}

pub(crate) enum FfMessage {
    EffectCompleted { event: Event },
}

impl Message {
    // Whether to use trace level logging or debug
    fn use_trace_level(&self) -> bool {
        use self::Message::*;

        matches!(
            self,
            &SetListenerPosition { .. } | &HandleCloned { .. } | &HandleDropped { .. }
        )
    }
}

#[derive(Debug)]
struct Device {
    inner: FfDevice,
    position: [f32; 3],
}

struct Effect {
    source: EffectSource,
    /// Number of created effect's handles.
    count: usize,
}

impl Effect {
    fn inc(&mut self) -> usize {
        self.count += 1;
        self.count
    }

    fn dec(&mut self) -> usize {
        self.count -= 1;
        self.count
    }
}

impl From<EffectSource> for Effect {
    fn from(source: EffectSource) -> Self {
        Effect { source, count: 1 }
    }
}

impl Deref for Effect {
    type Target = EffectSource;

    fn deref(&self) -> &Self::Target {
        &self.source
    }
}

impl DerefMut for Effect {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.source
    }
}

impl From<FfDevice> for Device {
    fn from(inner: FfDevice) -> Self {
        Device {
            inner,
            position: [0.0, 0.0, 0.0],
        }
    }
}

fn has_playing_effects(effects: &VecMap<Effect>) -> bool {
    effects
        .values()
        .any(|effect| matches!(effect.source.state, EffectState::Playing { .. }))
}

fn handle_message(
    ev: Message,
    effects: &mut VecMap<Effect>,
    devices: &mut VecMap<Device>,
    tick: Ticks,
    needs_zero_tick: &mut bool,
) {
    if ev.use_trace_level() {
        trace!("New ff event: {:?}", ev);
    } else {
        debug!("New ff event: {:?}", ev);
    }

    match ev {
        Message::Create { id, effect } => {
            effects.insert(id, (*effect).into());
        }
        Message::Play { id } => {
            if let Some(effect) = effects.get_mut(id) {
                effect.source.state = EffectState::Playing { since: tick }
            } else {
                error!("{:?} with wrong ID", ev);
            }
        }
        Message::Stop { id } => {
            if let Some(effect) = effects.get_mut(id) {
                if matches!(effect.source.state, EffectState::Playing { .. }) {
                    *needs_zero_tick = true;
                }
                effect.source.state = EffectState::Stopped
            } else {
                error!("{:?} with wrong ID", ev);
            }
        }
        Message::Open { id, device } => {
            devices.insert(id, device.into());
        }
        Message::Close { id } => {
            devices.remove(id);
        }
        Message::SetListenerPosition { id, position } => {
            if let Some(device) = devices.get_mut(id) {
                device.position = position;
            } else {
                error!("{:?} with wrong ID", ev);
            }
        }
        Message::HandleCloned { id } => {
            if let Some(effect) = effects.get_mut(id) {
                effect.inc();
            } else {
                error!("{:?} with wrong ID", ev);
            }
        }
        Message::HandleDropped { id } => {
            let mut drop = false;
            if let Some(effect) = effects.get_mut(id) {
                if effect.dec() == 0 {
                    if matches!(effect.source.state, EffectState::Playing { .. }) {
                        *needs_zero_tick = true;
                    }
                    drop = true;
                }
            } else {
                error!("{:?} with wrong ID", ev);
            }

            if drop {
                effects.remove(id);
            }
        }
        Message::SetGamepads { id, gamepads } => {
            if let Some(eff) = effects.get_mut(id) {
                eff.source.devices = gamepads;
            } else {
                error!("Invalid effect id {} when changing gamepads.", id);
            }
        }
        Message::AddGamepad { id, gamepad_id } => {
            if let Some(eff) = effects.get_mut(id) {
                eff.source.devices.insert(gamepad_id.0, ());
            } else {
                error!("Invalid effect id {} when changing gamepads.", id);
            }
        }
        Message::SetRepeat { id, repeat } => {
            if let Some(eff) = effects.get_mut(id) {
                eff.source.repeat = repeat;
            } else {
                error!("Invalid effect id {} when changing repeat mode.", id);
            }
        }
        Message::SetDistanceModel { id, model } => {
            if let Some(eff) = effects.get_mut(id) {
                eff.source.distance_model = model;
            } else {
                error!("Invalid effect id {} when changing distance model.", id);
            }
        }
        Message::SetPosition { id, position } => {
            if let Some(eff) = effects.get_mut(id) {
                eff.source.position = position;
            } else {
                error!("Invalid effect id {}.", id);
            }
        }
        Message::SetGain { id, gain } => {
            if let Some(eff) = effects.get_mut(id) {
                eff.source.gain = gain;
            } else {
                error!("Invalid effect id {} when changing effect gain.", id);
            }
        }
    }
}

pub(crate) fn run(tx: Sender<FfMessage>, rx: Receiver<Message>) {
    run_loop(tx, rx, |_| {});
}

// Irori patch: sleep in `rx.recv()` when idle instead of waking at 20 Hz, emit one
// final zero-magnitude tick after the last active effect stops or finishes, and exit
// cleanly when the command channel disconnects.
fn run_loop(tx: Sender<FfMessage>, rx: Receiver<Message>, mut on_tick: impl FnMut(Ticks)) {
    let mut effects = VecMap::<Effect>::new();
    let mut devices = VecMap::<Device>::new();
    let sleep_dur = Duration::from_millis(TICK_DURATION.into());
    let mut tick = Ticks(0);
    let mut completion_events = Vec::<Event>::new();
    let mut needs_zero_tick = false;

    loop {
        if !has_playing_effects(&effects) && !needs_zero_tick {
            let Ok(ev) = rx.recv() else {
                break;
            };
            handle_message(ev, &mut effects, &mut devices, tick, &mut needs_zero_tick);
        }

        let t1 = Instant::now();
        loop {
            match rx.try_recv() {
                Ok(ev) => {
                    handle_message(ev, &mut effects, &mut devices, tick, &mut needs_zero_tick);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }

        let playing_before = has_playing_effects(&effects);
        if !playing_before && !needs_zero_tick {
            continue;
        }

        combine_and_play(&mut effects, &mut devices, tick, &mut completion_events);
        on_tick(tick);
        completion_events.iter().for_each(|ev| {
            let _ = tx.send(FfMessage::EffectCompleted { event: *ev });
        });
        completion_events.clear();

        let playing_after = has_playing_effects(&effects);
        if playing_after {
            needs_zero_tick = false;
        } else if playing_before {
            // The last playing effect finished naturally during `combine_and_play`;
            // run one final zero-magnitude tick after the tick interval so motors stop.
            needs_zero_tick = true;
        } else {
            // Final zero-magnitude tick completed; return directly to blocking `rx.recv()`.
            needs_zero_tick = false;
            tick.inc();
            continue;
        }

        let dur = Instant::now().duration_since(t1);
        if dur > sleep_dur {
            // TODO: Should we add dur - sleep_dur to next iteration's dur?
            warn!(
                "One iteration of a force feedback loop took more than {}ms!",
                TICK_DURATION
            );
        } else {
            thread::sleep(sleep_dur - dur);
        }
        tick.inc();
    }
}

/// Irori patch: defer spawning the force-feedback server thread until the first
/// [`crate::ff::EffectBuilder::finish`] call so apps that never play rumble do
/// not keep an idle `"gilrs-ff"` thread alive.
#[derive(Debug)]
pub(crate) struct LazyServer {
    pending: Option<(Sender<FfMessage>, Receiver<Message>)>,
    started: bool,
}

impl LazyServer {
    pub(crate) fn is_started(&self) -> bool {
        self.started
    }

    pub(crate) fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(crate) fn start_with_devices(
        &mut self,
        tx: &Sender<Message>,
        open_devices: Vec<(usize, FfDevice)>,
    ) {
        let Some((ff_tx, msg_rx)) = self.pending.take() else {
            return;
        };
        // Preserve any messages queued before first rumble (e.g.
        // `SetListenerPosition`) so they arrive after `Message::Open`.
        let mut queued = Vec::new();
        while let Ok(msg) = msg_rx.try_recv() {
            queued.push(msg);
        }
        for (id, device) in open_devices {
            let _ = tx.send(Message::Open { id, device });
        }
        for msg in queued {
            let _ = tx.send(msg);
        }
        self.started = true;

        // Wasm doesn't support threads and force feedback.
        #[cfg(not(target_arch = "wasm32"))]
        if let Err(err) = std::thread::Builder::new()
            .name("gilrs-ff".to_owned())
            .spawn(move || run(ff_tx, msg_rx))
        {
            error!("Failed to spawn gilrs ff thread: {}", err);
        }
    }
}

pub(crate) fn init(enable: bool) -> (Sender<Message>, Receiver<FfMessage>, LazyServer) {
    let (tx, rx) = mpsc::channel();
    let (tx2, rx2) = mpsc::channel();

    // Skip setup if not enabled
    if !enable {
        return (
            tx,
            rx2,
            LazyServer {
                pending: None,
                started: false,
            },
        );
    }

    (
        tx,
        rx2,
        LazyServer {
            pending: Some((tx2, rx)),
            started: false,
        },
    )
}

fn combine_and_play(
    effects: &mut VecMap<Effect>,
    devices: &mut VecMap<Device>,
    tick: Ticks,
    completion_events: &mut Vec<Event>,
) {
    for (dev_id, dev) in devices {
        let mut magnitude = Magnitude::zero();
        for (_, ref mut effect) in effects.iter_mut() {
            if effect.devices.contains_key(dev_id) {
                magnitude += effect.combine_base_effects(tick, dev.position);
                completion_events.extend(effect.flush_completion_events());
            }
        }
        trace!(
            "({:?}) Setting ff state of {:?} to {:?}",
            tick,
            dev,
            magnitude
        );
        dev.inner.set_ff_state(
            magnitude.strong,
            magnitude.weak,
            Duration::from_millis(u64::from(TICK_DURATION) * 2),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn dummy_effect() -> Box<EffectSource> {
        Box::new(EffectSource::new(
            Vec::new(),
            VecMap::new(),
            Repeat::Infinitely,
            DistanceModel::None,
            [0.0, 0.0, 0.0],
            1.0,
        ))
    }

    #[test]
    fn idle_has_zero_wakeups_and_exits_on_channel_drop() {
        let (msg_tx, msg_rx) = mpsc::channel();
        let (ff_tx, _ff_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let tick_count = Arc::new(AtomicUsize::new(0));
        let ticks = tick_count.clone();

        let handle = thread::spawn(move || {
            run_loop(ff_tx, msg_rx, |_| {
                ticks.fetch_add(1, Ordering::SeqCst);
            });
            let _ = done_tx.send(());
        });

        msg_tx
            .send(Message::Create {
                id: 0,
                effect: dummy_effect(),
            })
            .expect("send create");

        thread::sleep(Duration::from_millis(u64::from(TICK_DURATION) * 4));
        assert_eq!(
            tick_count.load(Ordering::SeqCst),
            0,
            "idle server must not run ticks while no effect is playing"
        );

        drop(msg_tx);
        done_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("idle server thread should exit promptly when channel drops");
        handle.join().expect("server thread panicked");
    }

    #[test]
    fn stop_and_drop_emit_one_zero_tick_then_sleep_and_disconnect_exits_active_loop() {
        let (msg_tx, msg_rx) = mpsc::channel();
        let (ff_tx, _ff_rx) = mpsc::channel();
        let (tick_tx, tick_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();

        let handle = thread::spawn(move || {
            run_loop(ff_tx, msg_rx, |tick| {
                let _ = tick_tx.send(tick);
            });
            let _ = done_tx.send(());
        });

        msg_tx
            .send(Message::Create {
                id: 1,
                effect: dummy_effect(),
            })
            .expect("send create");
        msg_tx.send(Message::Play { id: 1 }).expect("send play");

        // Wait for at least one active tick.
        tick_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("expected active tick");

        // Stopping the last playing effect should trigger one final zero-magnitude tick
        // and then go back to sleeping without further wakeups.
        msg_tx.send(Message::Stop { id: 1 }).expect("send stop");
        tick_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("expected final zero-magnitude tick after stop");
        // Drain any tick that was already in flight before Stop arrived.
        while tick_rx
            .recv_timeout(Duration::from_millis(u64::from(TICK_DURATION) * 2))
            .is_ok()
        {}
        assert!(
            tick_rx
                .recv_timeout(Duration::from_millis(u64::from(TICK_DURATION) * 3))
                .is_err(),
            "server should stay asleep after zero-magnitude stop tick"
        );

        // Dropping the last handle while playing should also run one zero tick and sleep.
        msg_tx.send(Message::Play { id: 1 }).expect("send play 2");
        tick_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("expected active tick 2");
        msg_tx
            .send(Message::HandleDropped { id: 1 })
            .expect("send drop");
        tick_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("expected final zero-magnitude tick after handle drop");
        while tick_rx
            .recv_timeout(Duration::from_millis(u64::from(TICK_DURATION) * 2))
            .is_ok()
        {}
        assert!(
            tick_rx
                .recv_timeout(Duration::from_millis(u64::from(TICK_DURATION) * 3))
                .is_err(),
            "server should stay asleep after zero-magnitude drop tick"
        );

        // Start another playing effect and drop the sender mid-playback: active loop must exit.
        msg_tx
            .send(Message::Create {
                id: 2,
                effect: dummy_effect(),
            })
            .expect("send create 2");
        msg_tx.send(Message::Play { id: 2 }).expect("send play 3");
        tick_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("expected active tick 3");

        drop(msg_tx);
        done_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("active server thread should exit promptly on disconnect");
        handle.join().expect("server thread panicked");
    }

    #[test]
    fn lazy_init_defers_thread_spawn_until_first_effect() {
        let (tx, _rx, mut server) = init(true);
        assert!(!server.is_started());
        assert!(server.is_pending());

        // Sending before start succeeds because the receiver is held inside `LazyServer`.
        tx.send(Message::SetListenerPosition {
            id: 0,
            position: [1.0, 2.0, 3.0],
        })
        .expect("queue before start");

        server.start_with_devices(&tx, Vec::new());
        assert!(server.is_started());
        assert!(!server.is_pending());

        // Subsequent start calls are no-ops; dropping `tx` lets the server thread exit.
        server.start_with_devices(&tx, Vec::new());
        drop(tx);
    }

    #[test]
    fn disabled_init_never_starts_server() {
        let (tx, _rx, mut server) = init(false);
        assert!(!server.is_started());
        assert!(!server.is_pending());
        server.start_with_devices(&tx, Vec::new());
        assert!(!server.is_started());
        assert!(tx.send(Message::Close { id: 0 }).is_err());
    }
}
