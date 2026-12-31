use gpui_kit::TestAppContext;
use irori_core::GameInfo;
use irori_settings_schema::settings::{LibraryBackground, LibraryBackgroundBlur, UiPrefs};
use irori_ui::art::AmbientBlur;
use irori_ui::components::{ambient_blur_for, library_backdrop_url};

#[gpui_kit::test]
fn focus_and_library_backdrop_prefer_editable_background_slot(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let mut game = GameInfo {
        art_background: Some("file:///art/edited-bg.jpg".into()),
        art_wide: Some("file:///art/old-wide.jpg".into()),
        art_cover: Some("file:///art/cover.jpg".into()),
        ..Default::default()
    };
    let prefs = UiPrefs {
        library_background: LibraryBackground::GameArt,
        library_background_strength: 100,
        library_background_blur: LibraryBackgroundBlur::Sharp,
        ..UiPrefs::default()
    };

    // Editing Background (`art_background`) immediately controls `library_backdrop_url`
    // used by Grid, List, and Focus alike (not `backdrop_art()`, which skipped it).
    let url = cx.read(|cx| library_backdrop_url(&prefs, Some(&game), cx));
    assert_eq!(url.as_deref(), Some("file:///art/edited-bg.jpg"));
    assert_eq!(
        ambient_blur_for(prefs.library_background_blur),
        AmbientBlur::Sharp
    );

    // Updating the Background artwork slot updates the resolved URL immediately.
    game.art_background = Some("file:///art/new-custom-bg.png".into());
    let updated = cx.read(|cx| library_backdrop_url(&prefs, Some(&game), cx));
    assert_eq!(updated.as_deref(), Some("file:///art/new-custom-bg.png"));
}
