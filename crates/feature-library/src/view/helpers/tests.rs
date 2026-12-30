use super::*;
use crate::views::TabKey;
use irori_services::{SmartCategory, UserData};

#[gpui_kit::test]
fn rapid_appearance_choices_and_reset_are_saved_in_order(cx: &mut gpui_kit::TestAppContext) {
    use irori_settings_schema::{LibraryTopSection, settings::CoverHover};
    let _backend = crate::ui_tests::start(cx);
    let (send, read) = std::sync::mpsc::channel();
    let choices = [
        (CoverHover::Outline, LibraryTopSection::Favourites),
        (CoverHover::Lift, LibraryTopSection::Disabled),
        (
            CoverHover::Outline,
            LibraryTopSection::RecentlyPlayedInstalled,
        ),
        (CoverHover::Lift, LibraryTopSection::RecentlyPlayed),
    ];
    cx.update(|cx| {
        for (hover, section) in choices {
            persist_ui(cx, move |ui| ui.cover_hover = hover);
            super::super::look::persist_top_section(cx, section);
            let send = send.clone();
            irori_ui::state::enqueue_blocking(cx, move |b| {
                let app = b.settings.app();
                let _ = send.send((app.ui.cover_hover, app.library_top_section));
            });
        }
    });
    for choice in choices {
        assert_eq!(
            read.recv_timeout(std::time::Duration::from_secs(10))
                .unwrap(),
            choice
        );
    }
}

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
