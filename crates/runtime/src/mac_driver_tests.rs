use super::*;

#[test]
fn reads_retina_mode_from_user_reg() {
    let reg = "WINE REGISTRY Version 2\n\n[Software\\\\Wine\\\\Explorer] 1700000000\n\"RetinaMode\"=\"y\"\n\n[Software\\\\Wine\\\\Mac Driver] 1700000001\n#time=1da\n\"RetinaMode\"=\"n\"\n";
    assert_eq!(retina_mode_in(reg), Some(false));
    let on = reg.replace("\"RetinaMode\"=\"n\"", "\"RetinaMode\"=\"y\"");
    assert_eq!(retina_mode_in(&on), Some(true));
    assert_eq!(
        retina_mode_in("[Software\\\\Wine\\\\Explorer] 1\n\"RetinaMode\"=\"y\"\n"),
        None
    );
    assert_eq!(retina_mode_in(""), None);
}
