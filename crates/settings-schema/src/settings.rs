//! Settings schema. Field names follow Heroic's JSON keys (including its
//! `enviromentOptions` spelling) so Heroic's `config.json` and `GamesConfig/*.json`
//! deserialize directly during import.
//!
//! Global defaults live in [`AppSettings::game`]. Per-game settings are stored as
//! a sparse override map ([`GameSettingsOverrides`]) layered on top of the
//! defaults, so changing a global default reaches every game that has not
//! overridden that field.

use serde::{Deserialize, Deserializer, Serializer};
use serde_json::Value;

mod achievement_toast;
mod afmf;
mod ambient_media;
mod app;
mod detail_rows;
mod game;
mod lsfg;
mod modes;
mod overrides;
mod port;
mod prefs;
mod steam;
mod ui;
mod ui_types;
mod vkbasalt;
mod web_downloads;

#[cfg(test)]
mod tests;

pub use achievement_toast::*;
pub use afmf::*;
pub use ambient_media::*;
pub use app::*;
pub use detail_rows::*;
pub use game::*;
pub use lsfg::*;
pub use modes::*;
pub use overrides::*;
pub use port::*;
pub use prefs::*;
pub use steam::*;
pub use ui::*;
pub use ui_types::*;
pub use vkbasalt::*;
pub use web_downloads::*;

fn ser_false_or_string<S: Serializer>(v: &Option<String>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(name) => s.serialize_str(name),
        None => s.serialize_bool(false),
    }
}

fn de_false_or_string<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(s) if !s.is_empty() => Some(s),
        _ => None,
    })
}
