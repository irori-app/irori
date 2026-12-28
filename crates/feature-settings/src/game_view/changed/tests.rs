use super::*;

#[test]
fn describes_panel_overrides_with_readable_summaries() {
    crate::i18n::register();
    let mut s = GameSettings::default();
    s.lsfg.enabled = true;
    s.lsfg.layer = irori_settings_schema::LAYER_MAKO.into();
    s.lsfg.multiplier = 3;
    let lsfg = describe_override("iroriLsfg", &s, None);
    assert!(lsfg.summary.contains("MAKO"), "{}", lsfg.summary);
    assert!(lsfg.summary.contains("3×"), "{}", lsfg.summary);
    assert_eq!(lsfg.target, Some(GameSection::FrameGen));

    s.vkbasalt.enabled = true;
    s.vkbasalt.cas = 40;
    s.vkbasalt.effects = vec!["clarity.fx".into()];
    let vk = describe_override("iroriVkBasalt", &s, None);
    assert!(vk.summary.contains("CAS 40%"), "{}", vk.summary);
    assert!(!vk.summary.contains("{count}"), "{}", vk.summary);
    assert!(vk.summary.contains('1'), "{}", vk.summary);
    assert_eq!(vk.target, Some(GameSection::ShadersHdr));

    s.afmf.enabled = true;
    s.afmf.gamescope_compat = true;
    let afmf = describe_override("iroriAfmf", &s, None);
    assert!(afmf.summary.contains("Gamescope"), "{}", afmf.summary);
    assert_eq!(afmf.target, Some(GameSection::FrameGen));

    s.engine = "retroarch".into();
    let emu = describe_override("iroriEngine", &s, None);
    assert_eq!(emu.summary.as_ref(), "retroarch");
    assert_eq!(emu.target, None);

    s.engine_options
        .insert("retroarch".into(), serde_json::Map::new());
    let emu_opts = describe_override("iroriEngineOptions", &s, None);
    assert_eq!(emu_opts.summary, t("settings.game.overridden_one"));

    s.game_hud.mode = GameHudMode::MangoHudUserConfig;
    let hud = describe_override("iroriGameHud", &s, None);
    assert_eq!(hud.summary, t("settings.hud.mode.user_config"));
    assert_eq!(hud.target, Some(GameSection::PerformanceHud));
}

#[test]
fn off_panel_override_shows_active_global_default_hint() {
    crate::i18n::register();
    let mut defaults = GameSettings::default();
    defaults.lsfg.enabled = true;
    defaults.lsfg.layer = irori_settings_schema::LAYER_MAKO.into();
    defaults.lsfg.multiplier = 2;

    let mut game = GameSettings::default();
    game.lsfg.enabled = false;
    let info = describe_override("iroriLsfg", &game, Some(&defaults));
    assert!(info.summary.contains("MAKO"), "{}", info.summary);
    assert!(info.summary.contains("2×"), "{}", info.summary);
    assert!(
        info.summary
            .contains(t("settings.framegen.method.none").as_ref()),
        "{}",
        info.summary
    );

    // Active per-game panel stays concise without redundant Default: Off.
    let mut active_game = GameSettings::default();
    active_game.lsfg.enabled = true;
    active_game.lsfg.layer = irori_settings_schema::LAYER_MAKO.into();
    active_game.lsfg.multiplier = 3;
    let active_info = describe_override("iroriLsfg", &active_game, Some(&GameSettings::default()));
    assert_eq!(active_info.summary, "MAKO · 3×");
}
