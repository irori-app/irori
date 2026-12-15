//! One frame rate limit per launch, through one limiter.
//!
//! The limit is Heroic's `enableDXVKFpsLimit` and `DXVKFpsCap`, whatever
//! limits it: settings imported from Heroic keep their cap. On Linux the
//! limiter is `iroriFpsLimiter`: gamescope (`-r`), MangoHud (`fps_limit`,
//! which Irori can change while the game runs, `crate::mangohud`) or DXVK
//! (`DXVK_CONFIG`'s `maxFrameRate`, plus `DXVK_FRAME_RATE` for older DXVK and
//! `VKD3D_FRAME_RATE` for Direct3D 12; `env::apply_fps_limit`, Direct3D games
//! under Wine and Proton only).
//! Automatic picks gamescope when the game runs in it, else MangoHud when
//! it shows, else DXVK for a Windows game, else MangoHud loaded hidden (the
//! only limiter a native game has). A limiter chosen that can't apply to
//! this launch falls back to the automatic choice. Elsewhere DXVK is the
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

/// Same as [`resolve`], also honoring an explicit `MangoHudProfile.fps_limit`
/// set in Performance Studio when Heroic's `enable_dxvk_fps_limit` is off.
pub(crate) fn resolve_with_hud_limit(
    settings: &GameSettings,
    cx: LimitContext,
    hud_fps_limit: Option<u32>,
) -> Option<FrameLimit> {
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
        let chosen = match settings.fps_limiter {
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
    Some(FrameLimit { limiter, fps })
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
mod tests {
    use super::*;

    fn limited(fps: &str, limiter: FpsLimiter) -> GameSettings {
        GameSettings {
            enable_dxvk_fps_limit: true,
            dxvk_fps_cap: fps.into(),
            fps_limiter: limiter,
            ..Default::default()
        }
    }

    const LINUX: LimitContext = LimitContext {
        linux: true,
        gamescope: false,
        mangohud: false,
        mangohud_shown: false,
        wine: false,
    };

    #[test]
    fn automatic_prefers_live_mangohud_then_gamescope_then_dxvk() {
        let auto = limited("60", FpsLimiter::Auto);
        let at = |cx| resolve(&auto, cx).map(|l| l.limiter);
        let all = LimitContext {
            gamescope: true,
            mangohud: true,
            wine: true,
            ..LINUX
        };
        // Inside Gamescope (`--mangoapp` with `MANGOHUD=0`), Wine/Proton games
        // use DXVK/VKD3D to cap the render loop even in Mailbox/VSync-off mode,
        // while native Linux games use Gamescope's compositor limiter.
        assert_eq!(at(all), Some(Limiter::Dxvk));
        let native_gs = LimitContext { wine: false, ..all };
        assert_eq!(at(native_gs), Some(Limiter::Gamescope));
        // Outside Gamescope, live MangoHud takes precedence, then DXVK.
        let no_gs = LimitContext {
            gamescope: false,
            ..all
        };
        assert_eq!(at(no_gs), Some(Limiter::MangoHud));
        let wine_only = LimitContext {
            gamescope: false,
            mangohud: false,
            ..all
        };
        assert_eq!(at(wine_only), Some(Limiter::Dxvk));
        // A native game with MangoHud uses MangoHud.
        let native = LimitContext {
            mangohud: true,
            ..LINUX
        };
        assert_eq!(at(native), Some(Limiter::MangoHud));
        assert_eq!(at(LINUX), None, "nothing to limit with");
        assert_eq!(resolve(&auto, all).map(|l| l.fps), Some(60));
        // Explicit HUD profile FPS limit applies even when Heroic's DXVK cap toggle is off.
        let hud_only = GameSettings {
            enable_dxvk_fps_limit: false,
            ..Default::default()
        };
        assert_eq!(
            resolve_with_hud_limit(&hud_only, all, Some(90)),
            Some(FrameLimit {
                limiter: Limiter::Dxvk,
                fps: 90,
            })
        );
        assert_eq!(
            resolve_with_hud_limit(&hud_only, native_gs, Some(90)),
            Some(FrameLimit {
                limiter: Limiter::Gamescope,
                fps: 90,
            })
        );
        assert_eq!(
            resolve_with_hud_limit(&hud_only, no_gs, Some(90)),
            Some(FrameLimit {
                limiter: Limiter::MangoHud,
                fps: 90,
            })
        );
    }

    #[test]
    fn a_chosen_limiter_applies_when_it_can() {
        let cx = LimitContext {
            gamescope: true,
            mangohud: true,
            wine: true,
            ..LINUX
        };
        let no_gs = LimitContext {
            gamescope: false,
            ..cx
        };
        let at = |limiter, cx| resolve(&limited("90", limiter), cx).map(|l| l.limiter);
        assert_eq!(at(FpsLimiter::Dxvk, cx), Some(Limiter::Dxvk));
        // Under Gamescope (`--mangoapp` + `MANGOHUD=0`), MangoHud falls back to
        // DXVK for Proton/Wine games and Gamescope for native Linux games.
        assert_eq!(at(FpsLimiter::MangoHud, cx), Some(Limiter::Dxvk));
        assert_eq!(at(FpsLimiter::MangoHud, no_gs), Some(Limiter::MangoHud));
        let native = LimitContext {
            wine: false,
            ..no_gs
        };
        assert_eq!(
            at(FpsLimiter::Dxvk, native),
            Some(Limiter::MangoHud),
            "no DXVK for a native game outside Gamescope: automatic prefers live MangoHud"
        );
        let native_gs = LimitContext { wine: false, ..cx };
        assert_eq!(
            at(FpsLimiter::Dxvk, native_gs),
            Some(Limiter::Gamescope),
            "under Gamescope, falls back to Gamescope `-r`"
        );
        // Off, unreadable or 0: no limit at all.
        let mut off = limited("90", FpsLimiter::MangoHud);
        off.enable_dxvk_fps_limit = false;
        assert_eq!(resolve(&off, cx), None);
        assert_eq!(resolve(&limited("sixty", FpsLimiter::Auto), cx), None);
        assert_eq!(resolve(&limited("0", FpsLimiter::Auto), cx), None);
        // Away from Linux DXVK is the only limiter.
        let mac = LimitContext::default();
        assert_eq!(at(FpsLimiter::MangoHud, mac), Some(Limiter::Dxvk));
    }

    #[test]
    fn only_the_chosen_limiter_is_switched_on() {
        let gs = limited("72", FpsLimiter::Auto);
        let dxvk = apply(
            &gs,
            Some(FrameLimit {
                limiter: Limiter::Dxvk,
                fps: 72,
            }),
        );
        assert!(dxvk.enable_dxvk_fps_limit);
        let mango = apply(
            &gs,
            Some(FrameLimit {
                limiter: Limiter::MangoHud,
                fps: 72,
            }),
        );
        assert!(!mango.enable_dxvk_fps_limit, "DXVK doesn't limit too");
        assert!(!mango.gamescope.enable_limiter);
        let scope = apply(
            &gs,
            Some(FrameLimit {
                limiter: Limiter::Gamescope,
                fps: 72,
            }),
        );
        assert!(scope.gamescope.enable_limiter && !scope.enable_dxvk_fps_limit);
        assert_eq!(scope.gamescope.fps_limiter, "72");
        // Unified cap takes precedence over stale gamescope.fps_limiter,
        // while keeping fps_limiter_no_focus intact.
        let mut own = gs.clone();
        own.gamescope.enable_limiter = true;
        own.gamescope.fps_limiter = "45".into();
        own.gamescope.fps_limiter_no_focus = "15".into();
        let unified = apply(
            &own,
            Some(FrameLimit {
                limiter: Limiter::Gamescope,
                fps: 72,
            }),
        );
        assert_eq!(unified.gamescope.fps_limiter, "72");
        assert_eq!(unified.gamescope.fps_limiter_no_focus, "15");
        // When MangoHud limits, stale gamescope `-r` is cleared so two
        // limiters never run together, while `-o` (no-focus) is preserved.
        let mango_clears_scope = apply(
            &own,
            Some(FrameLimit {
                limiter: Limiter::MangoHud,
                fps: 72,
            }),
        );
        assert!(mango_clears_scope.gamescope.fps_limiter.is_empty());
        assert!(mango_clears_scope.gamescope.enable_limiter);
        assert_eq!(mango_clears_scope.gamescope.fps_limiter_no_focus, "15");
        // Legacy fallback: Heroic configs with only gamescope limiter still resolve.
        let mut legacy = GameSettings::default();
        legacy.gamescope.enable_limiter = true;
        legacy.gamescope.fps_limiter = "50".into();
        let legacy_cx = LimitContext {
            gamescope: true,
            ..LINUX
        };
        assert_eq!(
            resolve(&legacy, legacy_cx),
            Some(FrameLimit {
                limiter: Limiter::Gamescope,
                fps: 50,
            })
        );
        assert!(!apply(&gs, None).enable_dxvk_fps_limit);
    }
}
