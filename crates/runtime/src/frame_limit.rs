//! One frame rate limit per launch, through one limiter.
//!
//! The limit is Heroic's `enableDXVKFpsLimit` and `DXVKFpsCap`, whatever
//! limits it: settings imported from Heroic keep their cap. On Linux the
//! limiter is `iroriFpsLimiter`: gamescope (`-r`), MangoHud (`fps_limit`,
//! which Irori can change while the game runs, `crate::mangohud`) or DXVK
//! (`DXVK_CONFIG`'s `maxFrameRate`, plus `DXVK_FRAME_RATE` for older DXVK and
//! `VKD3D_FRAME_RATE` for Direct3D 12; `env::apply_fps_limit`, Direct3D games
//! under Wine and Proton only).
//! With Gamescope, prefer DXVK for Wine and Gamescope for native games.
//! Otherwise prefer MangoHud, including when hidden, then DXVK for Wine.
//! An unavailable explicit choice falls back to automatic. Elsewhere DXVK is the
//! only limiter, as before.
//!
//! [`apply`] returns the settings the rest of the launch reads, with only
//! the chosen limiter's switch on, so one limit never runs through two
//! limiters.

use irori_core::GameSettings;
use irori_core::settings::FpsLimiter;

/// The limiter a launch uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limiter {
    Gamescope,
    MangoHud,
    Dxvk,
}

/// A launch's frame limit: how many frames a second, through what.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameLimit {
    pub limiter: Limiter,
    pub fps: u32,
}

/// What a launch offers the limiters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LimitContext {
    /// Linux, where gamescope and MangoHud exist.
    pub linux: bool,
    /// The game runs in gamescope.
    pub gamescope: bool,
    /// MangoHud is installed (and can be loaded).
    pub mangohud: bool,
    /// MangoHud is already shown by the resolved HUD mode (Irori profile or user config).
    pub mangohud_shown: bool,
    /// The game runs through Wine or Proton, where DXVK can be.
    pub wine: bool,
}

/// A frame limit as entered: a whole number above 0, else none.
pub fn parse_fps(value: &str) -> Option<u32> {
    value.trim().parse::<u32>().ok().filter(|n| *n > 0)
}

/// The limit `settings` ask for in `cx`, and through what.
pub fn resolve(settings: &GameSettings, cx: LimitContext) -> Option<FrameLimit> {
    resolve_with_hud_limit(settings, cx, None)
}

/// A stored zero distinguishes a deliberate Off from a legacy unset cap.
/// Keep legacy values intact for imports and for restoring inherited limits.
pub(crate) fn explicitly_off(settings: &GameSettings) -> bool {
    !settings.enable_dxvk_fps_limit && settings.dxvk_fps_cap.trim() == "0"
}

/// Same as [`resolve`], also honoring an explicit `MangoHudProfile.fps_limit`
/// set in Performance Studio when Heroic's `enable_dxvk_fps_limit` is off.
pub(crate) fn resolve_with_hud_limit(
    settings: &GameSettings,
    cx: LimitContext,
    hud_fps_limit: Option<u32>,
) -> Option<FrameLimit> {
    if explicitly_off(settings) {
        return None;
    }
    let fps = if settings.enable_dxvk_fps_limit {
        parse_fps(&settings.dxvk_fps_cap)?
    } else if let Some(fps) = hud_fps_limit.filter(|&n| n > 0) {
        fps
    } else {
        // Backwards-compatible fallback for Heroic/legacy configs that only
        // stored a gamescope limiter without the unified switch.
        if cx.linux
            && cx.gamescope
            && settings.gamescope.enable_limiter
            && let Some(fps) = parse_fps(&settings.gamescope.fps_limiter)
        {
            return Some(FrameLimit {
                limiter: Limiter::Gamescope,
                fps,
            });
        }
        return None;
    };
    let limiter = select_limiter(settings.fps_limiter, cx)?;
    Some(FrameLimit { limiter, fps })
}

/// Shared by launch preparation and the settings preview. The form can only
/// predict a backend when given a concrete game's launch context.
pub fn select_limiter(requested: FpsLimiter, cx: LimitContext) -> Option<Limiter> {
    let limiter = if !cx.linux {
        Limiter::Dxvk
    } else {
        let can = |limiter: Limiter| match limiter {
            Limiter::Gamescope => cx.gamescope,
            // Inside Gamescope (`--mangoapp`), Irori forces `MANGOHUD=0` so
            // `libMangoHud.so` is not loaded into the game process and
            // `MANGOHUD_CONFIGFILE`'s `fps_limit` cannot cap the game's FPS.
            Limiter::MangoHud => cx.mangohud && !cx.gamescope,
            Limiter::Dxvk => cx.wine,
        };
        let chosen = match requested {
            FpsLimiter::Auto => None,
            FpsLimiter::Gamescope => Some(Limiter::Gamescope),
            FpsLimiter::MangoHud => Some(Limiter::MangoHud),
            FpsLimiter::Dxvk => Some(Limiter::Dxvk),
        };
        match chosen.filter(|l| can(*l)) {
            Some(limiter) => limiter,
            // Inside Gamescope (`--mangoapp` + `MANGOHUD=0`), prefer DXVK/VKD3D
            // for Wine/Proton games so the game's render loop is actually capped
            // even with VSync off / Mailbox (gamescope `-r` alone only sets the
            // nested refresh rate). For native Linux games, use Gamescope.
            None if cx.gamescope && cx.wine => Limiter::Dxvk,
            None if cx.gamescope => Limiter::Gamescope,
            // Outside Gamescope, prefer MangoHud so FPS limits change live.
            None if cx.mangohud => Limiter::MangoHud,
            None if cx.wine => Limiter::Dxvk,
            None => return None,
        }
    };
    Some(limiter)
}

/// `settings` with only `limit`'s limiter on: DXVK's cap off unless DXVK
/// limits, gamescope's `-r` cap populated strictly when gamescope limits and
/// cleared otherwise (while preserving `fps_limiter_no_focus` for `-o`).
pub fn apply(settings: &GameSettings, limit: Option<FrameLimit>) -> GameSettings {
    let mut out = settings.clone();
    match limit {
        Some(FrameLimit {
            limiter: Limiter::Dxvk,
            fps,
        }) => {
            out.enable_dxvk_fps_limit = true;
            out.dxvk_fps_cap = fps.to_string();
        }
        _ => {
            out.enable_dxvk_fps_limit = false;
        }
    }
    match limit {
        Some(FrameLimit {
            limiter: Limiter::Gamescope,
            fps,
        }) => {
            out.gamescope.enable_limiter = true;
            out.gamescope.fps_limiter = fps.to_string();
        }
        _ => {
            out.gamescope.fps_limiter.clear();
            out.gamescope.enable_limiter = parse_fps(&out.gamescope.fps_limiter_no_focus).is_some();
        }
    }
    out
}

#[cfg(test)]
mod tests;
