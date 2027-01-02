//! GPUI-free gamepad hardware core for Irori.
//!
//! Owns the dedicated `gilrs` controller reader thread, Linux `evdev` overlay
//! grab (`EVIOCGRAB`) and lazy device watcher, Windows background `XInput`
//! reader, controller button bindings and calibration, SVG controller geometry,
//! and 60 Hz live stick/trigger telemetry and rumble commands.

pub mod bindings;
pub mod drawing;
pub mod dsu;
#[cfg(any(target_os = "linux", test))]
pub mod evdev;
pub mod grab;
pub mod input;
#[cfg(any(target_os = "linux", test))]
pub mod lazy_linux;
pub mod reader;
#[cfg(feature = "steam-controller")]
pub mod steam_hid;
pub mod telemetry;
pub mod uinput_linux;
#[cfg(windows)]
pub mod xinput;

use std::sync::Arc;

use parking_lot::RwLock;

pub use dsu::{
    DsuServer, DsuStatus, ExternalImuHandle, has_active_subscribers, register_external_imu,
};
pub use grab::{ExternalGrabOwner, InGameInputRouter, InputLease, InputOwner};
pub use input::{
    BackStart, Chord, Chords, ConnectWatch, ControllerKind, Deduper, EchoFilter, GamepadInput,
    GuideTap, HoldRelease, HoldTimer, InputSource, PadButton, PadIdentity, Repeater,
    SelectStartChord, SteamIgnoreList, StickAxis, VIRTUAL_XBOX_PAD_NAME, XInputChords, hold_button,
    is_ignored_device, is_steam_virtual_gamepad, keyboard_equivalent, map_button,
};
pub use reader::{GrabDevice, HoldEvent, Message, SharedConfig};
#[cfg(feature = "steam-controller")]
pub use steam_hid::{SteamControllerDaemon, SteamHidDiagnostic, SteamHidStatus};
pub use telemetry::{
    LivePadSnapshot, RumbleCommand, RumblePattern, TelemetryBridge, TelemetryGuard,
};
pub use uinput_linux::{UinputStatus, VirtualXboxPadSession, check_uinput_access};

/// Button capture mode flags shared atomically between UI capture guards and
/// the reader/XInput threads.
pub const CAPTURE_NONE: u8 = 0;
pub const CAPTURE_CALIBRATED: u8 = 1;
pub const CAPTURE_RAW: u8 = 2;

/// Charge state of a controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Battery {
    #[default]
    Unknown,
    Wired,
    /// Running on battery, level in percent.
    Discharging(u8),
    /// Charging, level in percent.
    Charging(u8),
    Full,
}

impl Battery {
    /// Whether the level is low enough to warn about.
    pub fn is_low(self) -> bool {
        matches!(self, Battery::Discharging(level) if level <= 20)
    }
}

/// How a connected controller reaches the machine.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ConnectionKind {
    #[default]
    Unknown,
    Bluetooth,
    Wireless24GHz,
    Wired,
}

/// A connected controller.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ControllerInfo {
    // Ephemeral reader slot, separate from persistent profile identity.
    pub(crate) reader_id: Option<usize>,
    /// Device name as reported by the driver or SDL mapping.
    pub name: String,
    pub kind: ControllerKind,
    pub battery: Battery,
    /// Detected transport: Bluetooth, 2.4 GHz dongle, USB cable, or unknown.
    pub connection: ConnectionKind,
    /// Whether the controller reports force-feedback (rumble) support.
    pub rumble_supported: bool,
    /// USB ids, when the system reports them.
    pub vendor: Option<u16>,
    pub product: Option<u16>,
    /// 32-character lowercase hex SDL GUID reported by `gilrs`, when available.
    pub sdl_guid: Option<String>,
    /// Its Bluetooth address when it is connected over Bluetooth and the
    /// system lets Irori turn it off.
    pub bluetooth: Option<String>,
}

impl ControllerInfo {
    /// Construct a controller descriptor (useful for calibration fallbacks and tests).
    pub fn new(
        name: impl Into<String>,
        kind: ControllerKind,
        vendor: Option<u16>,
        product: Option<u16>,
    ) -> Self {
        Self {
            reader_id: None,
            name: name.into(),
            kind,
            battery: Battery::Unknown,
            connection: ConnectionKind::Unknown,
            rumble_supported: false,
            vendor,
            product,
            sdl_guid: None,
            bluetooth: None,
        }
    }

    /// Compare hardware slots independently of the battery and connection status.
    pub fn same_device(&self, other: &Self) -> bool {
        self.reader_id == other.reader_id
            && self.vendor == other.vendor
            && self.product == other.product
            && self.name == other.name
    }

    /// Who this controller is, to tell a new one from one already there.
    pub fn identity(&self) -> PadIdentity {
        PadIdentity {
            vendor: self.vendor,
            product: self.product,
            name: self.name.clone(),
        }
    }

    /// Build the SDL descriptor used to export `SDL_GAMECONTROLLERCONFIG` for this pad.
    pub fn sdl_profile(&self) -> irori_settings_schema::controller_prefs::SdlControllerProfile {
        let family_hint = match self.kind {
            ControllerKind::PlayStation4 | ControllerKind::PlayStation5 => "playstation",
            ControllerKind::Nintendo => "nintendo",
            _ => "xbox",
        };
        let guid = self
            .sdl_guid
            .clone()
            .filter(|g| g.len() == 32)
            .or_else(|| {
                let (v, p) = (self.vendor?, self.product?);
                Some(irori_settings_schema::controller_prefs::fallback_usb_guid(
                    v, p,
                ))
            })
            .unwrap_or_else(|| match self.kind {
                ControllerKind::PlayStation5 => "030000004c050000e60c000011810000".to_owned(),
                ControllerKind::PlayStation4 => "030000004c050000c405000011810000".to_owned(),
                ControllerKind::Nintendo => "030000007e0500000920000011810000".to_owned(),
                _ => "030000005e040000120b00000b050000".to_owned(),
            });
        let base_mapping = irori_settings_schema::controller_prefs::default_sdl_base_mapping(
            family_hint,
            Some(&guid),
        )
        .to_owned();
        irori_settings_schema::controller_prefs::SdlControllerProfile {
            guid,
            name: self.name.clone(),
            base_mapping,
        }
    }
}

static CONNECTED: RwLock<Vec<ControllerInfo>> = RwLock::new(Vec::new());
static INPUT_ROUTER: RwLock<Option<Arc<InGameInputRouter>>> = RwLock::new(None);

/// Register the process-wide [`InGameInputRouter`] installed by the UI layer so
/// services (such as Linux `uinput` virtual pads) coordinate exclusive `EVIOCGRAB`
/// without contending with overlays.
pub fn set_input_router(router: Arc<InGameInputRouter>) {
    *INPUT_ROUTER.write() = Some(router);
}

/// Process-wide [`InGameInputRouter`], if the UI has installed gamepad support.
pub fn input_router() -> Option<Arc<InGameInputRouter>> {
    INPUT_ROUTER.read().clone()
}

/// Update the process-wide connected controller snapshot.
pub fn set_connected(list: Vec<ControllerInfo>) {
    *CONNECTED.write() = list;
}

/// Names of the connected controllers, for the settings page. Empty until the
/// gamepad reader runs and a controller is plugged in.
pub fn connected_controllers() -> Vec<String> {
    CONNECTED.read().iter().map(|c| c.name.clone()).collect()
}

/// Details of the connected controllers.
pub fn controllers() -> Vec<ControllerInfo> {
    CONNECTED.read().clone()
}
