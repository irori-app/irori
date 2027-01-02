use crate::{jsonc::strip_jsonc, ts_strip::strip_typescript};

#[test]
fn comments_respect_literals_and_line_numbers() {
    let json = strip_jsonc("[\"//\", /* one\n two */ // done\n]").unwrap();
    assert_eq!(json, "[\"//\" \n \n]");
    let js = strip_typescript("const x = `/*hello*/`; // done\n").unwrap();
    assert!(js.contains("`/*hello*/`"));
    assert!(strip_jsonc("/*").is_err());
    assert!(strip_typescript("/*").is_err());
}
