use super::*;

#[test]
fn backup_filename_sanitizes_name() {
    assert_eq!(
        backup_filename("Cyberpunk 2077"),
        "irori-prefix-Cyberpunk 2077.tar.zst"
    );
    assert_eq!(backup_filename("///"), "irori-prefix-prefix.tar.zst");
}
