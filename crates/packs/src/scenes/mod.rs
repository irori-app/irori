//! Declarative scene documents re-exported from `irori-pack-scenes`, plus
//! manifest-level compilation and diagnostics (`read`).

pub use irori_pack_scenes::scenes::*;
pub use irori_pack_scenes::surfaces::Template;
pub use irori_pack_scenes::v2;

mod read;
#[cfg(test)]
mod tests;

pub use read::{Compiled, check_project, target};
pub(crate) use read::{diagnose, known_field, layout_v2, requirement};
