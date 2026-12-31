use super::*;

#[test]
fn splits_lines_like_a_shell() {
    fn raw(l: &str) -> Vec<&str> {
        words(l).into_iter().map(|w| w.raw).collect()
    }
    assert_eq!(
        raw(r#"A="x y" B='p q' gamemoderun %command% -n "a b" c\ d"#),
        [
            r#"A="x y""#,
            "B='p q'",
            "gamemoderun",
            COMMAND,
            "-n",
            r#""a b""#,
            r"c\ d"
        ]
    );
    assert_eq!(unquote(r#""x y""#), "x y");
    assert_eq!(unquote(r"c\ d"), "c d");
    assert_eq!(
        assigned("WINEDLLOVERRIDES=dxgi=n,b"),
        Some("WINEDLLOVERRIDES")
    );
    assert_eq!(assigned("-x=1"), None);
    assert_eq!(assigned("%command%"), None);
}
