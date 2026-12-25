use super::*;
use irori_core::Runner;

#[test]
fn each_copy_keeps_its_time_and_the_total_adds_them() {
    let ids = [
        GameId::new(Runner::Steam, "1"),
        GameId::new(Runner::Gog, "2"),
        GameId::new(Runner::Legendary, "3"),
    ];
    let (each, total) = minutes(&ids, |id| match id.runner {
        Runner::Steam => 600,
        Runner::Gog => 45,
        _ => 0,
    });
    assert_eq!(each, [600, 45, 0]);
    assert_eq!(total, 645);
}
