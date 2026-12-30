//! Flatpak MangoHud environment and filesystem pass-through helpers for
//! sandboxed emulator launches (`flatpak run ... <AppId>`).

/// For `Origin::Flatpak` launches (`flatpak run ... <AppId>`), strip any outer
/// `mangohud` wrapper and inject `--filesystem=<mangohud_dir>:ro`,
/// `--unset-env=<K>`, and `--env=<K>=<V>` immediately after `"run"` and
/// strictly before the Flatpak App ID.
pub(crate) fn apply_hud_to_flatpak_launch(
    command: &mut irori_core::cmd_spec::CommandSpec,
    env: &irori_core::LaunchEnvironment,
) -> Vec<Vec<String>> {
    irori_core_io::flatpak::apply_flatpak_run_env(command, env, false)
}
