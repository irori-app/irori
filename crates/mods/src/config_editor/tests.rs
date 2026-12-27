#[test]
fn invalid_toml_never_replaces_valid_config_or_creates_a_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Style.toml");
    let original = "[Interface]\nHeight = 36\n";
    std::fs::write(&path, original).unwrap();
    for bad in [
        "[Interface]\nHeight = \"",
        "Height = 36\nHeight = 47",
        "bad = [1,",
    ] {
        assert!(save_config_raw(&path, bad).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        assert!(!backup_path(&path).exists());
    }
    let good = "[Interface]\nHeight = 47\n";
    save_config_raw(&path, good).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), good);
    assert_eq!(
        std::fs::read_to_string(backup_path(&path)).unwrap(),
        original
    );
    save_config_key(&path, "Interface", "Height", &ConfigValue::Integer(50)).unwrap();
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("Height = 50")
    );
    reset_config_file(&path).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
}
use super::*;

#[test]
fn ini_edit_preserves_comments_and_supports_per_key_and_full_reset() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("BepInEx.cfg");
    let original = "[General]\n# Enable debug overlay\nShowOverlay = false\nMaxFps = 60\n";
    std::fs::write(&path, original).unwrap();

    let doc = read_config(&path, "BepInEx.cfg".into()).unwrap();
    assert_eq!(doc.sections.len(), 1);
    assert_eq!(doc.sections[0].entries.len(), 2);
    assert_eq!(doc.sections[0].entries[0].value, ConfigValue::Bool(false));
    assert_eq!(
        doc.sections[0].entries[0].comment.as_deref(),
        Some("Enable debug overlay")
    );

    save_config_key(&path, "General", "ShowOverlay", &ConfigValue::Bool(true)).unwrap();
    save_config_key(&path, "General", "MaxFps", &ConfigValue::Integer(144)).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("# Enable debug overlay"));
    assert!(text.contains("ShowOverlay = true"));
    assert!(text.contains("MaxFps = 144"));

    assert!(reset_config_key(&path, "General", "ShowOverlay").unwrap());
    let after_key_reset = std::fs::read_to_string(&path).unwrap();
    assert!(after_key_reset.contains("ShowOverlay = false"));
    assert!(after_key_reset.contains("MaxFps = 144"));

    assert!(reset_config_file(&path).unwrap());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
}

#[test]
fn compares_keys_by_section_and_preserves_bepinex_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.cfg");
    let raw = "[One]\n## Keep this\n# Setting type: Boolean\n# Default value: true\nEnabled = false\n[Two]\nEnabled = false\n";
    std::fs::write(&path, raw).unwrap();
    let doc = read_config(&path, String::new()).unwrap();
    assert!(doc.sections[0].entries[0].modified());
    assert!(!doc.sections[1].entries[0].modified());
    save_config_key(&path, "Two", "Enabled", &ConfigValue::Bool(true)).unwrap();
    let doc = read_config(&path, String::new()).unwrap();
    assert!(!doc.sections[0].entries[0].modified());
    assert!(doc.sections[1].entries[0].modified());
    assert!(reset_config_key(&path, "Two", "Enabled").unwrap());
    assert_eq!(std::fs::read_to_string(path).unwrap(), raw);
}

#[test]
fn json_config_round_trip_works() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, r#"{"audio":{"volume":0.8},"enabled":true}"#).unwrap();

    let doc = read_config(&path, "settings.json".into()).unwrap();
    assert_eq!(doc.sections.len(), 2);
    save_config_key(&path, "audio", "volume", &ConfigValue::Float(0.5)).unwrap();
    let doc2 = read_config(&path, "settings.json".into()).unwrap();
    let audio = doc2.sections.iter().find(|s| s.name == "audio").unwrap();
    assert_eq!(audio.entries[0].value, ConfigValue::Float(0.5));
}

#[test]
fn cfg_splits_inline_comments_promotes_banners_and_preserves_comments_on_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dbh_layer.cfg");
    let original = "\
# dbh_layer.cfg - settings for DBH DLSS.
# ----------------

# -------- Target --------
target_exe=DetroitBecomeHuman.exe   # Executable the mod is active in.

# -------- DLSS Super Resolution --------
dlss=1   # Start state of DLSS upscaling: 1 = on, 0 = off.
auto_dlaa_min=0.83   # Thresholds for DLAA.
# Manual model presets, used only when dlss_preset=manual.
dlss_preset_dlaa=auto   # DLSS model preset for the DLAA mode.
tint_color=#FF00AA
homepage=https://example.com/mod
";
    std::fs::write(&path, original).unwrap();

    let doc = read_config(&path, "dbh_layer.cfg".into()).unwrap();
    assert_eq!(doc.sections.len(), 2);
    assert_eq!(doc.sections[0].name, "Target");
    assert_eq!(doc.sections[0].entries.len(), 1);
    assert_eq!(
        doc.sections[0].entries[0].value,
        ConfigValue::Text("DetroitBecomeHuman.exe".into())
    );
    assert_eq!(
        doc.sections[0].entries[0].comment.as_deref(),
        Some("Executable the mod is active in.")
    );

    let dlss_sec = &doc.sections[1];
    assert_eq!(dlss_sec.name, "DLSS Super Resolution");
    assert_eq!(dlss_sec.entries[0].label, "DLSS");
    assert_eq!(dlss_sec.entries[0].value, ConfigValue::Integer(1));
    assert_eq!(
        dlss_sec.entries[0].comment.as_deref(),
        Some("Start state of DLSS upscaling: 1 = on, 0 = off.")
    );
    assert_eq!(dlss_sec.entries[1].label, "Auto DLAA min");
    assert_eq!(dlss_sec.entries[1].value, ConfigValue::Float(0.83));
    assert_eq!(dlss_sec.entries[2].label, "DLSS preset DLAA");
    assert_eq!(
        dlss_sec.entries[2].comment.as_deref(),
        Some(
            "Manual model presets, used only when dlss_preset=manual. DLSS model preset for the DLAA mode."
        )
    );
    // Hex colors and URLs without leading whitespace before # or // stay intact.
    assert_eq!(
        dlss_sec.entries[3].value,
        ConfigValue::Text("#FF00AA".into())
    );
    assert_eq!(
        dlss_sec.entries[4].value,
        ConfigValue::Text("https://example.com/mod".into())
    );

    save_config_key(
        &path,
        "DLSS Super Resolution",
        "dlss",
        &ConfigValue::Integer(0),
    )
    .unwrap();
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(after.contains("dlss=0   # Start state of DLSS upscaling: 1 = on, 0 = off."));
    assert!(!after.contains("[DLSS Super Resolution]"));

    assert!(reset_config_key(&path, "DLSS Super Resolution", "dlss").unwrap());
    let after_reset = std::fs::read_to_string(&path).unwrap();
    assert!(after_reset.contains("dlss=1   # Start state of DLSS upscaling: 1 = on, 0 = off."));
}

#[test]
fn humanize_key_preserves_technical_acronyms() {
    assert_eq!(humanize_key("dlss"), "DLSS");
    assert_eq!(humanize_key("auto_dlaa_min"), "Auto DLAA min");
    assert_eq!(humanize_key("taa_skip"), "TAA skip");
    assert_eq!(humanize_key("dof_off"), "DOF off");
    assert_eq!(humanize_key("bEnableShadows"), "Enable shadows");
    assert_eq!(humanize_key("MaxFps"), "Max FPS");
}
