//! The overlay's keyboard shortcut, Ctrl+Shift+O (⌃⇧O on a Mac), on the
//! systems that let a program take one for the whole desktop without extra
//! permissions ([`super::support`]): `RegisterHotKey` on Windows,
//! `RegisterEventHotKey` on macOS (which, unlike watching every key press,
//! needs no Accessibility permission).
//!
//! Also registers the quick launcher's Ctrl+Alt+K (⌃⌥K) via [`register_quick_launch`]
//! and the in-game screenshot key Ctrl+Shift+S (⌃⇧S).

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;

use futures::StreamExt as _;
use futures::channel::mpsc::UnboundedSender;
use gpui_kit::{App, Global};

use super::support::Support;

/// One global shortcut: its id among Irori's and its keys on each system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Key {
    pub(crate) id: u32,
    #[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
    // Read on Windows only.
    pub(crate) windows_key: u32,
    #[cfg_attr(
        not(target_os = "macos"),
        allow(dead_code, reason = "used only on macOS")
    )] // Read on macOS only.
    pub(crate) mac_key: u32,
    /// Control and Shift (the overlay) or Control and Alt (the launcher).
    pub(crate) alt: bool,
}

const OVERLAY: Key = Key {
    id: 1,
    windows_key: super::support::SHORTCUT_KEY as u32,
    mac_key: 0x1F,
    alt: false,
};
const QUICK_LAUNCH: Key = Key {
    id: 2,
    windows_key: 'K' as u32,
    mac_key: 0x28,
    alt: true,
};
const SCREENSHOT: Key = Key {
    id: 3,
    windows_key: 'S' as u32,
    mac_key: 0x01,
    alt: false,
};

/// The quick launcher's keys as the settings name them.
pub const QUICK_LAUNCH_LABEL: &str = if cfg!(target_os = "macos") {
    "⌃⌥K"
} else {
    "Ctrl+Alt+K"
};

/// A global shortcut the shell holds; dropping it gives the keys back.
pub struct GlobalShortcut(
    #[allow(dead_code, reason = "held for its Drop implementation")] platform::Registration,
); // Held for its drop.

/// Take Ctrl+Alt+K (⌃⌥K) for the whole desktop: each press sends to
/// `pressed`. Fails when another program has it. Call on the main thread.
pub fn register_quick_launch(pressed: UnboundedSender<()>) -> anyhow::Result<GlobalShortcut> {
    platform::register(QUICK_LAUNCH, pressed).map(GlobalShortcut)
}

#[derive(Default)]
struct HotkeyState {
    registration: Option<platform::Registration>,
    failed: bool,
    screenshot: Option<platform::Registration>,
    screenshot_failed: bool,
}

impl Global for HotkeyState {}

#[derive(Clone)]
struct Senders {
    overlay: UnboundedSender<()>,
    screenshot: UnboundedSender<()>,
}

fn spawn_listener(handler: fn(&mut App), cx: &mut App) -> UnboundedSender<()> {
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
    cx.spawn(async move |cx| {
        while rx.next().await.is_some() {
            cx.update(handler);
        }
    })
    .detach();
    tx
}

/// Follow the overlay setting and the running games, registering the
/// shortcut while both call for it. Call once at startup.
pub(crate) fn install(cx: &mut App) {
    if !Support::current().shortcut || cx.has_global::<HotkeyState>() {
        return;
    }
    let Some(models) = cx.try_global::<irori_ui::Models>() else {
        return;
    };
    let (settings, statuses) = (models.settings.clone(), models.statuses.clone());
    cx.set_global(HotkeyState::default());
    let senders = Senders {
        overlay: spawn_listener(toggle, cx),
        screenshot: spawn_listener(screenshot, cx),
    };
    let s1 = senders.clone();
    cx.observe(&settings, move |_, cx| sync(&s1, cx)).detach();
    let s2 = senders.clone();
    cx.observe(&statuses, move |_, cx| sync(&s2, cx)).detach();
    sync(&senders, cx);
}

fn sync_slot(
    wanted: bool,
    slot: &mut Option<platform::Registration>,
    failed: &mut bool,
    key: Key,
    tx: &UnboundedSender<()>,
    label: &str,
) {
    match (wanted, slot.is_some()) {
        (true, false) => match platform::register(key, tx.clone()) {
            Ok(registration) => {
                *slot = Some(registration);
                *failed = false;
            }
            Err(e) => {
                if !*failed {
                    tracing::warn!("{label} isn't available: {e:#}");
                }
                *failed = true;
            }
        },
        (false, true) => *slot = None,
        _ => {}
    }
}

fn sync(senders: &Senders, cx: &mut App) {
    let wanted = super::drawer_hint(cx).is_some();
    let shots = super::running_game(cx).is_some() && super::prefs(cx).screenshot_key;
    let state = cx.default_global::<HotkeyState>();
    sync_slot(
        shots,
        &mut state.screenshot,
        &mut state.screenshot_failed,
        SCREENSHOT,
        &senders.screenshot,
        "the screenshot key",
    );
    sync_slot(
        wanted,
        &mut state.registration,
        &mut state.failed,
        OVERLAY,
        &senders.overlay,
        "the in-game overlay's shortcut",
    );
}

fn screenshot(cx: &mut App) {
    if let Some(game) = super::running_game(cx) {
        irori_ui::backend(cx).take_screenshot(Some(game));
    }
}

fn toggle(cx: &mut App) {
    if let Some(game) = super::drawer_hint(cx) {
        super::toggle_in_game_overlay(game, cx);
    }
}
