#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = irori_web_downloads::torrent_meta::parse_torrent(data);
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = irori_web_downloads::torrent_meta::classify_source(text);
    }
});
