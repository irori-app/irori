use super::*;
use crate::ThemeModePref;
use std::fs;

fn sample() -> Draft {
    let dark = ThemeSeed {
        mode: ThemeModePref::Dark,
        background: "#14141d".into(),
        surface: "#232331".into(),
        foreground: "#eeeeff".into(),
        accent: "#ff8940".into(),
        highlight: None,
    };
    let light = ThemeSeed {
        mode: ThemeModePref::Light,
        background: "#faf7f1".into(),
        surface: "#f0ede7".into(),
        foreground: "#16182d".into(),
        accent: "#106f65".into(),
        highlight: None,
    };
    Draft {
        name: "Brisa".into(),
        scope: Scope::Both,
        desktop: Desktop::new(dark),
        screen: Screen::new(light),
    }
}

#[test]
fn clean_import_respects_scope_palette_and_never_replaces_a_file() {
    let tmp = tempfile::tempdir().unwrap();
    for scope in [Scope::Desktop, Scope::BigScreen, Scope::Both] {
        let d = Draft { scope, ..sample() };
        let review = d.review(&[]).unwrap();
        assert!(review.corrections.is_empty());
        assert!(review.text_ratio >= 4.5 && review.accent_ratio >= 3.);
        let m = review.manifest();
        assert_eq!(m.desktop.is_some(), scope.desktop());
        assert_eq!(m.bigpicture.is_some(), scope.screen());
        if scope.screen() {
            assert_eq!(m.bigpicture_seed(), Some(&d.screen.seed));
        }
        if scope.desktop() {
            assert_eq!(m.seed.as_ref(), Some(&d.desktop.seed));
        }
        let result = review.build().unwrap();
        result.test_locally().unwrap();
        let path = tmp.path().join(format!("{scope:?}.zip"));
        result.save_new(&path).unwrap();
        assert_eq!(
            crate::crypto::sha256_hex(&fs::read(&path).unwrap()),
            result.digest()
        );
        let zip = zip::ZipArchive::new(fs::File::open(&path).unwrap()).unwrap();
        assert_eq!(
            zip.file_names().collect::<Result<Vec<_>, _>>().unwrap(),
            ["manifest.json", "preview.png"]
        );
        drop(zip);
        fs::write(&path, b"untouched").unwrap();
        assert!(result.save_new(&path).is_err());
        assert_eq!(fs::read(path).unwrap(), b"untouched");
    }
}

#[test]
fn template_blocks_unknown_fields_malformed_colors_and_paths() {
    let mut value = serde_json::to_value(sample()).unwrap();
    value["account"] = json!("PRIVATE");
    assert!(serde_json::from_value::<Draft>(value).is_err());
    for invalid in [
        "/home/PRIVATE",
        "C:\\Users\\PRIVATE",
        "../token",
        "https://PRIVATE",
        "<script>",
        "x\nKEY",
        "x\u{202e}",
    ] {
        let mut d = sample();
        d.name = invalid.into();
        assert!(d.review(&[]).is_err());
        d = sample();
        d.screen.font = invalid.into();
        assert!(d.review(&[]).is_err());
        d = sample();
        d.screen.covers.shape = Some(invalid.into());
        assert!(d.review(&[]).is_err());
        d = sample();
        d.desktop.seed.foreground = invalid.into();
        assert!(d.review(&[]).is_err());
    }
    let mut d = sample();
    d.desktop.radius = f32::NAN;
    assert!(d.review(&[]).is_err());
    d.scope = Scope::BigScreen;
    d.desktop.font = "PRIVATE".into();
    assert!(
        !serde_json::to_string(d.review(&[]).unwrap().manifest())
            .unwrap()
            .contains("PRIVATE")
    );
}

#[test]
fn contrast_repair_is_visible_and_does_not_mutate_the_draft() {
    let mut d = sample();
    d.desktop.seed.foreground = "#14141d".into();
    d.screen.seed.accent = "#faf7f1".into();
    let review = d.review(&[]).unwrap();
    assert_eq!(review.corrections.len(), 2);
    assert_eq!(review.corrections[0].before, d.desktop.seed.foreground);
    assert_eq!(review.corrections[1].before, d.screen.seed.accent);
    assert!(review.text_ratio >= 4.5 && review.accent_ratio >= 3.);
    d.desktop.seed.surface = "#ffffff".into();
    assert!(d.review(&[]).is_err());
}

#[test]
fn media_is_opt_in_credited_bounded_and_immutable() {
    let root = tempfile::tempdir().unwrap();
    let src = root.path().join("PRIVATE");
    let svg=br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M1 1L12 8L1 15Z"/></svg>"#;
    fs::write(&src, svg).unwrap();
    let read = |kind| Attachment::read(kind, &src, "Artist", "CC0-1.0", true);
    assert!(Attachment::read(Media::PlayIcon, &src, "Artist", "CC0-1.0", false).is_err());
    assert!(Attachment::read(Media::PlayIcon, &src, "", "CC0-1.0", true).is_err());
    assert!(Attachment::read(Media::PlayIcon, &src, "Artist", "", true).is_err());
    let icon = read(Media::PlayIcon).unwrap();
    let glyph = read(Media::AcceptGlyph).unwrap();
    assert!(sample().review(&[icon.clone(), icon.clone()]).is_err());
    fs::write(&src, "<svg><!-- PRIVATE --></svg>").unwrap();
    assert!(read(Media::PlayIcon).is_err());
    fs::write(
        &src,
        crate::wav_guard::test_helpers::build_pcm_wav(1, 1, 44100, 16, 512),
    )
    .unwrap();
    let cue = read(Media::MoveCue).unwrap();
    fs::write(
        &src,
        include_bytes!("../../../../assets/fonts/Manrope-Bold.ttf"),
    )
    .unwrap();
    assert!(read(Media::Font).is_err());
    fs::write(&src, crate::font_guard::test_helpers::minimal_ttf("Grove")).unwrap();
    let font = read(Media::Font).unwrap();
    let mut png = sample().review(&[]).unwrap().preview().unwrap();
    png.extend_from_slice(b"PRIVATE");
    fs::write(&src, png).unwrap();
    let image = read(Media::Wallpaper).unwrap();
    assert!(!image.data.windows(7).any(|s| s == b"PRIVATE"));
    fs::remove_file(src).unwrap();
    let review = sample().review(&[icon, glyph, cue, font, image]).unwrap();
    let json = serde_json::to_string(review.manifest()).unwrap();
    assert!(!json.contains("PRIVATE"));
    assert_eq!(json.matches("CC0-1.0").count(), 5);
    review.build().unwrap().test_locally().unwrap();
}

#[test]
fn deterministic_preview_uses_fictional_data_at_deck_size() {
    let mut d = sample();
    let a = d.review(&[]).unwrap().preview().unwrap();
    d.name = "Anonymous".into();
    assert_eq!(d.review(&[]).unwrap().preview().unwrap(), a);
    let picture = image::load_from_memory(&a).unwrap();
    assert_eq!((picture.width(), picture.height()), (1280, 800));
}

#[test]
#[ignore = "explicit export benchmark and visual fixture"]
fn measure_share() {
    let root = tempfile::tempdir().unwrap();
    for scope in [Scope::Desktop, Scope::BigScreen, Scope::Both] {
        let d = Draft { scope, ..sample() };
        for _ in 0..5 {
            let now = std::time::Instant::now();
            let review = d.review(&[]).unwrap();
            let inspected = now.elapsed();
            let result = review.build().unwrap();
            let built = now.elapsed();
            result.test_locally().unwrap();
            println!(
                "{scope:?} review={inspected:?} build={built:?} test={:?} bytes={}",
                now.elapsed() - built,
                result.size()
            );
        }
        let out = std::env::var_os("IRORI_SHARE_FIXTURES")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| root.path().to_owned());
        let mut file = fs::File::create_new(out.join(format!("share-{scope:?}.png"))).unwrap();
        std::io::Write::write_all(&mut file, &d.review(&[]).unwrap().preview().unwrap()).unwrap();
    }
}

#[test]
fn legacy_palette_skips_private_and_embedded_data() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("source.json");
    fs::write(
        &path,
        json!({"format":"irori","version":1,"name":"PRIVATE","author":"PRIVATE",
            "colors":{"background":"#001122"},"shelves":["PRIVATE"],"background":{"data":"PRIVATE"}
        })
        .to_string(),
    )
    .unwrap();
    let selected = legacy_visual(&path).unwrap();
    assert!(!selected.contains("PRIVATE"));
    assert!(selected.contains("#001122"));
    #[cfg(unix)]
    {
        let link = temp.path().join("linked.json");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(legacy_visual(&link).is_err());
    }
}
