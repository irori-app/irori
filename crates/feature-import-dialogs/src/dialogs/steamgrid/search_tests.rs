use super::super::{ArtKind, ArtSource};
use super::extension_hits_to_found;

#[test]
fn extension_art_hits_filter_by_slot_and_carry_ext_id_captions() {
    let (found, captions) = extension_hits_to_found(
        ArtKind::Cover,
        vec![
            (
                "community.art".into(),
                "cover".into(),
                "https://cdn.ext.example/cover1.png".into(),
                Some(600),
                Some(900),
            ),
            (
                "community.art".into(),
                "background".into(),
                "https://cdn.ext.example/bg1.jpg".into(),
                Some(1920),
                Some(620),
            ),
            (
                "community.art".into(),
                "cover".into(),
                "   ".into(),
                None,
                None,
            ),
        ],
    );
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].source, ArtSource::Web);
    assert_eq!(found[0].image.url, "https://cdn.ext.example/cover1.png");
    assert_eq!(
        (found[0].image.width, found[0].image.height),
        (Some(600), Some(900))
    );
    assert_eq!(captions.len(), 1);
    assert_eq!(captions[0].as_ref(), "community.art");
}
