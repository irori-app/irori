use super::*;
#[test]
fn preview_tracks_both_palettes_without_changing_unfinished_drafts() {
    let mut design = Design::template().unwrap();
    let swatches = Swatches::default();
    let original = swatches.colors(&design, false, false);
    let screen = swatches.colors(&design, true, false);
    let seed = &mut design.draft.desktop.seed;
    seed.background = "#000000".into();
    seed.surface = "#141414".into();
    seed.foreground = "#FFFFFF".into();
    let changed = swatches.colors(&design, false, false);
    assert_eq!(changed.2, rgb(0));
    assert_ne!(changed, original);
    assert_eq!(screen, swatches.colors(&design, true, false));
    assert_eq!(changed, swatches.colors(&design, false, false));
    assert_ne!(changed, swatches.colors(&design, false, true));
    design.draft.desktop.seed.foreground = "#0A0A0A".into();
    let (panel, fg, bg, accent) = swatches.colors(&design, false, false);
    for surface in [panel, bg] {
        for ink in [Hsla::from(fg), accent] {
            assert!(contrast(ink, surface.into()) >= TEXT_CONTRAST);
        }
    }
    assert_eq!(design.draft.desktop.seed.foreground, "#0A0A0A");
}
