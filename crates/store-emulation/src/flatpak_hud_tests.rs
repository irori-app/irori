use super::*;
use irori_core::LaunchEnvironment;
use irori_core::process::CommandSpec;

#[test]
fn flatpak_launch_injects_hud_flags_before_app_id_and_strips_outer_mangohud() {
    let mut env = LaunchEnvironment::default();
    env.env.insert("MANGOHUD".into(), "1".into());
    env.env.insert(
        "MANGOHUD_CONFIGFILE".into(),
        "/home/u/.local/state/irori/mangohud/emulation-snes.conf".into(),
    );
    env.env.insert(
        "MANGOHUD_PRESETSFILE".into(),
        "/home/u/.local/share/irori/mangohud/global_presets.conf".into(),
    );
    env.env_remove.push("MANGOHUD_CONFIG".into());
    env.env_remove.push("DISABLE_MANGOHUD".into());
    env.wrappers = vec![
        vec!["/usr/bin/mangohud".into(), "--dlsym".into()],
        vec!["/usr/bin/gamemoderun".into()],
    ];

    let mut spec = CommandSpec::new("flatpak").args([
        "run",
        "--filesystem=/roms",
        "org.libretro.RetroArch",
        "--fullscreen",
        "/roms/game.sfc",
    ]);

    let wrappers = apply_hud_to_flatpak_launch(&mut spec, &env);
    assert_eq!(wrappers, vec![vec!["/usr/bin/gamemoderun"]]);

    let wrapped = spec.wrapped(&wrappers);
    assert_eq!(wrapped.program, PathBuf::from("/usr/bin/gamemoderun"));

    let args: Vec<String> = wrapped
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let run_idx = args.iter().position(|a| a == "run").unwrap();
    let app_idx = args
        .iter()
        .position(|a| a == "org.libretro.RetroArch")
        .unwrap();
    let state_fs_idx = args
        .iter()
        .position(|a| a == "--filesystem=/home/u/.local/state/irori/mangohud:ro")
        .unwrap();
    let data_fs_idx = args
        .iter()
        .position(|a| a == "--filesystem=/home/u/.local/share/irori/mangohud:ro")
        .unwrap();
    let env_idx = args.iter().position(|a| a == "--env=MANGOHUD=1").unwrap();
    let cfg_idx = args
        .iter()
        .position(|a| {
            a == "--env=MANGOHUD_CONFIGFILE=/home/u/.local/state/irori/mangohud/emulation-snes.conf"
        })
        .unwrap();
    let presets_idx = args
        .iter()
        .position(|a| {
            a == "--env=MANGOHUD_PRESETSFILE=/home/u/.local/share/irori/mangohud/global_presets.conf"
        })
        .unwrap();
    let unset_idx = args
        .iter()
        .position(|a| a == "--unset-env=DISABLE_MANGOHUD")
        .unwrap();

    assert!(run_idx < state_fs_idx && state_fs_idx < app_idx);
    assert!(run_idx < data_fs_idx && data_fs_idx < app_idx);
    assert!(run_idx < env_idx && env_idx < app_idx);
    assert!(run_idx < cfg_idx && cfg_idx < app_idx);
    assert!(run_idx < presets_idx && presets_idx < app_idx);
    assert!(run_idx < unset_idx && unset_idx < app_idx);
}

#[test]
fn flatpak_launch_mounts_user_mangohud_config_when_no_configfile_set() {
    let mut env = LaunchEnvironment::default();
    env.env.insert("MANGOHUD".into(), "1".into());
    env.env_remove.push("DISABLE_MANGOHUD".into());
    env.wrappers = vec![vec!["/usr/bin/mangohud".into(), "--dlsym".into()]];

    let mut spec = CommandSpec::new("flatpak").args(["run", "org.libretro.RetroArch"]);
    let remaining = apply_hud_to_flatpak_launch(&mut spec, &env);
    assert!(remaining.is_empty());

    let args: Vec<String> = spec
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let run_idx = args.iter().position(|a| a == "run").unwrap();
    let app_idx = args
        .iter()
        .position(|a| a == "org.libretro.RetroArch")
        .unwrap();
    let fs_idx = args
        .iter()
        .position(|a| a == "--filesystem=xdg-config/MangoHud:ro")
        .unwrap();
    let env_idx = args.iter().position(|a| a == "--env=MANGOHUD=1").unwrap();
    assert!(run_idx < fs_idx && fs_idx < app_idx);
    assert!(run_idx < env_idx && env_idx < app_idx);
    assert!(!args.iter().any(|a| a.contains("MANGOHUD_CONFIGFILE")));
}

#[test]
fn classifies_rom_cover_slots_by_aspect_ratio() {
    assert_eq!(cover_slot_for_dimensions(600, 900), CoverSlot::Cover);
    assert_eq!(cover_slot_for_dimensions(840, 1000), CoverSlot::Cover);
    assert_eq!(cover_slot_for_dimensions(1000, 1000), CoverSlot::Square);
    assert_eq!(cover_slot_for_dimensions(1200, 1000), CoverSlot::Square);
    assert_eq!(cover_slot_for_dimensions(1330, 1000), CoverSlot::Wide);
    assert_eq!(cover_slot_for_dimensions(2100, 1500), CoverSlot::Wide);
    assert_eq!(cover_slot_for_dimensions(100, 0), CoverSlot::Cover);
}
