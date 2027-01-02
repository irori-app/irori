// Copyright 2016-2018 Mateusz Sieczko and other GilRs Developers
//
// Licensed under the Apache License, Version 2.0, <LICENSE-APACHE or
// http://apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT or
// http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

use super::guide::{GuideTracker, XInputGuide, MAX_XINPUT_SLOTS};
use super::hid::{is_supported_vid_pid, HidDeviceDescriptor, HidEvent, HidWaker, HidWorker};
use super::hid_common::PackedPower;
use super::FfDevice;
use crate::native_ev_codes as nec;
use crate::{utils, AxisInfo, Event, EventType, PlatformError, PowerInfo};

#[cfg(feature = "serde-serialize")]
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fmt::{Display, Formatter, Result as FmtResult};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};
use uuid::Uuid;
use windows::core::{Interface, HSTRING};
use windows::Devices::Power::BatteryReport;
use windows::Foundation::EventHandler;
use windows::Gaming::Input::{
    GameControllerSwitchPosition, Gamepad as WgiGamepad, GamepadButtons, GamepadReading,
    RawGameController,
};
use windows::System::Power::BatteryStatus;

const SDL_HARDWARE_BUS_USB: u32 = 0x03;
// const SDL_HARDWARE_BUS_BLUETOOTH: u32 = 0x05;

// The general consensus is that standard xbox controllers poll at ~125 hz which
// means 8 ms between updates.
// Seems like a good target for how often we update the background thread.
const EVENT_THREAD_SLEEP_TIME: u64 = 8;

const WGI_TO_GILRS_BUTTON_MAP: [(GamepadButtons, crate::EvCode); 14] = [
    (GamepadButtons::DPadUp, nec::BTN_DPAD_UP),
    (GamepadButtons::DPadDown, nec::BTN_DPAD_DOWN),
    (GamepadButtons::DPadLeft, nec::BTN_DPAD_LEFT),
    (GamepadButtons::DPadRight, nec::BTN_DPAD_RIGHT),
    (GamepadButtons::Menu, nec::BTN_START),
    (GamepadButtons::View, nec::BTN_SELECT),
    (GamepadButtons::LeftThumbstick, nec::BTN_LTHUMB),
    (GamepadButtons::RightThumbstick, nec::BTN_RTHUMB),
    (GamepadButtons::LeftShoulder, nec::BTN_LT),
    (GamepadButtons::RightShoulder, nec::BTN_RT),
    (GamepadButtons::A, nec::BTN_SOUTH),
    (GamepadButtons::B, nec::BTN_EAST),
    (GamepadButtons::X, nec::BTN_WEST),
    (GamepadButtons::Y, nec::BTN_NORTH),
];

/// This is similar to `gilrs_core::Event` but has a raw_game_controller that still needs to be
/// converted to a gilrs gamepad id.
#[derive(Debug)]
pub(crate) struct WgiEvent {
    raw_game_controller: RawGameController,
    event: EventType,
    pub time: SystemTime,
}

impl WgiEvent {
    fn new(raw_game_controller: RawGameController, event: EventType) -> Self {
        let time = utils::time_now();
        WgiEvent {
            raw_game_controller,
            event,
            time,
        }
    }
}

/// Irori patch: unified event stream shared between WGI and the native Win32
/// HID PlayStation / Nintendo reader.
#[derive(Debug)]
pub(crate) enum BackendEvent {
    Wgi(WgiEvent),
    Hid(HidEvent),
}

fn is_hid_managed_controller(controller: &RawGameController) -> bool {
    let Ok(vid) = controller.HardwareVendorId() else {
        return false;
    };
    let Ok(pid) = controller.HardwareProductId() else {
        return false;
    };
    is_supported_vid_pid(vid, pid)
}

/// Irori patch: a key for `controller` that stays the same while it is connected.
/// `NonRoamableId` fails on some Windows builds, and upstream then dropped every
/// event of the controller (or failed to start). WinRT hands out one object per
/// connected controller (SDL's backend compares them the same way), so its
/// address stands in.
fn controller_key(controller: &RawGameController) -> HSTRING {
    controller
        .NonRoamableId()
        .unwrap_or_else(|_| HSTRING::from(format!("irori-wgi:{:p}", controller.as_raw())))
}

#[derive(Debug)]
enum ThreadSignal {
    Wake,
    Stop,
}

#[derive(Debug)]
pub struct Gilrs {
    gamepads: Vec<Gamepad>,
    /// Irori patch: events held back behind a synthesized `Connected`.
    pending: VecDeque<Event>,
    rx: Receiver<BackendEvent>,
    join_handle: Option<JoinHandle<()>>,
    stop_tx: Sender<ThreadSignal>,
    /// Irori patch: native Win32 HID worker for PlayStation / Nintendo controllers.
    hid_worker: Option<Box<HidWorker>>,
}

impl Gilrs {
    pub(crate) fn new() -> Result<Self, PlatformError> {
        let (tx, rx) = mpsc::channel();
        let (hid_worker, initial_hid) = match HidWorker::spawn(tx.clone()) {
            Ok((worker, initial)) => (Some(Box::new(worker)), initial),
            Err(e) => {
                warn!("Native HID reader unavailable; falling back to WGI: {e}");
                (None, Vec::new())
            }
        };
        let hid_managed = hid_worker.is_some();
        let hid_waker = hid_worker.as_deref().map(HidWorker::waker);

        let raw_game_controllers = RawGameController::RawGameControllers()
            .map_err(|e| PlatformError::Other(Box::new(e)))?;
        let count = raw_game_controllers
            .Size()
            .map_err(|e| PlatformError::Other(Box::new(e)))?;
        // Intentionally avoiding using RawGameControllers.into_iter() as it triggers a crash when
        // the app is run through steam.
        // https://gitlab.com/gilrs-project/gilrs/-/issues/132
        // Irori patch: a controller that can't be read is skipped, not a reason to
        // leave every other controller unread. PlayStation / Nintendo pads handled by
        // the native HID backend are skipped here to avoid duplicates.
        let mut gamepads = Vec::new();
        for desc in initial_hid {
            gamepads.push(Gamepad::from_hid(gamepads.len() as u32, desc));
        }
        for i in 0..count {
            match raw_game_controllers.GetAt(i) {
                Ok(controller) => {
                    if hid_managed && is_hid_managed_controller(&controller) {
                        continue;
                    }
                    gamepads.push(Gamepad::new(gamepads.len() as u32, controller)?);
                }
                Err(e) => warn!("Failed to read game controller {i}: {e}"),
            }
        }

        let (stop_tx, stop_rx) = mpsc::channel();
        let join_handle = Some(Self::spawn_thread(
            tx,
            stop_tx.clone(),
            stop_rx,
            hid_managed,
            hid_waker,
        )?);
        Ok(Gilrs {
            gamepads,
            pending: VecDeque::new(),
            rx,
            join_handle,
            stop_tx,
            hid_worker,
        })
    }

    // Irori patch: no panics here. With `panic = "abort"` one ends the whole
    // program, and a panic in a WinRT callback can't unwind anyway. Also sleep
    // on `stop_rx.recv()` when no controllers are connected instead of polling
    // WinRT at 125 Hz in idle.
    fn spawn_thread(
        tx: Sender<BackendEvent>,
        wake_tx: Sender<ThreadSignal>,
        stop_rx: Receiver<ThreadSignal>,
        hid_managed: bool,
        hid_waker: Option<HidWaker>,
    ) -> Result<JoinHandle<()>, PlatformError> {
        let added_tx = tx.clone();
        let added_wake_tx = wake_tx;
        let added_hid_waker = hid_waker.clone();
        let added_handler = EventHandler::<RawGameController>::new(move |_, g| {
            if let Some(waker) = added_hid_waker.as_ref() {
                waker.wake();
            }
            if let Some(g) = g.as_ref() {
                if hid_managed && is_hid_managed_controller(g) {
                    return Ok(());
                }
                // Fails only once `Gilrs` is gone.
                let _ = added_tx.send(BackendEvent::Wgi(WgiEvent::new(
                    g.clone(),
                    EventType::Connected,
                )));
            }
            let _ = added_wake_tx.send(ThreadSignal::Wake);
            Ok(())
        });
        let controller_added_token = RawGameController::RawGameControllerAdded(&added_handler)
            .map_err(|e| PlatformError::Other(Box::new(e)))?;

        let removed_tx = tx.clone();
        let removed_hid_waker = hid_waker;
        let removed_handler = EventHandler::<RawGameController>::new(move |_, g| {
            if let Some(waker) = removed_hid_waker.as_ref() {
                waker.wake();
            }
            if let Some(g) = g.as_ref() {
                if hid_managed && is_hid_managed_controller(g) {
                    return Ok(());
                }
                let _ = removed_tx.send(BackendEvent::Wgi(WgiEvent::new(
                    g.clone(),
                    EventType::Disconnected,
                )));
            }
            Ok(())
        });
        let controller_removed_token =
            match RawGameController::RawGameControllerRemoved(&removed_handler) {
                Ok(token) => token,
                Err(e) => {
                    let _ = RawGameController::RemoveRawGameControllerAdded(controller_added_token);
                    return Err(PlatformError::Other(Box::new(e)));
                }
            };

        std::thread::Builder::new()
            .name("gilrs".to_owned())
            .spawn(move || {
                let mut controllers: Vec<RawGameController> = Vec::new();
                let mut keys: Vec<HSTRING> = Vec::new();
                let mut wgi_gamepads: Vec<(HSTRING, RawGameController)> = Vec::new();
                let xinput_guide = XInputGuide::load();
                let mut guide_tracker: GuideTracker<HSTRING> = GuideTracker::default();
                // To avoid allocating every update, store old and new readings for every controller
                // and swap their memory
                let mut readings: Vec<(HSTRING, Reading, Reading)> = Vec::new();
                loop {
                    let mut should_stop = false;
                    loop {
                        match stop_rx.try_recv() {
                            Ok(ThreadSignal::Stop) => {
                                should_stop = true;
                                break;
                            }
                            Ok(ThreadSignal::Wake) => {}
                            Err(TryRecvError::Disconnected) => {
                                warn!("stop_rx channel disconnected prematurely");
                                should_stop = true;
                                break;
                            }
                            Err(TryRecvError::Empty) => break,
                        }
                    }
                    if should_stop {
                        break;
                    }
                    controllers.clear();
                    // Avoiding using RawGameControllers().into_iter() here due to it causing an
                    // unhandled exception when the app is running through steam.
                    // https://gitlab.com/gilrs-project/gilrs/-/issues/132
                    if let Ok(raw_game_controllers) = RawGameController::RawGameControllers() {
                        let count = raw_game_controllers.Size().unwrap_or_default();
                        for index in 0..count {
                            if let Ok(controller) = raw_game_controllers.GetAt(index) {
                                if hid_managed && is_hid_managed_controller(&controller) {
                                    continue;
                                }
                                controllers.push(controller);
                            }
                        }
                    }

                    // Irori patch: forget the readings of controllers that are gone,
                    // so the list stays as long as the controllers connected.
                    keys.clear();
                    keys.extend(controllers.iter().map(controller_key));
                    readings.retain(|(id, ..)| keys.contains(id));

                    if controllers.is_empty() {
                        guide_tracker.clear();
                        // Irori patch: block with zero wakeups while no controller is
                        // connected; `RawGameControllerAdded` wakes us via `ThreadSignal::Wake`.
                        match stop_rx.recv() {
                            Ok(ThreadSignal::Wake) => continue,
                            Ok(ThreadSignal::Stop) | Err(_) => break,
                        }
                    }

                    wgi_gamepads.clear();
                    for (controller, id) in controllers.iter().zip(keys.iter()) {
                        let id = id.clone();
                        // Find readings for this controller or insert new ones.
                        let index = match readings.iter().position(|(other_id, ..)| id == *other_id)
                        {
                            None => {
                                // Irori patch: a controller that can't be read yet (one
                                // being disconnected) is tried again next round instead
                                // of panicking.
                                let reading = match WgiGamepad::FromGameController(controller) {
                                    Ok(wgi_gamepad) => match wgi_gamepad.GetCurrentReading() {
                                        Ok(reading) => Reading::Gamepad(reading),
                                        Err(_) => continue,
                                    },
                                    _ => match RawGamepadReading::new(controller) {
                                        Ok(reading) => Reading::Raw(reading),
                                        Err(_) => continue,
                                    },
                                };

                                readings.push((id.clone(), reading.clone(), reading));
                                readings.len() - 1
                            }
                            Some(i) => i,
                        };

                        let (_, old_reading, new_reading) = &mut readings[index];
                        if new_reading.is_gamepad() {
                            wgi_gamepads.push((id, controller.clone()));
                        }

                        // Make last update's reading the old reading and get a new one.
                        std::mem::swap(old_reading, new_reading);
                        if let Err(e) = new_reading.update(controller) {
                            if e.code().is_err() {
                                error!("Reading::update() function failed with {e}");
                            }
                        }

                        // Skip if this is the same reading as the last one.
                        if old_reading.time() == new_reading.time() {
                            continue;
                        }

                        Reading::send_events_for_differences(
                            old_reading,
                            new_reading,
                            controller,
                            &tx,
                        );
                    }
                    // Irori patch: poll the Guide button via XInput's `XInputGetStateEx`
                    // (ordinal 100) for WGI `Gamepad` controllers, since WGI omits Guide.
                    if let Some(xinput) = xinput_guide.as_ref() {
                        let slots = if wgi_gamepads.is_empty() {
                            [false; MAX_XINPUT_SLOTS]
                        } else {
                            xinput.read_guide_buttons()
                        };
                        guide_tracker.sync(&wgi_gamepads, slots, |controller, pressed| {
                            let event = if pressed {
                                EventType::ButtonPressed(nec::BTN_MODE)
                            } else {
                                EventType::ButtonReleased(nec::BTN_MODE)
                            };
                            let _ = tx
                                .send(BackendEvent::Wgi(WgiEvent::new(controller.clone(), event)));
                        });
                    }
                    match stop_rx.recv_timeout(Duration::from_millis(EVENT_THREAD_SLEEP_TIME)) {
                        Ok(ThreadSignal::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                        Ok(ThreadSignal::Wake) | Err(RecvTimeoutError::Timeout) => {}
                    }
                }

                if let Err(e) =
                    RawGameController::RemoveRawGameControllerAdded(controller_added_token)
                {
                    error!("Failed to remove RawGameControllerAdded event handler: {e}");
                }

                if let Err(e) =
                    RawGameController::RemoveRawGameControllerRemoved(controller_removed_token)
                {
                    error!("Failed to remove RawGameControllerRemoved event handler: {e}");
                }
            })
            .map_err(|e| PlatformError::Other(Box::new(e)))
    }

    pub(crate) fn next_event(&mut self) -> Option<Event> {
        if let Some(event) = self.pending.pop_front() {
            return Some(event);
        }
        self.rx
            .try_recv()
            .ok()
            .and_then(|event: BackendEvent| self.handle_event(event))
    }

    pub(crate) fn next_event_blocking(&mut self, timeout: Option<Duration>) -> Option<Event> {
        if let Some(event) = self.pending.pop_front() {
            return Some(event);
        }
        if let Some(timeout) = timeout {
            self.rx
                .recv_timeout(timeout)
                .ok()
                .and_then(|event: BackendEvent| self.handle_event(event))
        } else {
            self.rx
                .recv()
                .ok()
                .and_then(|event: BackendEvent| self.handle_event(event))
        }
    }

    fn handle_event(&mut self, event: BackendEvent) -> Option<Event> {
        match event {
            BackendEvent::Wgi(wgi_event) => self.handle_wgi_event(wgi_event),
            BackendEvent::Hid(hid_event) => self.handle_hid_event(hid_event),
        }
    }

    fn handle_wgi_event(&mut self, wgi_event: WgiEvent) -> Option<Event> {
        // Find the index of the gamepad in our vec or insert it
        let key = controller_key(&wgi_event.raw_game_controller);
        let id = match self
            .gamepads
            .iter()
            .position(|gamepad| gamepad.non_roamable_id == key)
        {
            Some(id) => id,
            // Irori patch: nothing to forget about a controller never seen.
            None if matches!(wgi_event.event, EventType::Disconnected) => return None,
            None => match Gamepad::new(self.gamepads.len() as u32, wgi_event.raw_game_controller) {
                Ok(gamepad) => {
                    self.gamepads.push(gamepad);
                    let id = self.gamepads.len() - 1;
                    // Irori patch: the reading thread can see a new controller before
                    // its `Connected` arrives, and gilrs indexes a gamepad's state by
                    // id from `Connected` on: any other first event panicked there.
                    // Announce the controller first and hold the event back.
                    if !matches!(wgi_event.event, EventType::Connected) {
                        self.pending.push_back(Event {
                            id,
                            event: wgi_event.event,
                            time: wgi_event.time,
                        });
                        return Some(Event {
                            id,
                            event: EventType::Connected,
                            time: wgi_event.time,
                        });
                    }
                    id
                }
                Err(_) => {
                    return None;
                }
            },
        };

        match wgi_event.event {
            EventType::Connected => self.gamepads[id].is_connected = true,
            EventType::Disconnected => self.gamepads[id].is_connected = false,
            _ => (),
        }
        Some(Event {
            id,
            event: wgi_event.event,
            time: wgi_event.time,
        })
    }

    fn handle_hid_event(&mut self, hid_event: HidEvent) -> Option<Event> {
        let key = hid_event.descriptor.key.clone();
        let id = match self
            .gamepads
            .iter()
            .position(|gamepad| gamepad.non_roamable_id == key)
        {
            Some(id) => {
                if matches!(hid_event.event, EventType::Connected) {
                    self.gamepads[id].refresh_hid(hid_event.descriptor);
                }
                id
            }
            None if matches!(hid_event.event, EventType::Disconnected) => return None,
            None => {
                let id = self.gamepads.len();
                self.gamepads
                    .push(Gamepad::from_hid(id as u32, hid_event.descriptor));
                if !matches!(hid_event.event, EventType::Connected) {
                    self.pending.push_back(Event {
                        id,
                        event: hid_event.event,
                        time: hid_event.time,
                    });
                    return Some(Event {
                        id,
                        event: EventType::Connected,
                        time: hid_event.time,
                    });
                }
                id
            }
        };

        match hid_event.event {
            EventType::Connected => self.gamepads[id].is_connected = true,
            EventType::Disconnected => self.gamepads[id].is_connected = false,
            _ => (),
        }
        Some(Event {
            id,
            event: hid_event.event,
            time: hid_event.time,
        })
    }

    pub fn gamepad(&self, id: usize) -> Option<&Gamepad> {
        self.gamepads.get(id)
    }

    pub fn last_gamepad_hint(&self) -> usize {
        self.gamepads.len()
    }
}

impl Drop for Gilrs {
    fn drop(&mut self) {
        if let Err(e) = self.stop_tx.send(ThreadSignal::Stop) {
            warn!("Failed to send stop signal to thread: {e:?}");
        }
        drop(self.hid_worker.take());
        if let Some(handle) = self.join_handle.take() {
            if let Err(e) = handle.join() {
                warn!("Failed to join thread: {e:?}");
            }
        }
    }
}

#[derive(Debug, Clone)]
struct RawGamepadReading {
    axes: Vec<f64>,
    buttons: Vec<bool>,
    switches: Vec<GameControllerSwitchPosition>,
    time: u64,
}

impl RawGamepadReading {
    fn new(raw_game_controller: &RawGameController) -> windows::core::Result<Self> {
        let axis_count = raw_game_controller.AxisCount()? as usize;
        let button_count = raw_game_controller.ButtonCount()? as usize;
        let switch_count = raw_game_controller.SwitchCount()? as usize;
        let mut new = Self {
            axes: vec![0.0; axis_count],
            buttons: vec![false; button_count],
            switches: vec![GameControllerSwitchPosition::default(); switch_count],
            time: 0,
        };
        new.time = raw_game_controller.GetCurrentReading(
            &mut new.buttons,
            &mut new.switches,
            &mut new.axes,
        )?;
        Ok(new)
    }

    fn update(&mut self, raw_game_controller: &RawGameController) -> windows::core::Result<()> {
        self.time = raw_game_controller.GetCurrentReading(
            &mut self.buttons,
            &mut self.switches,
            &mut self.axes,
        )?;
        Ok(())
    }
}

/// Treats switches like a two axes similar to a Directional pad.
/// Returns a tuple containing the values of the x and y axis.
/// Value's range is -1 to 1.
fn direction_from_switch(switch: GameControllerSwitchPosition) -> (i32, i32) {
    match switch {
        GameControllerSwitchPosition::Up => (0, 1),
        GameControllerSwitchPosition::Down => (0, -1),
        GameControllerSwitchPosition::Right => (1, 0),
        GameControllerSwitchPosition::Left => (-1, 0),
        GameControllerSwitchPosition::UpLeft => (-1, 1),
        GameControllerSwitchPosition::UpRight => (1, 1),
        GameControllerSwitchPosition::DownLeft => (-1, -1),
        GameControllerSwitchPosition::DownRight => (1, -1),
        _ => (0, 0),
    }
}

#[derive(Clone)]
enum Reading {
    Raw(RawGamepadReading),
    Gamepad(GamepadReading),
}

impl Reading {
    fn time(&self) -> u64 {
        match self {
            Reading::Raw(r) => r.time,
            Reading::Gamepad(r) => r.Timestamp,
        }
    }

    fn update(&mut self, controller: &RawGameController) -> windows::core::Result<()> {
        match self {
            Reading::Raw(raw_reading) => {
                raw_reading.update(controller)?;
            }
            Reading::Gamepad(gamepad_reading) => {
                let gamepad: WgiGamepad = WgiGamepad::FromGameController(controller)?;
                *gamepad_reading = gamepad.GetCurrentReading()?;
            }
        }
        Ok(())
    }

    fn send_events_for_differences(
        old: &Self,
        new: &Self,
        controller: &RawGameController,
        tx: &Sender<BackendEvent>,
    ) {
        match (old, new) {
            // WGI RawGameController
            (Reading::Raw(old), Reading::Raw(new)) => {
                // Axis changes
                for index in 0..new.axes.len() {
                    if old.axes.get(index) != new.axes.get(index) {
                        // https://github.com/libsdl-org/SDL/blob/6af17369ca773155bd7f39b8801725c4a6d52e4f/src/joystick/windows/SDL_windows_gaming_input.c#L863
                        let value = ((new.axes[index] * 65535.0) - 32768.0) as i32;
                        let event_type = EventType::AxisValueChanged(
                            value,
                            crate::EvCode(EvCode {
                                kind: EvCodeKind::Axis,
                                index: index as u32,
                            }),
                        );
                        let _ = tx.send(BackendEvent::Wgi(WgiEvent::new(
                            controller.clone(),
                            event_type,
                        )));
                    }
                }
                for index in 0..new.buttons.len() {
                    if old.buttons.get(index) != new.buttons.get(index) {
                        let event_type = match new.buttons[index] {
                            true => EventType::ButtonPressed(crate::EvCode(EvCode {
                                kind: EvCodeKind::Button,
                                index: index as u32,
                            })),
                            false => EventType::ButtonReleased(crate::EvCode(EvCode {
                                kind: EvCodeKind::Button,
                                index: index as u32,
                            })),
                        };
                        let _ = tx.send(BackendEvent::Wgi(WgiEvent::new(
                            controller.clone(),
                            event_type,
                        )));
                    }
                }

                for index in 0..old.switches.len().min(new.switches.len()) {
                    let (old_x, old_y) = direction_from_switch(old.switches[index]);
                    let (new_x, new_y) = direction_from_switch(new.switches[index]);
                    if old_x != new_x {
                        let event_type = EventType::AxisValueChanged(
                            new_x,
                            crate::EvCode(EvCode {
                                kind: EvCodeKind::Switch,
                                index: (index * 2) as u32,
                            }),
                        );
                        let _ = tx.send(BackendEvent::Wgi(WgiEvent::new(
                            controller.clone(),
                            event_type,
                        )));
                    }
                    if old_y != new_y {
                        let event_type = EventType::AxisValueChanged(
                            -new_y,
                            crate::EvCode(EvCode {
                                kind: EvCodeKind::Switch,
                                index: (index * 2) as u32 + 1,
                            }),
                        );
                        let _ = tx.send(BackendEvent::Wgi(WgiEvent::new(
                            controller.clone(),
                            event_type,
                        )));
                    }
                }
            }
            // WGI Gamepad
            (Reading::Gamepad(old), Reading::Gamepad(new)) => {
                #[rustfmt::skip]
                let axes = [
                    (new.LeftTrigger, old.LeftTrigger, nec::AXIS_LT2, 1.0),
                    (new.RightTrigger, old.RightTrigger, nec::AXIS_RT2, 1.0),
                    (new.LeftThumbstickX, old.LeftThumbstickX, nec::AXIS_LSTICKX, 1.0),
                    (new.LeftThumbstickY, old.LeftThumbstickY, nec::AXIS_LSTICKY, -1.0),
                    (new.RightThumbstickX, old.RightThumbstickX, nec::AXIS_RSTICKX, 1.0),
                    (new.RightThumbstickY, old.RightThumbstickY, nec::AXIS_RSTICKY, -1.0),
                ];
                for (new, old, code, multiplier) in axes {
                    if new != old {
                        let _ = tx.send(BackendEvent::Wgi(WgiEvent::new(
                            controller.clone(),
                            EventType::AxisValueChanged(
                                (multiplier * new * i32::MAX as f64) as i32,
                                code,
                            ),
                        )));
                    }
                }

                for (current_button, ev_code) in WGI_TO_GILRS_BUTTON_MAP {
                    if (new.Buttons & current_button) != (old.Buttons & current_button) {
                        let _ = match new.Buttons & current_button != GamepadButtons::None {
                            true => tx.send(BackendEvent::Wgi(WgiEvent::new(
                                controller.clone(),
                                EventType::ButtonPressed(ev_code),
                            ))),
                            false => tx.send(BackendEvent::Wgi(WgiEvent::new(
                                controller.clone(),
                                EventType::ButtonReleased(ev_code),
                            ))),
                        };
                    }
                }
            }
            (a, b) => {
                warn!(
                    "WGI Controller changed from gamepad: {} to gamepad: {}. Could not compare \
                     last update.",
                    a.is_gamepad(),
                    b.is_gamepad()
                );
                #[cfg(debug_assertions)]
                panic!(
                    "Controllers shouldn't change type between updates, likely programmer error"
                );
            }
        }
    }

    fn is_gamepad(&self) -> bool {
        matches!(self, Reading::Gamepad(_))
    }
}

#[derive(Debug)]
enum GamepadBackend {
    Wgi {
        /// This is the generic controller handle without any mappings
        /// https://learn.microsoft.com/en-us/uwp/api/windows.gaming.input.rawgamecontroller
        raw_game_controller: RawGameController,
        /// If the controller has a [Gamepad](https://learn.microsoft.com/en-us/uwp/api/windows.gaming.input.gamepad?view=winrt-22621)
        /// mapping, this is used to access the mapped values.
        wgi_gamepad: Option<WgiGamepad>,
    },
    /// Irori patch: native Win32 HID PlayStation / Nintendo controller.
    Hid(HidDeviceDescriptor),
}

#[derive(Debug)]
pub struct Gamepad {
    id: u32,
    name: String,
    uuid: Uuid,
    is_connected: bool,
    /// An ID for this device that will survive disconnects and restarts.
    /// [NonRoamableIds](https://learn.microsoft.com/en-us/uwp/api/windows.gaming.input.rawgamecontroller.nonroamableid)
    ///
    /// Changes if plugged into a different port and is not the same between different applications
    /// or PCs.
    non_roamable_id: HSTRING,
    backend: GamepadBackend,
    axes: Option<Vec<EvCode>>,
    buttons: Option<Vec<EvCode>>,
}

impl Gamepad {
    fn new(id: u32, raw_game_controller: RawGameController) -> Result<Gamepad, PlatformError> {
        let is_connected = true;

        let non_roamable_id = controller_key(&raw_game_controller);

        // See if we can cast this to a windows definition of a gamepad
        let wgi_gamepad = WgiGamepad::FromGameController(&raw_game_controller).ok();
        let name = match raw_game_controller.DisplayName() {
            Ok(hstring) => hstring.to_string_lossy(),
            Err(_) => "unknown".to_string(),
        };

        let uuid = match wgi_gamepad.is_some() {
            true => Uuid::nil(),
            false => {
                let vendor_id = raw_game_controller.HardwareVendorId().unwrap_or(0).to_be();
                let product_id = raw_game_controller.HardwareProductId().unwrap_or(0).to_be();
                let version = 0;

                // SDL uses the SDL_HARDWARE_BUS_BLUETOOTH bustype for IsWireless devices:
                // https://github.com/libsdl-org/SDL/blob/294ccba0a23b37fffef62189423444f93732e565/src/joystick/windows/SDL_windows_gaming_input.c#L335-L338
                // In my testing though, it caused my controllers to not find mappings.
                // SDL only uses their WGI implementation for UWP apps so I guess it hasn't been
                // used enough for people to submit mappings with the different bustype.
                let bustype = SDL_HARDWARE_BUS_USB.to_be();

                Uuid::from_fields(
                    bustype,
                    vendor_id,
                    0,
                    &[
                        (product_id >> 8) as u8,
                        product_id as u8,
                        0,
                        0,
                        (version >> 8) as u8,
                        version as u8,
                        0,
                        0,
                    ],
                )
            }
        };

        let needs_raw_elements = wgi_gamepad.is_none();
        let mut gamepad = Gamepad {
            id,
            name,
            uuid,
            is_connected,
            non_roamable_id,
            backend: GamepadBackend::Wgi {
                raw_game_controller,
                wgi_gamepad,
            },
            axes: None,
            buttons: None,
        };

        if needs_raw_elements {
            gamepad.collect_axes_and_buttons();
        }

        Ok(gamepad)
    }

    fn from_hid(id: u32, descriptor: HidDeviceDescriptor) -> Gamepad {
        let name = descriptor.name.clone();
        let non_roamable_id = descriptor.key.clone();
        Gamepad {
            id,
            name,
            uuid: Uuid::nil(),
            is_connected: true,
            non_roamable_id,
            backend: GamepadBackend::Hid(descriptor),
            axes: None,
            buttons: None,
        }
    }

    fn refresh_hid(&mut self, descriptor: HidDeviceDescriptor) {
        self.name = descriptor.name.clone();
        self.backend = GamepadBackend::Hid(descriptor);
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn uuid(&self) -> Uuid {
        self.uuid
    }

    pub fn vendor_id(&self) -> Option<u16> {
        match &self.backend {
            GamepadBackend::Wgi {
                raw_game_controller,
                ..
            } => raw_game_controller.HardwareVendorId().ok(),
            GamepadBackend::Hid(desc) => Some(desc.vendor_id),
        }
    }

    pub fn product_id(&self) -> Option<u16> {
        match &self.backend {
            GamepadBackend::Wgi {
                raw_game_controller,
                ..
            } => raw_game_controller.HardwareProductId().ok(),
            GamepadBackend::Hid(desc) => Some(desc.product_id),
        }
    }

    pub fn is_connected(&self) -> bool {
        self.is_connected
    }

    pub fn power_info(&self) -> PowerInfo {
        match &self.backend {
            GamepadBackend::Wgi {
                raw_game_controller,
                ..
            } => Self::wgi_power_info_err(raw_game_controller).unwrap_or(PowerInfo::Unknown),
            GamepadBackend::Hid(desc) => PackedPower::decode(desc.power.load(Ordering::Relaxed)),
        }
    }

    /// Using this function so we can easily map errors to unknown
    fn wgi_power_info_err(
        raw_game_controller: &RawGameController,
    ) -> windows::core::Result<PowerInfo> {
        if !raw_game_controller.IsWireless()? {
            return Ok(PowerInfo::Wired);
        }
        let report: BatteryReport = raw_game_controller.TryGetBatteryReport()?;
        let status: BatteryStatus = report.Status()?;

        let power_info = match status {
            BatteryStatus::Discharging | BatteryStatus::Charging => {
                let full = report.FullChargeCapacityInMilliwattHours()?.GetInt32()? as f32;
                let remaining = report.RemainingCapacityInMilliwattHours()?.GetInt32()? as f32;
                let percent: u8 = ((remaining / full) * 100.0) as u8;
                match status {
                    _ if percent == 100 => PowerInfo::Charged,
                    BatteryStatus::Discharging => PowerInfo::Discharging(percent),
                    BatteryStatus::Charging => PowerInfo::Charging(percent),
                    _ => unreachable!(),
                }
            }
            BatteryStatus::NotPresent => PowerInfo::Wired,
            BatteryStatus::Idle => PowerInfo::Charged,
            BatteryStatus(_) => PowerInfo::Unknown,
        };
        Ok(power_info)
    }

    pub fn is_ff_supported(&self) -> bool {
        match &self.backend {
            GamepadBackend::Wgi {
                raw_game_controller,
                wgi_gamepad,
            } => {
                wgi_gamepad.is_some()
                    && raw_game_controller
                        .ForceFeedbackMotors()
                        .ok()
                        .map(|motors| motors.First())
                        .is_some()
            }
            GamepadBackend::Hid(desc) => desc.rumble.is_supported(),
        }
    }

    pub fn ff_device(&self) -> Option<FfDevice> {
        match &self.backend {
            GamepadBackend::Wgi { wgi_gamepad, .. } => {
                Some(FfDevice::new(self.id, wgi_gamepad.clone()))
            }
            GamepadBackend::Hid(desc) => Some(FfDevice::new_hid(self.id, Arc::clone(&desc.rumble))),
        }
    }

    pub fn buttons(&self) -> &[EvCode] {
        match &self.buttons {
            None => &native_ev_codes::BUTTONS,
            Some(buttons) => buttons,
        }
    }

    pub fn axes(&self) -> &[EvCode] {
        match &self.axes {
            None => &native_ev_codes::AXES,
            Some(axes) => axes,
        }
    }

    pub(crate) fn axis_info(&self, nec: EvCode) -> Option<&AxisInfo> {
        // If it isn't a Windows "Gamepad" (or native HID PlayStation / Nintendo pad) then return
        // what we want SDL mappings to be able to use
        if matches!(
            &self.backend,
            GamepadBackend::Wgi {
                wgi_gamepad: None,
                ..
            }
        ) {
            return match nec.kind {
                EvCodeKind::Button => None,
                EvCodeKind::Axis => Some(&AxisInfo {
                    min: i16::MIN as i32,
                    max: i16::MAX as i32,
                    deadzone: None,
                }),
                EvCodeKind::Switch => Some(&AxisInfo {
                    min: -1,
                    max: 1,
                    deadzone: None,
                }),
            };
        }

        // For Windows Gamepads (and native HID PlayStation / Nintendo pads), the triggers are 0..=i32::MAX
        // and the thumbsticks are -i32::MAX..=i32::MAX.
        // https://learn.microsoft.com/en-us/uwp/api/windows.gaming.input.gamepadreading#fields
        match nec {
            native_ev_codes::AXIS_LT2 | native_ev_codes::AXIS_RT2 => Some(&AxisInfo {
                min: 0,
                max: i32::MAX,
                deadzone: None,
            }),
            _ => Some(&AxisInfo {
                min: i32::MIN,
                max: i32::MAX,
                deadzone: None,
            }),
        }
    }

    fn collect_axes_and_buttons(&mut self) {
        let GamepadBackend::Wgi {
            raw_game_controller,
            ..
        } = &self.backend
        else {
            return;
        };
        // Irori patch: avoid panicking if a controller disconnects during enumeration.
        let axis_count = raw_game_controller.AxisCount().unwrap_or(0).max(0) as u32;
        let button_count = raw_game_controller.ButtonCount().unwrap_or(0).max(0) as u32;
        let switch_count = raw_game_controller.SwitchCount().unwrap_or(0).max(0) as u32;
        self.buttons = Some(
            (0..button_count)
                .map(|index| EvCode {
                    kind: EvCodeKind::Button,
                    index,
                })
                .collect(),
        );
        self.axes = Some(
            (0..axis_count)
                .map(|index| EvCode {
                    kind: EvCodeKind::Axis,
                    index,
                })
                .chain(
                    // Treat switches as two axes
                    (0..switch_count).flat_map(|index| {
                        [
                            EvCode {
                                kind: EvCodeKind::Switch,
                                index: index * 2,
                            },
                            EvCode {
                                kind: EvCodeKind::Switch,
                                index: (index * 2) + 1,
                            },
                        ]
                    }),
                )
                .collect(),
        );
    }
}

#[cfg_attr(feature = "serde-serialize", derive(Serialize, Deserialize))]
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
enum EvCodeKind {
    Button = 0,
    Axis,
    Switch,
}

impl Display for EvCodeKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        match self {
            EvCodeKind::Button => "Button",
            EvCodeKind::Axis => "Axis",
            EvCodeKind::Switch => "Switch",
        }
        .fmt(f)
    }
}

#[cfg_attr(feature = "serde-serialize", derive(Serialize, Deserialize))]
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct EvCode {
    kind: EvCodeKind,
    index: u32,
}

impl EvCode {
    pub fn into_u32(self) -> u32 {
        ((self.kind as u32) << 16) | self.index
    }
}

impl Display for EvCode {
    fn fmt(&self, f: &mut Formatter) -> FmtResult {
        write!(f, "{}({})", self.kind, self.index)
    }
}

pub mod native_ev_codes {
    use super::{EvCode, EvCodeKind};

    pub const AXIS_LSTICKX: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 0,
    };
    pub const AXIS_LSTICKY: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 1,
    };
    pub const AXIS_RSTICKX: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 2,
    };
    pub const AXIS_LT2: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 3,
    };
    pub const AXIS_RT2: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 4,
    };
    pub const AXIS_RSTICKY: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 5,
    };
    pub const AXIS_RT: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 6,
    };
    pub const AXIS_LT: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 7,
    };
    pub const AXIS_LEFTZ: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 8,
    };
    pub const AXIS_RIGHTZ: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 9,
    };

    pub const AXIS_DPADX: EvCode = EvCode {
        kind: EvCodeKind::Switch,
        index: 0,
    };
    pub const AXIS_DPADY: EvCode = EvCode {
        kind: EvCodeKind::Switch,
        index: 1,
    };

    pub const BTN_WEST: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 0,
    };
    pub const BTN_SOUTH: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 1,
    };
    pub const BTN_EAST: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 2,
    };
    pub const BTN_NORTH: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 3,
    };
    pub const BTN_LT: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 4,
    };
    pub const BTN_RT: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 5,
    };
    pub const BTN_LT2: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 6,
    };
    pub const BTN_RT2: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 7,
    };
    pub const BTN_SELECT: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 8,
    };
    pub const BTN_START: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 9,
    };
    pub const BTN_LTHUMB: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 10,
    };
    pub const BTN_RTHUMB: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 11,
    };
    pub const BTN_MODE: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 12,
    };
    pub const BTN_C: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 13,
    };
    pub const BTN_Z: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 14,
    };

    // The DPad for DS4 controllers is a hat/switch that gets mapped to the DPad native event
    // code buttons. These "buttons" don't exist on the DS4 controller, so it doesn't matter
    // what the index is, but if it overlaps with an existing button it will send the event
    // for the overlapping button as a dpad button instead of unknown.
    // By using a large index it should avoid this.
    pub const BTN_DPAD_UP: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: u32::MAX - 3,
    };
    pub const BTN_DPAD_RIGHT: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: u32::MAX - 2,
    };
    pub const BTN_DPAD_DOWN: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: u32::MAX - 1,
    };
    pub const BTN_DPAD_LEFT: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: u32::MAX,
    };

    // Irori patch: include `BTN_MODE` so `gilrs::Mapping::default` keeps the
    // Guide mapping for WGI `Gamepad` controllers fed via `XInputGetStateEx`.
    pub(super) static BUTTONS: [EvCode; 15] = [
        BTN_WEST,
        BTN_SOUTH,
        BTN_EAST,
        BTN_NORTH,
        BTN_LT,
        BTN_RT,
        BTN_SELECT,
        BTN_START,
        BTN_MODE,
        BTN_LTHUMB,
        BTN_RTHUMB,
        BTN_DPAD_UP,
        BTN_DPAD_RIGHT,
        BTN_DPAD_DOWN,
        BTN_DPAD_LEFT,
    ];

    pub(super) static AXES: [EvCode; 6] = [
        AXIS_LSTICKX,
        AXIS_LSTICKY,
        AXIS_RSTICKX,
        AXIS_LT2,
        AXIS_RT2,
        AXIS_RSTICKY,
    ];
}

#[cfg(test)]
mod tests {
    use super::native_ev_codes;

    #[test]
    fn wgi_buttons_include_mode_for_guide() {
        assert!(native_ev_codes::BUTTONS.contains(&native_ev_codes::BTN_MODE));
    }
}
