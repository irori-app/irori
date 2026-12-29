use super::*;
use crate::views::TabKey;
use irori_services::{SmartCategory, UserData};

#[test]
fn search_placeholder_follows_active_tab_and_compacts_in_focus() {
    crate::i18n::register();
    let mut user = UserData::default();
    let mut cat = SmartCategory::default();
    cat.name = "Souls-like".into();
    user.smart_categories.insert("souls".into(), cat);

    assert_eq!(
        search_placeholder_for(Some(&TabKey::All), false, &user).as_ref(),
        "Search library…"
    );
    assert_eq!(
        search_placeholder_for(Some(&TabKey::Installed), false, &user).as_ref(),
        "Search Installed…"
    );
    assert_eq!(
        search_placeholder_for(Some(&TabKey::Collection("souls".into())), false, &user).as_ref(),
        "Search Souls-like…"
    );
    assert_eq!(
        search_placeholder_for(Some(&TabKey::Installed), true, &user).as_ref(),
        "Search…"
    );
}
