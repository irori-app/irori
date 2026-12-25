#![no_main]

use irori_packs::font_guard::validate_font_bytes;
use irori_packs::wav_guard::{WavKind, validate_wav_bytes};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = validate_wav_bytes(data, WavKind::Cue);
    let _ = validate_wav_bytes(data, WavKind::Intro);
    let _ = validate_font_bytes(data);
});
