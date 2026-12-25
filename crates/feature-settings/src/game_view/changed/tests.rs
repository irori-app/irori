use super::*;

#[test]
fn describes_panel_overrides_with_readable_summaries() {
    crate::i18n::register();
    let mut s = GameSettings::default();
    s.lsfg.enabled = true;
    s.lsfg.layer = irori_core::LAYER_MAKO.into();
    s.lsfg.multiplier = 3;
    let lsfg = describe_override("iroriLsfg", &s);
    assert!(lsfg.summary.contains("MAKO"), "{}", lsfg.summary);
    assert!(lsfg.summary.contains("3×"), "{}", lsfg.summary);
    assert_eq!(lsfg.target, Some((GameSection::FrameGen, None)));

    s.vkbasalt.enabled = true;
    s.vkbasalt.cas = 40;
    s.vkbasalt.effects = vec!["clarity.fx".into()];
    let vk = describe_override("iroriVkBasalt", &s);
    assert!(vk.summary.contains("CAS 40%"), "{}", vk.summary);
    assert!(!vk.summary.contains("{count}"), "{}", vk.summary);
    assert!(vk.summary.contains('1'), "{}", vk.summary);
    assert_eq!(vk.target, Some((GameSection::ShadersHdr, None)));

    s.afmf.enabled = true;
    s.afmf.gamescope_compat = true;
    let afmf = describe_override("iroriAfmf", &s);
    assert!(afmf.summary.contains("Gamescope"), "{}", afmf.summary);
    assert_eq!(afmf.target, Some((GameSection::FrameGen, None)));

    s.engine = "retroarch".into();
    let emu = describe_override("iroriEngine", &s);
    assert_eq!(emu.summary.as_ref(), "retroarch");
    assert_eq!(emu.target, None);

    s.engine_options
        .insert("retroarch".into(), serde_json::Map::new());
    let emu_opts = describe_override("iroriEngineOptions", &s);
    assert_eq!(emu_opts.summary, t("settings.game.overridden_one"));
}
