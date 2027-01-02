use super::*;
use crate::theme::{Background, Rgb, ShelfKind, Theme};
use irori_ui_bigpicture::editor_draft::gradient_for;

#[test]
fn curated_accent_options_include_default_and_twelve_hues() {
    let opts = accent_options();
    assert_eq!(opts.len(), 13);
    assert_eq!(opts[0], None);
    assert!(opts[1..].iter().all(Option::is_some));
}

#[test]
fn overrides_apply_accent_backdrop_and_ordered_shelves() {
    let base = Theme::default();
    let mut shelves = base.shelves.clone();
    assert_eq!(shelves, vec![ShelfKind::Installed]);

    toggle_shelf_in_list(&mut shelves, ShelfKind::Systems);
    toggle_shelf_in_list(&mut shelves, ShelfKind::Favourites);
    assert_eq!(
        shelves,
        vec![
            ShelfKind::Favourites,
            ShelfKind::Installed,
            ShelfKind::Systems,
        ]
    );
    toggle_shelf_in_list(&mut shelves, ShelfKind::Favourites);
    assert!(!shelves.contains(&ShelfKind::Favourites));

    let accent = Some(Rgb([0xff, 0x8a, 0x3d]));
    let applied =
        apply_appearance_overrides(base.clone(), accent, Some("gradient"), Some(&shelves));
    assert_eq!(applied.palette.accent, accent);
    assert!(matches!(applied.background, Background::Gradient { .. }));
    assert_eq!(applied.shelves, shelves);

    let solid = apply_appearance_overrides(base, None, Some("solid"), None);
    assert_eq!(solid.background, Background::Solid);
}

#[test]
fn gradients_follow_the_theme_colours() {
    let mut theme = Theme::default();
    theme.palette.background = Some(Rgb([0xf3, 0xed, 0xe2]));
    let Background::Gradient { from, to, .. } = gradient_for(&theme) else {
        panic!("a gradient");
    };
    assert_eq!(from, Rgb([0xf3, 0xed, 0xe2]));
    assert!(to.hsla().l > 0.5, "light themes get a light gradient");
}

#[test]
fn backdrop_art_rows_hide_on_non_art_and_support_undo_reset() {
    use crate::layout::HomeLayout;
    use crate::theme::gallery;
    use crate::theme::store::ThemeRef;
    use irori_ui_bigpicture::backdrop_fit::BackdropFit;
    use irori_ui_bigpicture::backdrop_style::BackdropBlur;

    let base = gallery::all()[0].theme.clone();
    let mut ed = Editor {
        pane: EditorPane::Settings,
        packs_ix: 0,
        draft: base.clone(),
        base,
        layout: HomeLayout::default(),
        source: ThemeRef::BuiltIn(gallery::DEFAULT_ID.into()),
        cover_shape_override: None,
        accent_override: None,
        auto_accent: false,
        expand_focused_cover: false,
        sound_pack: None,
        backdrop_override: None,
        backdrop_blur: BackdropBlur::Auto,
        backdrop_opacity: None,
        backdrop_fit: BackdropFit::Fill,
        animated_artwork: irori_settings_schema::settings::AnimatedArtworkMode::Off,
        shelves_override: None,
        ix: 0,
        history: Vec::new(),
        undone: Vec::new(),
    };

    let art_rows = ed.rows();
    let bg_ix = art_rows
        .iter()
        .position(|r| *r == EditorRow::Backdrop)
        .expect("Backdrop row");
    assert_eq!(art_rows.get(bg_ix + 1), Some(&EditorRow::BackdropBlur));
    assert_eq!(art_rows.get(bg_ix + 2), Some(&EditorRow::BackdropOpacity));
    assert_eq!(art_rows.get(bg_ix + 3), Some(&EditorRow::BackdropFit));

    // Switching to Solid or Gradient hides the artwork controls.
    ed.record(true, |s| s.backdrop_override = Some("solid".into()));
    assert!(!ed.rows().contains(&EditorRow::BackdropBlur));
    assert!(!ed.rows().contains(&EditorRow::BackdropOpacity));
    assert!(!ed.rows().contains(&EditorRow::BackdropFit));
    ed.record(true, |s| s.backdrop_override = Some("gradient".into()));
    assert!(!ed.rows().contains(&EditorRow::BackdropBlur));
    assert!(!ed.rows().contains(&EditorRow::BackdropOpacity));
    assert!(!ed.rows().contains(&EditorRow::BackdropFit));

    // Returning to Art restores the rows, and undo/redo/reset track them all.
    ed.record(true, |s| s.backdrop_override = Some("art".into()));
    assert!(ed.rows().contains(&EditorRow::BackdropBlur));
    assert!(ed.rows().contains(&EditorRow::BackdropOpacity));

    ed.record(false, |s| {
        s.backdrop_blur = BackdropBlur::Soft;
        s.backdrop_opacity = Some(55);
        s.backdrop_fit = BackdropFit::Whole;
    });
    assert_eq!(ed.backdrop_blur, BackdropBlur::Soft);
    assert_eq!(ed.backdrop_opacity, Some(55));
    assert_eq!(ed.backdrop_fit, BackdropFit::Whole);

    assert!(ed.swap_history(false));
    assert_eq!(ed.backdrop_blur, BackdropBlur::Auto);
    assert_eq!(ed.backdrop_opacity, None);
    assert_eq!(ed.backdrop_fit, BackdropFit::Fill);

    assert!(ed.swap_history(true));
    assert_eq!(ed.backdrop_blur, BackdropBlur::Soft);
    assert_eq!(ed.backdrop_opacity, Some(55));
    assert_eq!(ed.backdrop_fit, BackdropFit::Whole);

    assert!(ed.reset_to_defaults());
    assert_eq!(ed.backdrop_blur, BackdropBlur::Auto);
    assert_eq!(ed.backdrop_opacity, None);
    assert_eq!(ed.backdrop_fit, BackdropFit::Fill);
    assert!(!ed.reset_to_defaults());
}

#[test]
fn look_preset_resets_all_visual_fields_and_tracks_custom_edits() {
    use crate::layout::HomeLayout;
    use crate::theme::looks::LookPreset;
    use crate::theme::store::ThemeRef;
    use crate::theme::{CoverShape, Rgb, gallery};
    use irori_ui_bigpicture::backdrop_fit::BackdropFit;
    use irori_ui_bigpicture::backdrop_style::BackdropBlur;

    let base = gallery::all()[0].theme.clone();
    let mut ed = Editor {
        pane: EditorPane::Settings,
        packs_ix: 0,
        draft: base.clone(),
        base,
        layout: HomeLayout::Wall,
        source: ThemeRef::BuiltIn(gallery::DEFAULT_ID.into()),
        cover_shape_override: Some(CoverShape::Portrait),
        accent_override: Some(Rgb([0xff, 0x00, 0xaa])),
        auto_accent: false,
        expand_focused_cover: true,
        sound_pack: None,
        backdrop_override: Some("solid".into()),
        backdrop_blur: BackdropBlur::Soft,
        backdrop_opacity: Some(40),
        backdrop_fit: BackdropFit::Whole,
        animated_artwork: irori_settings_schema::settings::AnimatedArtworkMode::Off,
        shelves_override: None,
        ix: 0,
        history: Vec::new(),
        undone: Vec::new(),
    };
    ed.record(true, |_| {});
    assert_eq!(ed.matched_look(), None);

    // Selecting Showcase (ix 1) resets every visual preset field cleanly.
    let showcase_ix = LookPreset::ALL
        .iter()
        .position(|p| p.id == "showcase")
        .expect("showcase preset");
    let sounds = ed.apply_choice(EditorRow::Looks, showcase_ix, None);
    assert_eq!(sounds, Some(LookPreset::ALL[showcase_ix].nav_sounds));
    assert_eq!(ed.layout, HomeLayout::Showcase);
    assert_eq!(ed.draft.covers.shape, CoverShape::Landscape);
    assert_eq!(ed.source, ThemeRef::BuiltIn("noir".into()));
    assert_eq!(ed.accent_override, None);
    assert!(ed.auto_accent);
    assert!(!ed.expand_focused_cover);
    assert_eq!(ed.backdrop_override, None);
    assert_eq!(ed.draft.background.kind(), "art");
    assert_eq!(ed.backdrop_blur, BackdropBlur::Auto);
    assert_eq!(ed.backdrop_opacity, None);
    // A look says nothing about wide art: the chosen fit stays.
    assert_eq!(ed.backdrop_fit, BackdropFit::Whole);
    assert_eq!(ed.matched_look(), Some(LookPreset::ALL[showcase_ix]));

    // Customizing a single property after applying a preset moves Looks to Custom
    // while keeping the rest of the preset intact.
    ed.apply_choice(EditorRow::CoverShape, 1, None); // Portrait
    assert_eq!(ed.draft.covers.shape, CoverShape::Portrait);
    assert_eq!(ed.layout, HomeLayout::Showcase);
    assert_eq!(ed.matched_look(), None);
}
