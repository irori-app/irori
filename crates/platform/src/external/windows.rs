//! Dedicated out-of-context WinEvent loop. No callbacks or process handles
//! are shared with the UI. Closing the channel interrupts the native wait.
#![expect(
    unsafe_code,
    reason = "Win32 event, process wait and registry notification APIs"
)]
use irori_core::activity::ProcessId;
use parking_lot::Mutex;
use std::cell::RefCell;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::Notify;
use windows_sys::Win32::{
    Foundation::{FILETIME, HWND, WAIT_FAILED},
    System::{
        Registry::{REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME, RegNotifyChangeKeyValue},
        Threading::*,
    },
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
        WindowsAndMessaging::*,
    },
};

#[derive(Default)]
struct Data {
    pending: Vec<usize>,
    overflow: bool,
    apps: Vec<u32>,
    processes: Vec<ProcessId>,
}
struct State {
    data: Mutex<Data>,
    wake: Arc<Notify>,
    control: OwnedHandle,
    stop: AtomicBool,
    available: AtomicBool,
}
thread_local! {static LISTENER:RefCell<Option<Arc<State>>>=const{RefCell::new(None)};}

unsafe extern "system" fn on_window(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object != OBJID_WINDOW || child != 0 || hwnd.is_null() {
        return;
    }
    // SAFETY: filter out child windows, never change focus or send input.
    if unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd {
        return;
    }
    LISTENER.with(|s| {
        if let Some(state) = s.borrow().as_ref() {
            let mut data = state.data.lock();
            // HWNDs are only discovery hints. Resolve owners off the callback.
            if data.pending.len() < 64 {
                if !data.pending.contains(&(hwnd as usize)) {
                    data.pending.push(hwnd as usize);
                }
            } else {
                data.overflow = true;
            }
            drop(data);
            state.wake.notify_one();
        }
    });
}

fn event() -> Option<OwnedHandle> {
    // SAFETY: auto-reset event with no name or inherited security attributes.
    let h = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
    if h.is_null() {
        return None;
    }
    // SAFETY: successful CreateEventW returns sole ownership.
    Some(unsafe { OwnedHandle::from_raw_handle(h) })
}
fn process(id: &ProcessId) -> Option<OwnedHandle> {
    // SAFETY: request only observation and synchronization access.
    let h = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            id.pid,
        )
    };
    if h.is_null() {
        return None;
    }
    // SAFETY: close this handle on every return path.
    let owned = unsafe { OwnedHandle::from_raw_handle(h) };
    let (mut start, mut exit, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: handle and all output pointers are live for the query.
    if unsafe { GetProcessTimes(h, &mut start, &mut exit, &mut kernel, &mut user) } == 0 {
        return None;
    }
    let ticks = (u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime);
    (ticks / 10_000_000 == id.started.saturating_add(11_644_473_600)).then_some(owned)
}

struct Hook(HWINEVENTHOOK);
impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: unhook on the registering thread before it exits.
        unsafe {
            UnhookWinEvent(self.0);
        }
    }
}
fn hook(event: u32) -> Option<Hook> {
    // SAFETY: static callback, delivered only to this thread's message queue.
    let h = unsafe {
        SetWinEventHook(
            event,
            event,
            std::ptr::null_mut(),
            Some(on_window),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    (!h.is_null()).then(|| Hook(h))
}

struct Registry {
    key: windows_registry::Key,
    signal: OwnedHandle,
}
impl Registry {
    fn open() -> Option<Self> {
        let key = windows_registry::CURRENT_USER
            .open(r"Software\Valve\Steam\Apps")
            .ok()?;
        Some(Self {
            key,
            signal: event()?,
        })
    }
    fn arm(&self, state: &State) -> bool {
        // SAFETY: the key owns the subscription and is closed before the event.
        if unsafe {
            RegNotifyChangeKeyValue(
                self.key.as_raw(),
                1,
                REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_CHANGE_NAME,
                self.signal.as_raw_handle(),
                1,
            )
        } != 0
        {
            return false;
        }
        let Ok(keys) = self.key.keys() else {
            return false;
        };
        let mut apps: Vec<u32> = keys
            .filter_map(|name| {
                let app = name.parse().ok()?;
                (self.key.open(&name).ok()?.get_u32("Running").ok()? == 1).then_some(app)
            })
            .collect();
        apps.sort_unstable();
        let mut data = state.data.lock();
        if data.apps != apps {
            data.apps = apps;
            state.wake.notify_one();
        }
        true
    }
}

fn listen(state: &Arc<State>, steam: bool) {
    LISTENER.with(|s| s.replace(Some(state.clone())));
    let foreground = (!steam).then(|| hook(EVENT_SYSTEM_FOREGROUND)).flatten();
    let shown = (!steam).then(|| hook(EVENT_OBJECT_SHOW)).flatten();
    let mut reg = if steam {
        Registry::open().filter(|r| r.arm(state))
    } else {
        None
    };
    state.available.store(
        if steam {
            reg.is_some()
        } else {
            foreground.is_some() && shown.is_some()
        },
        Ordering::Release,
    );
    // Cover the race between the first snapshot and subscribing.
    if state.available.load(Ordering::Acquire) {
        state.wake.notify_one();
    }
    let mut watching: Vec<OwnedHandle> = Vec::new();
    while !state.stop.load(Ordering::Acquire) {
        let mut handles = vec![state.control.as_raw_handle()];
        if let Some(r) = &reg {
            handles.push(r.signal.as_raw_handle());
        }
        let first = handles.len();
        handles.extend(watching.iter().map(AsRawHandle::as_raw_handle));
        // SAFETY: at most 62 owned handles, stable for the complete wait.
        let result = unsafe {
            MsgWaitForMultipleObjects(
                handles.len() as u32,
                handles.as_ptr(),
                0,
                INFINITE,
                QS_ALLINPUT,
            )
        };
        if result == WAIT_FAILED {
            break;
        }
        let index = result as usize;
        if index == 0 {
            let ids = state.data.lock().processes.clone();
            watching = ids.iter().take(60).filter_map(process).collect();
        } else if index == handles.len() {
            let mut msg = MSG::default();
            // SAFETY: service the calling thread's own WinEvent delivery queue.
            unsafe {
                while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    if msg.message == WM_QUIT {
                        return;
                    }
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        } else if index < first {
            if reg.as_ref().is_some_and(|r| !r.arm(state)) {
                reg = None;
                state.available.store(false, Ordering::Release);
                state.data.lock().apps.clear();
                state.wake.notify_one();
            }
        } else if index < handles.len() {
            watching.swap_remove(index - first);
            state.wake.notify_one();
        } else {
            break;
        }
    }
}

pub struct NativeSignals(Option<Arc<State>>);
impl NativeSignals {
    pub fn start(wake: Arc<Notify>, steam: bool) -> Self {
        let Some(control) = event() else {
            return Self(None);
        };
        let state = Arc::new(State {
            data: Mutex::default(),
            wake,
            control,
            stop: AtomicBool::new(false),
            available: AtomicBool::new(false),
        });
        let worker = state.clone();
        if std::thread::Builder::new()
            .name("irori-external".into())
            .spawn(move || {
                listen(&worker, steam);
                LISTENER.with(|s| s.take());
                worker.available.store(false, Ordering::Release);
                worker.wake.notify_one();
            })
            .is_err()
        {
            return Self(None);
        }
        Self(Some(state))
    }
    pub fn available(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|s| s.available.load(Ordering::Acquire))
    }
    pub fn drain(&self, consume_windows: bool) -> (Vec<u32>, Vec<u32>) {
        let Some(s) = &self.0 else {
            return Default::default();
        };
        let mut data = s.data.lock();
        // A validation can win the select while a window event is queued.
        // Leave its PID hints for the pending signal instead of losing them.
        if !consume_windows {
            return (Vec::new(), data.apps.clone());
        }
        let mut targets = std::mem::take(&mut data.pending);
        if std::mem::take(&mut data.overflow) {
            targets.clear();
        }
        let apps = data.apps.clone();
        drop(data);
        (
            targets
                .into_iter()
                .filter_map(crate::game_window::event_owner)
                .collect(),
            apps,
        )
    }
    pub fn watch(&mut self, ids: impl Iterator<Item = ProcessId>) {
        let Some(s) = &self.0 else { return };
        let mut next: Vec<_> = ids.collect();
        next.sort_by_key(|p| p.pid);
        let mut data = s.data.lock();
        if data.processes != next {
            data.processes = next;
            // SAFETY: wake only the owner of this live event.
            unsafe {
                SetEvent(s.control.as_raw_handle());
            }
        }
    }
}
impl Drop for NativeSignals {
    fn drop(&mut self) {
        if let Some(s) = &self.0 {
            s.stop.store(true, Ordering::Release);
            // SAFETY: the worker owns a second reference until it unwinds.
            unsafe {
                SetEvent(s.control.as_raw_handle());
            }
        }
    }
}
