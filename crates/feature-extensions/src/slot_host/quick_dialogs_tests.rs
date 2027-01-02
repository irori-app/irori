use super::*;

#[test]
fn quick_dialog_gate_enforces_single_open_and_cancels_on_disable() {
    let mut gate = QuickDialogGate::default();
    let tok = gate.acquire("community.a").unwrap();
    assert!(gate.acquire("community.a").is_err());
    gate.cancel_for_extension("community.a");
    assert!(tok.is_cancelled());
    assert!(!gate.is_open("community.a"));
}

#[test]
fn notify_limiter_enforces_burst_and_unfocused_system_rate() {
    let mut lim = NotifyLimiter::default();
    let t0 = Instant::now();
    for _ in 0..5 {
        assert!(lim.check_in_app("community.a", t0));
    }
    assert!(!lim.check_in_app("community.a", t0));
    assert!(lim.check_in_app("community.a", t0 + Duration::from_secs(2)));
    assert!(!lim.check_system("community.a", true, t0));
    assert!(lim.check_system("community.a", false, t0));
    assert!(!lim.check_system("community.a", false, t0 + Duration::from_secs(10)));
    assert!(lim.check_system("community.a", false, t0 + Duration::from_secs(31)));
}

#[test]
fn copy_and_choose_validation_enforces_gesture_and_caps() {
    assert!(validate_copy_request("hi", None, false).is_err());
    assert!(validate_copy_request("hi", Some("ok"), true).is_ok());
    assert!(validate_copy_request("hi\u{202E}bad", None, true).is_err());
    let too_many: Vec<_> = (0..51)
        .map(|i| ChooseOption {
            id: format!("id-{i}"),
            label: format!("Opt {i}"),
            detail: None,
        })
        .collect();
    assert!(validate_choose_options(too_many).is_err());
}
