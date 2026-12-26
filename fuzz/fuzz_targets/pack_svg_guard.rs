#![no_main]

use irori_packs::svg_guard::{validate_raster_icon_bytes, validate_svg_bytes};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = validate_svg_bytes(data);
    let _ = validate_raster_icon_bytes(data);
});
