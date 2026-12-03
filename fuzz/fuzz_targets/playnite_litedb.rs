#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(db) = irori_extras::playnite::litedb::LiteDb::from_bytes(data.to_vec()) {
        for name in db.collection_names().take(8) {
            let _ = db.documents(name);
        }
    }
});
