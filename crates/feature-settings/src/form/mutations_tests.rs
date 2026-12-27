use super::prepare_pair_inputs;
use crate::registry::CustomKind;

#[test]
fn split_assignment_applies_only_to_env_vars_not_wrappers() {
    assert_eq!(
        prepare_pair_inputs(CustomKind::EnvVars, "DXVK_HUD=fps", ""),
        ("DXVK_HUD".into(), "fps".into())
    );
    assert_eq!(
        prepare_pair_inputs(CustomKind::Wrappers, "VAR=1 game-performance", ""),
        ("VAR=1 game-performance".into(), String::new())
    );
    assert_eq!(
        prepare_pair_inputs(CustomKind::Wrappers, "env FOO=1 game-performance", ""),
        ("env FOO=1 game-performance".into(), String::new())
    );
    assert_eq!(
        prepare_pair_inputs(CustomKind::Wrappers, "scb --", "%command%"),
        ("scb --".into(), "%command%".into())
    );
    assert_eq!(
        prepare_pair_inputs(CustomKind::GogSaves, "Slot=1", "/saves/slot1"),
        ("Slot=1".into(), "/saves/slot1".into())
    );
}
