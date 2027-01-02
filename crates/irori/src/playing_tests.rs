use super::*;

#[test]
fn opens_the_log_once_per_start() {
    let game = GameId::new(irori_core::Runner::Gog, "a");
    assert_eq!(log_to_open(true, Some(&game), None), Some(game.clone()));
    assert_eq!(log_to_open(true, Some(&game), Some(&game)), None);
    assert_eq!(log_to_open(false, Some(&game), None), None);
    assert_eq!(log_to_open(true, None, Some(&game)), None);
}

#[test]
fn only_real_sessions_are_noted() {
    assert!(noted(60));
    assert!(noted(3 * 3600));
    assert!(!noted(59));
}
