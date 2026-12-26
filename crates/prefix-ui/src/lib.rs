//! Shared Wine and Proton component catalog and profile editor.
//! The host provides the settings language catalog and the chosen game.
pub mod prefix_profiles;
pub mod winetricks;

#[derive(Clone)]
pub enum ProfileTarget {
    Defaults,
    Game(irori_core::GameId),
}
