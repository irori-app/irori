use super::*;

#[test]
fn firewall_mode_help_keys_match_modes() {
    assert_eq!(
        firewall_mode_help_key(FirewallMode::Persistent),
        "settings.windows_sandbox.firewall_mode.persistent_help"
    );
    assert_eq!(
        firewall_mode_help_key(FirewallMode::Temporary),
        "settings.windows_sandbox.firewall_mode.temporary_help"
    );
}
