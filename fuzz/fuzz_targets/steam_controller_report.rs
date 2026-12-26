#![no_main]

use libfuzzer_sys::fuzz_target;

use irori_steam_controller::{SteamControllerState, decode_ble_report, decode_input_report};

fuzz_target!(|data: &[u8]| {
    let prev = SteamControllerState::default();
    let _ = decode_input_report(data, &prev);
    let _ = decode_ble_report(data, &prev);
});
