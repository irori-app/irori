//! Settings registry facade. Integration tests exercise the catalog against
//! the live settings layout and stored values.
pub use irori_settings_registry::*;

#[cfg(test)]
mod tests;
