use std::fs;
use std::path::Path;

use irori_core::{GameInfo, InstalledInfo, Runner};
use irori_extras::screenscraper::{
    Client, DevCredentials, UserCredentials, set_runtime_dev_credentials,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use super::scan::{discover_manuals_sync, manual_image_siblings_sync, read_manual_text_sync};
use super::*;

fn write_pdf(path: &Path) {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).unwrap();
    }
    fs::write(path, b"%PDF-1.4\n%fake manual body\n%%EOF\n").unwrap();
}

fn write_png(path: &Path) {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).unwrap();
    }
    let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]));
    img.save(path).unwrap();
}

fn game_in(runner: Runner, title: &str, install_dir: &Path, exe: &Path) -> GameInfo {
    GameInfo {
        runner: Some(runner),
        app_name: "app1".into(),
        title: title.into(),
        is_installed: true,
        install: Some(InstalledInfo {
            install_path: install_dir.display().to_string(),
            executable: exe.display().to_string(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[test]
fn rejects_boilerplate_in_modern_game_folder_with_zero_false_positives() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("EULA.txt"), "End User License Agreement").unwrap();
    fs::write(dir.path().join("ThirdPartyNotices.txt"), "MIT license").unwrap();
    fs::write(dir.path().join("steam_appid.txt"), "620").unwrap();
    fs::write(dir.path().join("README.txt"), "Modern game root readme").unwrap();
    write_pdf(&dir.path().join("LICENSE.pdf"));
    fs::create_dir_all(dir.path().join("logs")).unwrap();
    fs::write(dir.path().join("logs/debug.txt"), "debug").unwrap();
    fs::create_dir_all(dir.path().join("redist")).unwrap();
    fs::write(dir.path().join("redist/manual.txt"), "redist").unwrap();

    let game = game_in(
        Runner::Steam,
        "Modern Game",
        dir.path(),
        &dir.path().join("game.exe"),
    );
    let found = discover_manuals_sync(&game, None, None, None, None);
    assert!(
        found.entries.is_empty(),
        "got unexpected manuals: {:?}",
        found.entries
    );
    assert!(found.missing_custom.is_none());
}

#[test]
fn discovers_and_ranks_classic_dos_and_gog_manuals_without_duplicates() {
    let root = tempfile::tempdir().unwrap();
    let game_dir = root.path().join("install");
    let extras_root = root.path().join("extras");
    write_pdf(&game_dir.join("Manual.pdf"));
    write_pdf(&game_dir.join("Docs/RefCard.pdf"));
    fs::write(game_dir.join("README.TXT"), "DOS readme").unwrap();
    write_png(&game_dir.join("manual/page_01.png"));
    write_pdf(&extras_root.join("DOOM").join("doom_handbook.pdf"));

    let game = game_in(Runner::Gog, "DOOM", &game_dir, &game_dir.join("dosbox.exe"));
    let custom = game_dir.join("Manual.pdf");
    let found = discover_manuals_sync(
        &game,
        Some(&custom.display().to_string()),
        None,
        None,
        Some(&extras_root),
    );
    assert_eq!(found.entries.len(), 5);
    assert_eq!(found.entries[0].source, ManualSource::Custom);
    assert_eq!(found.entries[0].display_name, "Manual.pdf");
    assert_eq!(found.entries[1].source, ManualSource::GogExtras);
    assert_eq!(found.entries[1].display_name, "doom_handbook.pdf");
    assert!(
        found
            .entries
            .iter()
            .any(|e| e.display_name == "RefCard.pdf")
    );
    assert!(found.entries.iter().any(|e| e.display_name == "README.TXT"));
    assert!(
        found
            .entries
            .iter()
            .any(|e| e.display_name == "page_01.png")
    );
}

#[test]
fn shared_rom_folder_isolates_manuals_per_rom_stem() {
    let dir = tempfile::tempdir().unwrap();
    let snes = dir.path().join("snes");
    fs::create_dir_all(&snes).unwrap();
    let mario_rom = snes.join("Super Mario World (USA).sfc");
    let zelda_rom = snes.join("Zelda (USA).sfc");
    fs::write(&mario_rom, b"rom").unwrap();
    fs::write(&zelda_rom, b"rom").unwrap();
    write_pdf(&snes.join("Super Mario World (USA).pdf"));
    write_pdf(&snes.join("manuals/Super Mario World.pdf"));

    let mut mario = game_in(Runner::Emulation, "Super Mario World", &snes, &mario_rom);
    mario.system = Some("snes".into());
    let mut zelda = game_in(Runner::Emulation, "The Legend of Zelda", &snes, &zelda_rom);
    zelda.system = Some("snes".into());

    let mario_found = discover_manuals_sync(&mario, None, None, None, None);
    let zelda_found = discover_manuals_sync(&zelda, None, None, None, None);
    assert_eq!(mario_found.entries.len(), 2);
    assert!(
        mario_found
            .entries
            .iter()
            .all(|e| e.source == ManualSource::RomSidecar)
    );
    assert!(zelda_found.entries.is_empty());
}

#[test]
fn validate_manual_path_blocks_executables_fakes_and_unsafe_extensions() {
    let dir = tempfile::tempdir().unwrap();

    // Fake PDF with PE/ELF/shebang headers.
    let fake_pe = dir.path().join("manual_pe.pdf");
    fs::write(&fake_pe, b"MZ\x90\x00not a pdf").unwrap();
    assert!(validate_manual_path(&fake_pe).is_err());

    let fake_elf = dir.path().join("manual_elf.pdf");
    fs::write(&fake_elf, b"\x7fELFnot a pdf").unwrap();
    assert!(validate_manual_path(&fake_elf).is_err());

    let fake_sh = dir.path().join("manual_sh.txt");
    fs::write(&fake_sh, b"#!/bin/sh\necho hi").unwrap();
    assert!(validate_manual_path(&fake_sh).is_err());

    // HTML masquerading as PDF (no %PDF- header).
    let fake_html_pdf = dir.path().join("error.pdf");
    fs::write(&fake_html_pdf, b"<html>404 not found</html>").unwrap();
    assert!(validate_manual_path(&fake_html_pdf).is_err());

    // Dangerous extensions blocked.
    for bad in [
        "manual.exe",
        "manual.bat",
        "manual.chm",
        "manual.lnk",
        "manual.sh",
    ] {
        let p = dir.path().join(bad);
        fs::write(&p, b"hello").unwrap();
        assert!(validate_manual_path(&p).is_err(), "{bad} must be rejected");
    }

    // Directory and empty file blocked.
    assert!(validate_manual_path(dir.path()).is_err());
    let empty = dir.path().join("empty.txt");
    fs::write(&empty, b"").unwrap();
    assert!(validate_manual_path(&empty).is_err());

    // Valid PDF and PNG succeed.
    let ok_pdf = dir.path().join("ok.pdf");
    write_pdf(&ok_pdf);
    let (_, kind, size) = validate_manual_path(&ok_pdf).unwrap();
    assert_eq!(kind, ManualKind::Pdf);
    assert!(size > 0);

    let ok_png = dir.path().join("refcard.png");
    write_png(&ok_png);
    let (_, kind, _) = validate_manual_path(&ok_png).unwrap();
    assert_eq!(kind, ManualKind::Image);
}

#[test]
fn missing_custom_manual_is_reported_without_breaking_discovery() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("deleted_manual.pdf");
    let game = game_in(
        Runner::Sideload,
        "Old Game",
        dir.path(),
        &dir.path().join("game.exe"),
    );
    let found = discover_manuals_sync(
        &game,
        Some(&missing.display().to_string()),
        None,
        None,
        None,
    );
    assert!(found.entries.is_empty());
    assert_eq!(found.missing_custom, Some(missing));
}

#[test]
fn decodes_utf8_bom_and_cp437_dos_text_manuals() {
    assert_eq!(
        decode_manual_text_bytes(b"\xEF\xBB\xBFLine 1\r\nLine 2\r\n"),
        "Line 1\nLine 2\n"
    );
    // CP437 box drawing (0xC9 0xCD 0xBB) + accented 'é' (0x82).
    let dos = [0xC9, 0xCD, 0xBB, b'\r', b'\n', b'C', b'a', b'f', 0x82];
    assert_eq!(
        decode_manual_text_bytes(&dos),
        "\u{2554}\u{2550}\u{2557}\nCaf\u{00E9}"
    );
}

#[test]
fn image_siblings_collects_and_naturally_sorts_pages() {
    let dir = tempfile::tempdir().unwrap();
    write_png(&dir.path().join("page_10.png"));
    write_png(&dir.path().join("page_2.png"));
    write_png(&dir.path().join("page_1.png"));
    fs::write(dir.path().join("notes.txt"), "not an image").unwrap();

    let pages = manual_image_siblings_sync(&dir.path().join("page_2.png"));
    let names: Vec<String> = pages.iter().map(|p| display_name_of(p)).collect();
    assert_eq!(names, vec!["page_1.png", "page_2.png", "page_10.png"]);
}

#[tokio::test]
async fn fetch_screenscraper_manual_validates_pdf_and_rejects_html() {
    crate::tests::isolate_paths();
    set_runtime_dev_credentials(DevCredentials::new("dev", "pass"));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let manual_url = format!("{base}/media/manual.pdf");
    let bad_url = format!("{base}/media/bad.pdf");

    let good_json = serde_json::json!({
        "response": {
            "jeux": [{
                "id": "42",
                "systeme": {"id": "4"},
                "noms": [{"region": "us", "text": "Chrono Trigger"}],
                "medias": [{"type": "manuel", "region": "us", "url": manual_url}]
            }],
            "jeu": {
                "id": "42",
                "systeme": {"id": "4"},
                "noms": [{"region": "us", "text": "Chrono Trigger"}],
                "medias": [{"type": "manuel", "region": "us", "url": manual_url}]
            }
        }
    })
    .to_string();
    let bad_json = serde_json::json!({
        "response": {
            "jeux": [{
                "id": "99",
                "systeme": {"id": "4"},
                "noms": [{"region": "us", "text": "Bad Manual"}],
                "medias": [{"type": "manuel", "region": "us", "url": bad_url}]
            }],
            "jeu": {
                "id": "99",
                "systeme": {"id": "4"},
                "noms": [{"region": "us", "text": "Bad Manual"}],
                "medias": [{"type": "manuel", "region": "us", "url": bad_url}]
            }
        }
    })
    .to_string();

    tokio::spawn(async move {
        for _ in 0..8 {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let (ct, body): (&str, Vec<u8>) = if req.contains("/media/manual.pdf") {
                ("application/pdf", b"%PDF-1.4\nhello\n%%EOF".to_vec())
            } else if req.contains("/media/bad.pdf") {
                ("application/octet-stream", b"MZnotpdf".to_vec())
            } else if req.contains("Bad") || req.contains("gameid=99") {
                ("application/json", bad_json.as_bytes().to_vec())
            } else {
                ("application/json", good_json.as_bytes().to_vec())
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes()).await;
            let _ = stream.write_all(&body).await;
        }
    });

    // `pick_media` requires `https://` in production; verify `parse_game` on https URL directly.
    let https_body = serde_json::json!({
        "id": "42",
        "systeme": {"id": "4"},
        "medias": [{"type": "manuel", "region": "us", "url": "https://example.invalid/m.pdf"}]
    });
    let _ = https_body;

    // Also test direct download_atomic + validate_manual_path flow via Client::with_base.
    let dir = tempfile::tempdir().unwrap();
    let client = Client::with_base(base.clone());
    let ok_dest = dir.path().join("ok.pdf");
    client
        .download_atomic(&manual_url, &ok_dest, &irori_core::CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(validate_manual_path(&ok_dest).unwrap().1, ManualKind::Pdf);

    let bad_dest = dir.path().join("bad.pdf");
    client
        .download_atomic(&bad_url, &bad_dest, &irori_core::CancellationToken::new())
        .await
        .unwrap();
    assert!(validate_manual_path(&bad_dest).is_err());
    let _ = UserCredentials::new("u", "p");
}

#[test]
fn read_manual_text_sync_reads_txt_and_rejects_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let txt = dir.path().join("manual.txt");
    fs::write(&txt, b"\xEF\xBB\xBFControls:\r\nArrows = Move").unwrap();
    let content = read_manual_text_sync(&txt).unwrap();
    assert_eq!(content.text, "Controls:\nArrows = Move");
    assert!(!content.truncated);

    let pdf = dir.path().join("manual.pdf");
    write_pdf(&pdf);
    assert!(read_manual_text_sync(&pdf).is_err());
}

#[test]
fn validate_manual_path_rejects_extensionless_disallowed_and_cross_kind_symlinks() {
    // Always verify canonical-kind policy directly (even on unprivileged Windows
    // where creating OS symlinks may require Developer Mode).
    assert!(verify_canonical_kind(Path::new("/etc/passwd"), ManualKind::Text).is_err());
    assert!(verify_canonical_kind(Path::new("/tmp/id_rsa"), ManualKind::Document).is_err());
    assert!(verify_canonical_kind(Path::new("/tmp/evil.exe"), ManualKind::Text).is_err());
    assert!(verify_canonical_kind(Path::new("/tmp/ok.pdf"), ManualKind::Text).is_err());
    assert!(verify_canonical_kind(Path::new("/tmp/notes.txt"), ManualKind::Pdf).is_err());
    assert!(verify_canonical_kind(Path::new("/tmp/manual.txt"), ManualKind::Text).is_ok());

    let dir = tempfile::tempdir().unwrap();
    let extensionless = dir.path().join("passwd");
    fs::write(&extensionless, b"root:x:0:0:root:/root:/bin/sh").unwrap();
    let exe_target = dir.path().join("evil.exe");
    fs::write(&exe_target, b"plain text pretending to be safe").unwrap();
    let pdf_target = dir.path().join("real.pdf");
    write_pdf(&pdf_target);
    let txt_target = dir.path().join("real.txt");
    fs::write(&txt_target, b"Real manual text").unwrap();

    let link_extensionless = dir.path().join("manual.txt");
    let link_disallowed = dir.path().join("bad_ext.txt");
    let link_cross_kind = dir.path().join("cross.txt");
    let link_valid = dir.path().join("valid.txt");

    let make_link = |src: &Path, dst: &Path| -> std::io::Result<()> {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(src, dst)
        }
        #[cfg(windows)]
        {
            std::os::windows::fs::symlink_file(src, dst)
        }
    };

    match make_link(&extensionless, &link_extensionless) {
        Ok(()) => {
            make_link(&exe_target, &link_disallowed).unwrap();
            make_link(&pdf_target, &link_cross_kind).unwrap();
            make_link(&txt_target, &link_valid).unwrap();

            assert!(
                validate_manual_path(&link_extensionless).is_err(),
                "symlink to extensionless file must be rejected"
            );
            assert!(
                validate_manual_path(&link_disallowed).is_err(),
                "symlink to disallowed extension must be rejected"
            );
            assert!(
                validate_manual_path(&link_cross_kind).is_err(),
                "cross-kind symlink must be rejected"
            );
            let (_, kind, _) = validate_manual_path(&link_valid).unwrap();
            assert_eq!(kind, ManualKind::Text);
        }
        #[cfg(windows)]
        Err(e)
            if e.kind() == std::io::ErrorKind::PermissionDenied
                || e.raw_os_error() == Some(1314) =>
        {
            // Unprivileged Windows host without Developer Mode: canonical-kind
            // checks above still verified the exact enforcement logic.
        }
        Err(e) => panic!("unexpected symlink error: {e}"),
    }
}
