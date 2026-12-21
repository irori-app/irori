//! [`Backend`] entry point for probing connected displays.

use std::sync::Arc;

pub use irori_platform::displays::*;

use crate::Backend;

impl Backend {
    /// The displays, read once and kept until `refresh` asks again (a
    /// display plugged in, a mode changed).
    pub async fn displays(&self, refresh: bool) -> Arc<DisplayReport> {
        cached_displays(refresh).await
    }
}
