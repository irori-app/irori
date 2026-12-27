use super::{ExtensionMetadataPatch, merge_extension_metadata_into_bundle};

#[test]
fn extension_metadata_merge_fills_missing_fields_with_provenance_without_overwriting() {
    let mut bundle = super::super::ResolvedBundle {
        title: "Portal".into(),
        developer: Some("Valve".into()),
        source_label: "Steam #400".into(),
        ..Default::default()
    };

    let changed = merge_extension_metadata_into_bundle(
        &mut bundle,
        ExtensionMetadataPatch {
            ext_id: "community.hltb".into(),
            summary: Some("First-person puzzle platformer.".into()),
            genres: vec!["Puzzle".into()],
            tags: vec!["Singleplayer".into(), "Sci-Fi".into()],
            release_date: Some("2007-10-10".into()),
            // Must NOT overwrite existing developer.
            developer: Some("Wrong Studio".into()),
            publisher: Some("Valve Corporation".into()),
        },
    );

    assert!(changed);
    assert_eq!(bundle.title, "Portal");
    assert_eq!(bundle.developer.as_deref(), Some("Valve"));
    assert_eq!(bundle.publisher.as_deref(), Some("Valve Corporation"));
    assert_eq!(
        bundle.description.as_deref(),
        Some("First-person puzzle platformer.")
    );
    assert_eq!(bundle.genres, vec!["Puzzle"]);
    assert_eq!(bundle.themes, vec!["Singleplayer", "Sci-Fi"]);
    assert_eq!(bundle.release_date.as_deref(), Some("2007-10-10"));
    assert_eq!(bundle.year, Some(2007));
    assert_eq!(bundle.source_label, "Steam #400 + community.hltb");

    // A second extension offering only already-populated fields adds nothing and no provenance.
    let changed_again = merge_extension_metadata_into_bundle(
        &mut bundle,
        ExtensionMetadataPatch {
            ext_id: "community.duplicate".into(),
            summary: Some("Different summary".into()),
            developer: Some("Other Dev".into()),
            ..Default::default()
        },
    );
    assert!(!changed_again);
    assert_eq!(bundle.source_label, "Steam #400 + community.hltb");
}

#[gpui_kit::test]
fn extension_metadata_respects_existing_user_edits_in_init_checks(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::component::Root;
    use gpui_kit::{
        AppContext as _, Bounds, Context, IntoElement, Render, Window, WindowBounds, WindowOptions,
        div, px, size,
    };

    use super::super::{ExistingMetadata, FetcherMode, MetadataFetcher, ResolvedBundle};

    struct Host;
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    let _backend = crate::ui_tests::start(cx);
    let mut bundle = ResolvedBundle {
        title: "Hades".into(),
        source_label: "GameDB #1".into(),
        ..Default::default()
    };
    merge_extension_metadata_into_bundle(
        &mut bundle,
        ExtensionMetadataPatch {
            ext_id: "community.meta".into(),
            summary: Some("Defy the god of the dead.".into()),
            developer: Some("Supergiant Games".into()),
            genres: vec!["Roguelike".into()],
            ..Default::default()
        },
    );

    // User already manually edited title + description; extension developer/genres are missing.
    let user_edits = ExistingMetadata {
        has_title: true,
        has_description: true,
        has_developer: false,
        has_genres: false,
        ..Default::default()
    };
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(900.), px(700.)),
        ))),
        ..Default::default()
    };
    let (_, fetcher) = cx
        .update(|cx| {
            gpui_kit::open_window(opts, cx, |w, cx| {
                let entity = cx.new(|cx| {
                    let mut f = MetadataFetcher::new(FetcherMode::EditGame, "", user_edits, w, cx);
                    f.init_checks(&bundle);
                    f
                });
                let _root = cx.new(|cx| Root::new(cx.new(|_| Host), w, cx));
                entity
            })
        })
        .unwrap();

    cx.read(|cx| {
        let f = fetcher.read(cx);
        assert!(
            !f.field_checks.title && !f.field_checks.description,
            "user manual edits must remain unchecked"
        );
        assert!(
            f.field_checks.developer && f.field_checks.genres,
            "extension-supplied missing fields must be pre-checked"
        );
    });
}
