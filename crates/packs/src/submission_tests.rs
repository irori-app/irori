use super::*;
use std::fs;

fn meta() -> Metadata {
    serde_json::from_str(
        r#"{
        "author":"Nao","license":"MIT","compatibility":">=1.6.8",
        "dependencies":[],"changes":"First release"
    }"#,
    )
    .unwrap()
}

#[test]
fn check_public_metadata_and_versioned_dependencies() {
    let check = |v: &Metadata| v.check("community.sun", AddonKind::Pack);
    let mut m = meta();
    assert!(check(&m).is_ok());
    assert!(m.check("community.sun", AddonKind::Extension).is_err());
    m.dependencies = vec!["community.icons@^2.3.0".into()];
    assert!(check(&m).is_ok());
    for invalid in [
        "community.sun@1",
        "../test@1",
        "community.icons@2",
        "community.other@no",
        "local.draft@1",
    ] {
        m.dependencies.push(invalid.into());
        assert!(check(&m).is_err());
        m.dependencies.pop();
    }
    m.author = "\u{202e}Foo".into();
    assert!(check(&m).is_err());
    m.author = "Creator".into();
    m.compatibility = "latest".into();
    assert!(check(&m).is_err());
    m.compatibility = "1".into();
    m.license = " ".into();
    assert!(check(&m).is_err());
}

#[test]
fn withdrawal_is_only_an_advisory_for_the_selected_release() {
    let k = AddonKind::Extension;
    let p = withdrawal(k, "community.sun", "1.0.4", "No longer maintained").unwrap();
    let rev: RevocationEntry = serde_json::from_value(p.review["notice"].clone()).unwrap();
    assert!(rev.matches("community.sun", "1.0.4"));
    assert!(!rev.matches("community.sun", "1.0.3"));
    assert_eq!(rev.severity, RevocationSeverity::Advisory);
    assert!(p.files.is_empty());
    assert!(withdrawal(k, "community.sun", "*", "all").is_err());
    assert!(withdrawal(k, "local.sun", "1.0.0", "all").is_err());
    assert!(withdrawal(k, "community.sun", "1.0.0", " ").is_err());
}

#[test]
fn pack_submission_freezes_bytes_and_never_overwrites() {
    use crate::cli::{PackNewOptions, handle_pack_new};
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("sun");
    let args = PackNewOptions {
        dir: dir.clone(),
        id: Some("community.sun".into()),
        name: Some("Sun".into()),
        author: Some("Nao".into()),
    };
    assert_eq!(handle_pack_new(&args).unwrap().exit_code, 0);
    let manifest = dir.join("manifest.json");
    let mut val: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    val["version"] = json!("1.1.0");
    fs::write(&manifest, serde_json::to_vec(&val).unwrap()).unwrap();
    let zip = root.path().join("sample.zip");
    archive::build_pack_archive(&dir, &zip).unwrap();
    let metadata = root.path().join("release.json");
    let release = json!({"author":"Nao","license":"MIT","compatibility":">=1.6.8","dependencies":[],"changes":"First release"});
    fs::write(&metadata, release.to_string()).unwrap();
    let img = root.path().join("card.png");
    let out = root.path().join("packet.zip");
    let mut cmd = vec![
        "submit".to_owned(),
        zip.display().to_string(),
        metadata.display().to_string(),
        img.display().to_string(),
    ];
    let invoke = |args: &[String]| run(args, AddonKind::Pack, |_| panic!("unexpected extension"));
    fs::write(&img, b"<svg/>").unwrap();
    assert!(invoke(&cmd).is_err());
    image::RgbaImage::new(320, 180).save(&img).unwrap();
    let mut pixels = fs::read(&img).unwrap();
    pixels.extend_from_slice(b"PRIVATE_LOCATION");
    fs::write(&img, pixels).unwrap();
    let dry = invoke(&cmd).unwrap().stdout;
    assert!(!out.exists());
    assert!(!dry.contains(&root.path().display().to_string()));
    let digest = dry
        .split_once("--confirm ")
        .unwrap()
        .1
        .split_whitespace()
        .next()
        .unwrap();
    cmd.extend([
        "--confirm".into(),
        digest.into(),
        "--output".into(),
        out.display().to_string(),
    ]);
    let mut changed = release.clone();
    changed["changes"] = json!("Changed after review");
    fs::write(&metadata, changed.to_string()).unwrap();
    assert!(invoke(&cmd).is_err());
    assert!(!out.exists());
    fs::write(&metadata, release.to_string()).unwrap();
    invoke(&cmd).unwrap();
    let packet = fs::read(&out).unwrap();
    assert!(invoke(&cmd).is_err());
    assert_eq!(packet, fs::read(&out).unwrap());
    let mut saved = ZipArchive::new(Cursor::new(packet)).unwrap();
    assert_eq!(saved.len(), 3);
    let mut review = Vec::new();
    saved
        .by_name("review.json")
        .unwrap()
        .read_to_end(&mut review)
        .unwrap();
    assert_eq!(digest, sha256_hex(&review));
    let mut photo = Vec::new();
    saved
        .by_name("preview.png")
        .unwrap()
        .read_to_end(&mut photo)
        .unwrap();
    assert!(!photo.ends_with(b"PRIVATE_LOCATION"));
    let mut package = Vec::new();
    saved
        .by_name("package.irori-pack.zip")
        .unwrap()
        .read_to_end(&mut package)
        .unwrap();
    assert_eq!(package, fs::read(&zip).unwrap());
}

#[test]
fn a_release_cannot_embed_private_notes_or_a_local_identity() {
    for kind in [AddonKind::Pack, AddonKind::Extension] {
        let mut m = meta();
        m.permission_purpose = if kind == AddonKind::Extension {
            "Import".into()
        } else {
            String::new()
        };
        m.changes = "Open /home/private/release.txt".into();
        let err = m.check("community.sun", kind).unwrap_err();
        assert_eq!(
            err.downcast_ref::<crate::public_text::Finding>()
                .unwrap()
                .field,
            "changes"
        );
        m.changes = "First release".into();
        m.author = "76561190000000000".into();
        let err = m.check("community.sun", kind).unwrap_err();
        assert_eq!(
            err.downcast_ref::<crate::public_text::Finding>()
                .unwrap()
                .field,
            "author"
        );
    }
}

#[test]
fn desktop_packet_freezes_the_extension_and_screen_until_explicit_export() {
    let tmp = tempfile::tempdir().unwrap();
    let img = tmp.path().join("screen.png");
    image::RgbaImage::new(320, 180).save(&img).unwrap();
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("extension.json", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(br#"{"id":"example.shelf","version":"1.2.0","name":"Shelf","permissions":{"library_read":true}}"#).unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    let metadata = json!({"author":"Team","license":"MIT","changes":"First version","permission_purpose":"Find unplayed games","compatibility":">=1.7.1","dependencies":[]});
    assert!(
        extension_review(bytes.clone(), metadata.clone(), &img, |_| bail!(
            "invalid extension"
        ))
        .is_err()
    );
    let packet = extension_review(bytes.clone(), metadata, &img, |_| Ok(())).unwrap();
    assert!(packet.preview_png().is_some());
    assert_eq!(packet.review()["sha256"], sha256_hex(&bytes));
    assert_eq!(packet.review()["permissions"]["library_read"], true);
    let out = tmp.path().join("release.review.zip");
    assert!(packet.save_new(&out, "different").is_err());
    assert!(!out.exists());
    let digest = packet.confirmation().unwrap();
    packet.save_new(&out, &digest).unwrap();
    assert!(packet.save_new(&out, &digest).is_err());
}
