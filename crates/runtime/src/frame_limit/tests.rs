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
fn changing_global_cap_keeps_explicit_game_limit_until_reset() {
    let ctx = LimitContext {
        mangohud: true,
        ..LINUX
    };
    let original = limited("60", FpsLimiter::MangoHud);
    let local = limited("90", FpsLimiter::MangoHud);
    let mut overrides =
        irori_settings_schema::settings::GameSettingsOverrides::diff(&original, &local);
    let mut updated = limited("120", FpsLimiter::MangoHud);
    assert_eq!(resolve(&original, ctx).unwrap().fps, 60);
    assert_eq!(resolve(&overrides.apply(&updated), ctx).unwrap().fps, 90);
    overrides.reset("DXVKFpsCap");
    for shown in [true, false] {
        updated.show_mangohud = shown;
        let inherited = overrides.apply(&updated);
        let limit = resolve(
            &inherited,
            LimitContext {
                mangohud_shown: shown,
                ..ctx
            },
        );
        assert_eq!(limit.unwrap().fps, 120);
        assert_eq!(apply(&inherited, limit).show_mangohud, shown);
        assert_eq!(apply(&inherited, None).show_mangohud, shown);
    }
}

#[test]
fn explicit_off_blocks_legacy_hud_and_gamescope_caps() {
    let mut settings = GameSettings::default();
    settings.gamescope.enable_limiter = true;
    settings.gamescope.fps_limiter = "45".into();
    settings.gamescope.fps_limiter_no_focus = "20".into();
    let ctx = LimitContext {
        gamescope: true,
        mangohud: true,
        ..LINUX
    };
    assert!(resolve_with_hud_limit(&settings, ctx, Some(90)).is_some());
    settings.dxvk_fps_cap = "0".into();
    assert_eq!(resolve_with_hud_limit(&settings, ctx, Some(90)), None);
    assert_eq!(resolve(&settings, ctx), None);
    let out = apply(&settings, None);
    assert_eq!(out.gamescope.fps_limiter_no_focus, "20");
    assert!(out.gamescope.fps_limiter.is_empty());
}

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
