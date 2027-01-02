//! Keeps the tests' backend away from the user's own files.

use std::sync::Once;

use irori_core::Paths;

/// Keep every file the backend writes in a private temporary directory.
pub(crate) fn isolate_paths() {
    static ONCE: Once = Once::new();
    let root = std::env::temp_dir().join(format!("irori-services-mods-{}", std::process::id()));
    ONCE.call_once(|| {
        Paths::init(Paths::under(&root));
    });
    assert!(
        Paths::get().config.starts_with(&root),
        "a test used Irori's folders before isolate_paths(); call it first there"
    );
}
