#![no_main]

use std::path::{Component, Path};

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data)
        && let Some(rel) = irori_core_io::archive_guard::relative_entry_path(Path::new(text))
    {
        assert!(!rel.is_absolute(), "archive_guard returned absolute path");
        assert!(
            rel.components()
                .all(|c| matches!(c, Component::Normal(_))),
            "archive_guard returned non-normal path component"
        );
    }
});
