use super::*;

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn e(name: &str, enabled: bool) -> ModEntry {
    ModEntry {
        name: name.into(),
        enabled,
    }
}

#[test]
fn arranges_saved_order_first() {
    let available = names(&["a", "b", "c"]);
    assert_eq!(
        arrange_mods(&available, &[]),
        vec![e("a", true), e("b", true), e("c", true)]
    );
    assert_eq!(
        arrange_mods(&available, &names(&["c", "gone", "a"])),
        vec![e("c", true), e("a", true), e("b", false)]
    );
    // Only missing mods selected: everything loads.
    assert_eq!(
        arrange_mods(&available, &names(&["gone"])),
        vec![e("a", true), e("b", true), e("c", true)]
    );
}

#[test]
fn config_keeps_load_order() {
    let list = vec![e("c", true), e("a", false), e("b", true)];
    assert_eq!(
        mods_config(true, &list),
        CyberpunkConfig {
            mods_enabled: true,
            mods_to_load: names(&["c", "b"]),
        }
    );
}

#[test]
fn one_mod_stays_enabled() {
    let list = vec![e("a", true), e("b", false)];
    assert!(!can_disable(&list, 0));
    assert!(!can_disable(&list, 1));
    let list = vec![e("a", true), e("b", true)];
    assert!(can_disable(&list, 1));
}

#[test]
fn moves() {
    let mut list = vec![e("a", true), e("b", true), e("c", true)];
    assert!(!move_entry(&mut list, 0, true));
    assert!(move_entry(&mut list, 0, false));
    assert_eq!(list[1].name, "a");
    assert!(move_entry(&mut list, 2, true));
    assert_eq!(
        list.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
        ["b", "c", "a"]
    );
    assert!(!move_entry(&mut list, 2, false));
    assert!(!move_entry(&mut list, 7, true));
}

#[test]
fn reads_saved_config() {
    let json = serde_json::json!({ "installed": [
        { "appName": "1", "platform": "windows" },
        { "appName": CYBERPUNK_ID, "cyberpunk": { "modsEnabled": true, "modsToLoad": ["x"] } }
    ]});
    assert_eq!(
        config_from_installed(&json, CYBERPUNK_ID),
        Some(CyberpunkConfig {
            mods_enabled: true,
            mods_to_load: names(&["x"]),
        })
    );
    assert_eq!(config_from_installed(&json, "1"), None);
    assert_eq!(config_from_installed(&serde_json::json!({}), "1"), None);
}
