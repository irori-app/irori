use std::fs::File;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use super::*;

fn make_zip(path: &Path, files: &[(&str, &[u8], u32)]) {
    let f = File::create(path).unwrap();
    let mut w = ::zip::ZipWriter::new(f);
    for (name, data, mode) in files {
        let opts = ::zip::write::SimpleFileOptions::default()
            .compression_method(::zip::CompressionMethod::Deflated)
            .unix_permissions(*mode);
        w.start_file(*name, opts).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap();
}

fn make_tar_gz(path: &Path, files: &[(&str, &[u8], u32)]) {
    let f = File::create(path).unwrap();
    let enc = flate2::write::GzEncoder::new(f, flate2::Compression::fast());
    let mut b = ::tar::Builder::new(enc);
    for (name, data, mode) in files {
        let mut h = ::tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(*mode);
        h.set_cksum();
        b.append_data(&mut h, name, *data).unwrap();
    }
    b.into_inner().unwrap().finish().unwrap();
}

#[test]
fn classifies_extensions_and_magic_bytes() {
    assert_eq!(classify_name("game.zip"), Some(ArchiveFormat::Zip));
    assert_eq!(classify_name("game.7z"), Some(ArchiveFormat::SevenZip));
    assert_eq!(
        classify_name("a.tar.gz"),
        Some(ArchiveFormat::Tar(Compression::Gzip))
    );
    assert_eq!(
        classify_name("a.txz"),
        Some(ArchiveFormat::Tar(Compression::Xz))
    );
    assert_eq!(
        classify_name("a.tar.zst"),
        Some(ArchiveFormat::Tar(Compression::Zstd))
    );
    assert_eq!(
        classify_name("a.tbz2"),
        Some(ArchiveFormat::Tar(Compression::Bzip2))
    );
    assert_eq!(
        classify_name("a.tar.lzma"),
        Some(ArchiveFormat::Tar(Compression::Lzma))
    );
    assert_eq!(classify_name("a.dmg"), Some(ArchiveFormat::Dmg));
    assert_eq!(classify_name("file.gz"), Some(ArchiveFormat::Gzip));
    assert_eq!(classify_name("game.AppImage"), None);

    let tmp = tempfile::tempdir().unwrap();
    let zip_path = tmp.path().join("no_ext");
    make_zip(&zip_path, &[("a.txt", b"hi", 0o644)]);
    assert_eq!(detect_format(&zip_path).unwrap(), Some(ArchiveFormat::Zip));
}

#[test]
fn zip_extract_enforces_traversal_limits_and_cancel() {
    let tmp = tempfile::tempdir().unwrap();
    let zip_path = tmp.path().join("good.zip");
    make_zip(&zip_path, &[("top/run.sh", b"#!/bin/sh\n", 0o755)]);

    let dest = tmp.path().join("out");
    let cancel = CancellationToken::new();
    let mut last = (0u64, 0u64);
    let mut progress = |d, t| last = (d, t);
    let outcome = extract(
        &zip_path,
        Some(ArchiveFormat::Zip),
        &dest,
        ExtractOptions {
            strip_components: 1,
            progress: Some(&mut progress),
            ..Default::default()
        },
        &cancel,
    )
    .unwrap();
    assert_eq!(outcome, ExtractOutcome::Done);
    assert_eq!(std::fs::read(dest.join("run.sh")).unwrap(), b"#!/bin/sh\n");
    assert_eq!(last.0, last.1);
    assert_eq!(zip_uncompressed_size(&zip_path, Some(10)).unwrap(), 10);

    // Traversal refused under UnsafePathPolicy::Fail.
    let evil = tmp.path().join("evil.zip");
    make_zip(&evil, &[("../escape.txt", b"x", 0o644)]);
    assert!(
        extract(
            &evil,
            Some(ArchiveFormat::Zip),
            &tmp.path().join("evil-out"),
            ExtractOptions::default(),
            &cancel,
        )
        .is_err()
    );
    assert!(!tmp.path().join("escape.txt").exists());

    // Cancellation returns ExtractOutcome::Cancelled.
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let res = extract(
        &zip_path,
        Some(ArchiveFormat::Zip),
        &tmp.path().join("cancel-out"),
        ExtractOptions::default(),
        &cancelled,
    )
    .unwrap();
    assert_eq!(res, ExtractOutcome::Cancelled);
}

#[test]
fn tar_extract_strips_components_and_clears_setuid() {
    let tmp = tempfile::tempdir().unwrap();
    let tgz = tmp.path().join("build.tar.gz");
    make_tar_gz(&tgz, &[("Proton-1.0/bin/wine", b"\x7fELF", 0o4755)]);
    let dest = tmp.path().join("out");
    let outcome = extract(
        &tgz,
        None,
        &dest,
        ExtractOptions {
            strip_components: 1,
            require_non_empty: true,
            ..Default::default()
        },
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(outcome, ExtractOutcome::Done);
    assert_eq!(std::fs::read(dest.join("bin/wine")).unwrap(), b"\x7fELF");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(dest.join("bin/wine"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o7000,
            0,
            "setuid/setgid/sticky bits must be cleared"
        );
        assert_eq!(mode & 0o111, 0o111);
    }
}

#[test]
fn tar_extract_recreates_in_tree_symlinks_and_honors_policy() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("links.tar");
    {
        let mut b = ::tar::Builder::new(File::create(&archive).unwrap());
        let mut h = ::tar::Header::new_gnu();
        h.set_size(3);
        h.set_mode(0o755);
        h.set_cksum();
        b.append_data(&mut h, "top/bin/tool", &b"bin"[..]).unwrap();

        let mut file_link = ::tar::Header::new_gnu();
        file_link.set_entry_type(::tar::EntryType::Symlink);
        file_link.set_size(0);
        file_link.set_cksum();
        b.append_link(&mut file_link, "top/bin/tool-alias", "tool")
            .unwrap();

        let mut dir_link = ::tar::Header::new_gnu();
        dir_link.set_entry_type(::tar::EntryType::Symlink);
        dir_link.set_size(0);
        dir_link.set_cksum();
        b.append_link(&mut dir_link, "top/lib", "bin").unwrap();
        b.finish().unwrap();
    }

    let allow_dest = tmp.path().join("allow");
    let outcome = extract(
        &archive,
        Some(ArchiveFormat::Tar(Compression::None)),
        &allow_dest,
        ExtractOptions {
            strip_components: 1,
            require_non_empty: true,
            ..Default::default()
        },
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(outcome, ExtractOutcome::Done);
    assert_eq!(
        std::fs::read_link(allow_dest.join("bin/tool-alias")).unwrap(),
        Path::new("tool")
    );
    assert_eq!(
        std::fs::read(allow_dest.join("bin/tool-alias")).unwrap(),
        b"bin"
    );
    assert_eq!(
        std::fs::read_link(allow_dest.join("lib")).unwrap(),
        Path::new("bin")
    );
    assert_eq!(std::fs::read(allow_dest.join("lib/tool")).unwrap(), b"bin");

    let skip_dest = tmp.path().join("skip");
    extract(
        &archive,
        Some(ArchiveFormat::Tar(Compression::None)),
        &skip_dest,
        ExtractOptions {
            strip_components: 1,
            symlinks: SymlinkPolicy::Skip,
            ..Default::default()
        },
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(std::fs::read(skip_dest.join("bin/tool")).unwrap(), b"bin");
    assert!(skip_dest.join("bin/tool-alias").symlink_metadata().is_err());
    assert!(skip_dest.join("lib").symlink_metadata().is_err());

    let reject_dest = tmp.path().join("reject");
    assert!(
        extract(
            &archive,
            Some(ArchiveFormat::Tar(Compression::None)),
            &reject_dest,
            ExtractOptions {
                strip_components: 1,
                symlinks: SymlinkPolicy::Reject,
                ..Default::default()
            },
            &CancellationToken::new(),
        )
        .is_err()
    );
}

#[cfg(unix)]
#[test]
fn zip_symlink_policy_enforces_in_tree_targets() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("links.zip");
    {
        let mut w = ::zip::ZipWriter::new(File::create(&archive).unwrap());
        let opts = ::zip::write::SimpleFileOptions::default();
        w.add_symlink("A.app/Frameworks/y", "../z", opts).unwrap();
        w.finish().unwrap();
    }
    let dest = tmp.path().join("allow");
    extract(
        &archive,
        Some(ArchiveFormat::Zip),
        &dest,
        ExtractOptions::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert!(dest.join("A.app/Frameworks/y").is_symlink());

    let reject_dest = tmp.path().join("reject");
    assert!(
        extract(
            &archive,
            Some(ArchiveFormat::Zip),
            &reject_dest,
            ExtractOptions {
                symlinks: SymlinkPolicy::Reject,
                ..Default::default()
            },
            &CancellationToken::new(),
        )
        .is_err()
    );
}

#[test]
fn single_entry_atomic_extraction_works_for_zip_and_tar_gz() {
    let tmp = tempfile::tempdir().unwrap();
    let zip_path = tmp.path().join("tool.zip");
    make_zip(
        &zip_path,
        &[
            ("../../evil.exe", b"nope", 0o644),
            ("tool-1.0/bin/tool.exe", b"MZ tool", 0o755),
        ],
    );
    let out = tmp.path().join("installed/tool.exe");
    let res = extract_single_entry(
        &zip_path,
        ArchiveFormat::Zip,
        &out,
        1024 * 1024,
        true,
        &CancellationToken::new(),
        |name| name.ends_with("/bin/tool.exe"),
    )
    .unwrap();
    assert_eq!(res, ExtractOutcome::Done);
    assert_eq!(std::fs::read(&out).unwrap(), b"MZ tool");
    assert!(!tmp.path().join("evil.exe").exists());

    let tgz = tmp.path().join("tool.tar.gz");
    make_tar_gz(&tgz, &[("tool", b"#!/bin/sh\necho ok\n", 0o755)]);
    let out2 = tmp.path().join("installed/tool");
    let res2 = extract_single_entry(
        &tgz,
        ArchiveFormat::Tar(Compression::Gzip),
        &out2,
        1024 * 1024,
        true,
        &CancellationToken::new(),
        |name| name == "tool",
    )
    .unwrap();
    assert_eq!(res2, ExtractOutcome::Done);
    assert_eq!(std::fs::read(&out2).unwrap(), b"#!/bin/sh\necho ok\n");
}

#[test]
fn unwrap_single_top_dir_lifts_children_and_preserves_app_bundles() {
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("game");
    std::fs::create_dir_all(dest.join("Wrapper/sub")).unwrap();
    std::fs::create_dir_all(dest.join("__MACOSX")).unwrap();
    std::fs::write(dest.join("Wrapper/sub/run"), b"ok").unwrap();
    unwrap_single_top_dir(&dest).unwrap();
    assert_eq!(std::fs::read(dest.join("sub/run")).unwrap(), b"ok");

    let mac_dest = tmp.path().join("mac");
    std::fs::create_dir_all(mac_dest.join("Game.app/Contents/MacOS")).unwrap();
    unwrap_single_top_dir(&mac_dest).unwrap();
    assert!(mac_dest.join("Game.app").is_dir());
}

#[test]
fn copy_bounded_enforces_limit_and_cancellation() {
    let payload = vec![b'A'; 4096];
    let cancel = CancellationToken::new();
    let mut total = 0u64;
    let mut out = Vec::new();
    let res = copy_bounded(
        &mut io::Cursor::new(&payload),
        &mut out,
        &cancel,
        &mut total,
        Some(8192),
        |_| {},
    )
    .unwrap();
    assert_eq!(res, ExtractOutcome::Done);
    assert_eq!(total, 4096);

    let mut out2 = Vec::new();
    let err = copy_bounded(
        &mut io::Cursor::new(&payload),
        &mut out2,
        &cancel,
        &mut total,
        Some(6000),
        |_| {},
    )
    .unwrap_err();
    assert!(err.to_string().contains("maximum unpacked size"), "{err:#}");

    cancel.cancel();
    let mut total3 = 0u64;
    let mut out3 = Vec::new();
    let res = copy_bounded(
        &mut io::Cursor::new(&payload),
        &mut out3,
        &cancel,
        &mut total3,
        Some(100_000),
        |_| {},
    )
    .unwrap();
    assert_eq!(res, ExtractOutcome::Cancelled);
}

#[test]
fn validate_normalized_entry_rejects_traversal_absolute_and_drive_paths() {
    assert_eq!(
        validate_normalized_entry("game/bin/run").unwrap(),
        Some(PathBuf::from("game/bin/run"))
    );
    assert_eq!(
        validate_normalized_entry(r"game\bin\run.exe").unwrap(),
        Some(PathBuf::from("game/bin/run.exe"))
    );
    assert_eq!(validate_normalized_entry(".").unwrap(), None);
    assert_eq!(validate_normalized_entry("/").unwrap(), None);

    for unsafe_path in [
        "../escape.txt",
        r"a\..\..\escape.txt",
        "/etc/passwd",
        "C:/Windows/evil",
        r"C:\evil",
        "bad\0name",
    ] {
        assert!(
            validate_normalized_entry(unsafe_path).is_err(),
            "expected {unsafe_path:?} to be rejected"
        );
    }
}

#[test]
fn sevenz_executable_heuristic_skips_shared_libraries() {
    let tmp = tempfile::tempdir().unwrap();
    let write = |name: &str, data: &[u8]| -> PathBuf {
        let p = tmp.path().join(name);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&p, data).unwrap();
        p
    };
    assert!(sevenz::should_mark_executable(&write(
        "bin/emu",
        b"\x7fELF\x02\x01"
    )));
    assert!(sevenz::should_mark_executable(&write("run.sh", b"echo hi")));
    assert!(!sevenz::should_mark_executable(&write(
        "lib/libfoo.so.1",
        b"\x7fELF\x02\x01"
    )));
    assert!(!sevenz::should_mark_executable(&write(
        "Main.class",
        &[0xCA, 0xFE, 0xBA, 0xBE]
    )));
}
