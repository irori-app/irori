#![no_main]

use irori_packs::archive::inspect_pack_archive_bytes;
use irori_packs::manifest::PackManifest;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = inspect_pack_archive_bytes(data);
    let _ = PackManifest::parse_bytes(data);
});
