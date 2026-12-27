use super::*;

#[test]
fn checks_the_program_and_its_delay() {
    assert_eq!(validate(" ", ""), Err("settings.programs.error.path"));
    assert_eq!(validate("/bin/x", ""), Ok(0));
    assert_eq!(validate("/bin/x", " 15 "), Ok(15));
    assert_eq!(
        validate("/bin/x", "-1"),
        Err("settings.programs.error.delay")
    );
    assert_eq!(
        validate("/bin/x", "601"),
        Err("settings.programs.error.delay")
    );
    assert_eq!(
        validate("/bin/x", "soon"),
        Err("settings.programs.error.delay")
    );
}
