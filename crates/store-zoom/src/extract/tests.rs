use std::fs::File;
use std::io::{self, Write as _};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use anyhow::Result;
use irori_core::cmd_spec::CancellationToken;

use super::*;

pub fn make_tar_gz(path: &Path, files: &[(&str, &[u8], u32)]) {
    let f = File::create(path).unwrap();
    let gz = flate2::write::GzEncoder::new(f, flate2::Compression::fast());
    let mut b = tar::Builder::new(gz);
    for (name, data, mode) in files {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(*mode);
        h.set_cksum();
        b.append_data(&mut h, name, *data).unwrap();
    }
    b.into_inner().unwrap().finish().unwrap();
}

pub fn make_zip(prefix_bytes: &[u8], files: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let mut buf = io::Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut buf);
        for (name, data, mode) in files {
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(*mode);
            w.start_file(*name, opts).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap();
    }
    let mut out = prefix_bytes.to_vec();
    out.extend_from_slice(&buf.into_inner());
    out
}

enum Compress {
    Gzip,
    Bzip2,
    None,
}

fn tar_bytes(files: &[(&str, &[u8], u32)], c: Compress) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    for (name, data, mode) in files {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(*mode);
        h.set_cksum();
        b.append_data(&mut h, name, *data).unwrap();
    }
    let raw = b.into_inner().unwrap();
    match c {
        Compress::Gzip => {
            let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            e.write_all(&raw).unwrap();
            e.finish().unwrap()
        }
        Compress::Bzip2 => {
            let mut e = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
            e.write_all(&raw).unwrap();
            e.finish().unwrap()
        }
        Compress::None => raw,
    }
}

/// A makeself 2.x archive: its script header, then the tarballs.
fn makeself(tarballs: &[Vec<u8>]) -> Vec<u8> {
    let sizes: Vec<String> = tarballs.iter().map(|t| t.len().to_string()).collect();
    let script = format!(
        "#!/bin/sh\n# This script was generated using Makeself 2.4.5\n\
         filesizes=\"{}\"\noffset=`head -n 5 \"$0\" | wc -c | tr -d \" \"`\nexit 0\n",
        sizes.join(" ")
    );
    let mut out = script.into_bytes();
    for t in tarballs {
        out.extend_from_slice(t);
    }
    out
}

#[test]
fn parses_makeself_headers() {
    let l = makeself_layout(b"#!/bin/sh\nskip=\"3\"\nfilesizes=\"10 20\"\nPAYLOAD").unwrap();
    assert_eq!(
        l,
        MakeselfLayout {
            offset: 37,
            sizes: vec![10, 20]
        }
    );
    assert!(makeself_layout(b"no shebang\nhead -n 1 \"$1\"").is_none());
    assert!(makeself_layout(b"#!/bin/sh\necho hi\n").is_none());
}

#[test]
fn extracts_makeself_payloads_natively() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("game.run");
    std::fs::write(
        &a,
        makeself(&[
            tar_bytes(&[("bin/game", b"ELF", 0o755)], Compress::Gzip),
            tar_bytes(&[("data/a.pak", b"pak", 0o644)], Compress::Bzip2),
            tar_bytes(&[("readme.txt", b"hi", 0o644)], Compress::None),
        ]),
    )
    .unwrap();
    let dest = dir.path().join("out");
    let mut last = (0, 0);
    assert!(
        extract(
            &a,
            ArchiveKind::Makeself,
            &dest,
            &CancellationToken::new(),
            &mut |d, t| last = (d, t)
        )
        .unwrap()
    );
    assert_eq!(std::fs::read(dest.join("bin/game")).unwrap(), b"ELF");
    assert_eq!(std::fs::read(dest.join("data/a.pak")).unwrap(), b"pak");
    assert_eq!(std::fs::read(dest.join("readme.txt")).unwrap(), b"hi");
    #[cfg(unix)]
    {
        let mode = std::fs::metadata(dest.join("bin/game"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111);
    }
    assert_eq!(last.0, last.1);

    // A truncated download is reported, not half-extracted silently.
    let data = std::fs::read(&a).unwrap();
    std::fs::write(&a, &data[..data.len() - 10]).unwrap();
    assert!(
        extract(
            &a,
            ArchiveKind::Makeself,
            &dest,
            &CancellationToken::new(),
            &mut noop()
        )
        .is_err()
    );
}

fn noop() -> impl FnMut(u64, u64) {
    |_, _| {}
}

#[test]
fn classifies_files() {
    let dir = tempfile::tempdir().unwrap();
    for (n, k) in [
        ("a.tar.xz", ArchiveKind::TarXz),
        ("a.TGZ", ArchiveKind::TarGz),
        ("a.tar.bz2", ArchiveKind::TarBz2),
        ("a.tar.lzma", ArchiveKind::TarLzma),
        ("a.tar.lz", ArchiveKind::TarOther),
        ("setup_x.exe", ArchiveKind::WindowsExe),
        ("a.zip", ArchiveKind::Zip),
        ("game.AppImage", ArchiveKind::Other),
    ] {
        assert_eq!(classify(&dir.path().join(n)), k, "{n}");
    }
    let mojo = dir.path().join("game.sh");
    std::fs::write(
        &mojo,
        make_zip(
            b"#!/bin/sh\nexit 0\n",
            &[("data/noarch/start.sh", b"x", 0o755)],
        ),
    )
    .unwrap();
    assert_eq!(classify(&mojo), ArchiveKind::MojoSetup);
    let ms = dir.path().join("installer.run");
    std::fs::write(
        &ms,
        makeself(&[tar_bytes(&[("a", b"x", 0o644)], Compress::Gzip)]),
    )
    .unwrap();
    assert_eq!(classify(&ms), ArchiveKind::Makeself);
    let plain = dir.path().join("other.sh");
    std::fs::write(&plain, b"#!/bin/sh\necho hello\n").unwrap();
    assert_eq!(classify(&plain), ArchiveKind::Other);
}

#[test]
fn extracts_tar_gz_with_permissions() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("g.tar.gz");
    make_tar_gz(
        &a,
        &[
            ("Game/start.sh", b"#!/bin/sh\n", 0o755),
            ("Game/data/x.dat", b"data", 0o644),
        ],
    );
    let dest = dir.path().join("out");
    let mut last = (0, 0);
    let ok = extract(
        &a,
        ArchiveKind::TarGz,
        &dest,
        &CancellationToken::new(),
        &mut |d, t| last = (d, t),
    )
    .unwrap();
    assert!(ok);
    assert_eq!(
        std::fs::read(dest.join("Game/data/x.dat")).unwrap(),
        b"data"
    );
    #[cfg(unix)]
    {
        let mode = std::fs::metadata(dest.join("Game/start.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111);
    }
    assert_eq!(last.0, last.1);
}

#[test]
fn extracts_mojosetup_payload_only() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("game.sh");
    std::fs::write(
        &a,
        make_zip(
            b"#!/bin/sh\n# mojosetup stub\nexit 0\n",
            &[
                ("scripts/mojosetup_init.lua", b"--", 0o644),
                ("data/noarch/start.sh", b"#!/bin/sh\n", 0o755),
                ("data/noarch/game/bin", b"ELF", 0o755),
            ],
        ),
    )
    .unwrap();
    let dest = dir.path().join("out");
    assert!(
        extract(
            &a,
            ArchiveKind::MojoSetup,
            &dest,
            &CancellationToken::new(),
            &mut noop()
        )
        .unwrap()
    );
    assert!(dest.join("start.sh").is_file());
    assert!(dest.join("game/bin").is_file());
    assert!(!dest.join("scripts").exists());
    #[cfg(unix)]
    {
        let mode = std::fs::metadata(dest.join("start.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o755, 0o755);
    }
}

#[test]
fn zip_rejects_traversal_and_honours_cancel() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("evil.zip");
    std::fs::write(
        &a,
        make_zip(
            b"",
            &[("../escape.txt", b"x", 0o644), ("ok.txt", b"y", 0o644)],
        ),
    )
    .unwrap();
    let dest = dir.path().join("out");
    assert!(
        extract(
            &a,
            ArchiveKind::Zip,
            &dest,
            &CancellationToken::new(),
            &mut noop()
        )
        .unwrap()
    );
    assert!(!dir.path().join("escape.txt").exists());
    assert!(dest.join("ok.txt").exists());

    let cancel = CancellationToken::new();
    cancel.cancel();
    let dest2 = dir.path().join("out2");
    assert!(!extract(&a, ArchiveKind::Zip, &dest2, &cancel, &mut noop()).unwrap());
}

/// One entry of a hand-built archive.
enum Item<'a> {
    File(&'a str, &'a [u8]),
    Dir(&'a str),
    Symlink(&'a str, &'a str),
    /// Tar only: zip has no hard links.
    HardLink(&'a str, &'a str),
}

fn build_tar(items: &[Item]) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    for item in items {
        let mut h = tar::Header::new_gnu();
        h.set_mode(0o644);
        match *item {
            Item::File(path, data) => {
                h.set_size(data.len() as u64);
                b.append_data(&mut h, path, data).unwrap();
            }
            Item::Dir(path) => {
                h.set_entry_type(tar::EntryType::Directory);
                h.set_mode(0o755);
                h.set_size(0);
                b.append_data(&mut h, path, io::empty()).unwrap();
            }
            Item::Symlink(path, target) | Item::HardLink(path, target) => {
                h.set_entry_type(match item {
                    Item::Symlink(..) => tar::EntryType::Symlink,
                    _ => tar::EntryType::Link,
                });
                h.set_size(0);
                b.append_link(&mut h, path, target).unwrap();
            }
        }
    }
    b.into_inner().unwrap()
}

fn build_zip(items: &[Item]) -> Vec<u8> {
    let mut buf = io::Cursor::new(Vec::new());
    let mut w = zip::ZipWriter::new(&mut buf);
    let opts = zip::write::SimpleFileOptions::default().unix_permissions(0o644);
    for item in items {
        match *item {
            Item::File(path, data) => {
                w.start_file(path, opts).unwrap();
                w.write_all(data).unwrap();
            }
            Item::Dir(path) => w.add_directory(path, opts).unwrap(),
            Item::Symlink(path, target) => w.add_symlink(path, target, opts).unwrap(),
            Item::HardLink(..) => unreachable!("zip has no hard links"),
        }
    }
    w.finish().unwrap();
    buf.into_inner()
}

/// A scratch folder with an `out` destination and an `outside` folder
/// holding `secret`, which no archive may reach.
struct Sandbox {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        // Canonical, so links to it are what a real attack would write.
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("outside")).unwrap();
        std::fs::write(root.join("outside/secret"), b"keep").unwrap();
        std::fs::create_dir_all(root.join("out")).unwrap();
        Self { _dir: dir, root }
    }

    fn dest(&self) -> PathBuf {
        self.root.join("out")
    }

    fn outside(&self) -> String {
        self.root.join("outside").to_string_lossy().into_owned()
    }

    fn extract(&self, kind: ArchiveKind, items: &[Item]) -> Result<bool> {
        let (name, bytes) = match kind {
            ArchiveKind::Zip => ("a.zip", build_zip(items)),
            _ => ("a.tar", build_tar(items)),
        };
        let archive = self.root.join(name);
        std::fs::write(&archive, bytes).unwrap();
        extract(
            &archive,
            kind,
            &self.dest(),
            &CancellationToken::new(),
            &mut noop(),
        )
    }

    /// The outside folder still holds exactly the untouched `secret`.
    fn assert_outside_untouched(&self) {
        let names: Vec<_> = std::fs::read_dir(self.root.join("outside"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["secret"]);
        assert_eq!(
            std::fs::read(self.root.join("outside/secret")).unwrap(),
            b"keep"
        );
        assert!(!self.root.join("x").exists());
    }

    fn has(&self, rel: &str) -> bool {
        self.dest().join(rel).symlink_metadata().is_ok()
    }
}

const FORMATS: [ArchiveKind; 2] = [ArchiveKind::Tar, ArchiveKind::Zip];

#[test]
fn refuses_writing_through_an_archive_symlink() {
    for kind in FORMATS {
        let sb = Sandbox::new();
        let outside = sb.outside();
        let items = [
            Item::Symlink("dir", &outside),
            Item::File("dir/x", b"pwned"),
            Item::Dir("dir/sub/"),
        ];
        assert!(sb.extract(kind, &items).is_err(), "{kind:?}");
        sb.assert_outside_untouched();
    }
}

#[test]
fn refuses_absolute_and_climbing_link_targets() {
    for kind in FORMATS {
        let sb = Sandbox::new();
        let outside = sb.outside();
        for (path, target) in [
            ("abs", outside.as_str()),
            ("root", "/"),
            ("up", "../outside"),
            ("a/b/up", "../../../outside/secret"),
        ] {
            let res = sb.extract(kind, &[Item::Symlink(path, target)]);
            assert!(res.is_err(), "{kind:?} {path} -> {target}");
            assert!(!sb.has(path), "{kind:?} {path}");
        }
        sb.assert_outside_untouched();
    }
}

#[test]
fn refuses_hard_links_outside() {
    let sb = Sandbox::new();
    let items = [Item::HardLink("h", "../outside/secret")];
    assert!(sb.extract(ArchiveKind::Tar, &items).is_err());
    assert!(!sb.has("h"));
    sb.assert_outside_untouched();
}

#[cfg(unix)]
#[test]
fn refuses_links_resolving_out_through_earlier_links() {
    for kind in FORMATS {
        let sb = Sandbox::new();
        // Read lexically, `self/..` is `dest`; on disk it is `dest/..`.
        let items = [
            Item::Symlink("self", "."),
            Item::Symlink("up", "self/.."),
            Item::File("up/x", b"pwned"),
        ];
        assert!(sb.extract(kind, &items).is_err(), "{kind:?}");
        assert!(!sb.has("up"));
        sb.assert_outside_untouched();
    }
}

#[cfg(unix)]
#[test]
fn refuses_links_replacing_entries() {
    // Tar only: zip readers keep one entry per name.
    let sb = Sandbox::new();
    // `up -> a/..` is `dest` while `a` is a folder link, `dest/..` after.
    let items = [
        Item::Dir("d/e/"),
        Item::Symlink("a", "d/e"),
        Item::Symlink("up", "a/.."),
        Item::Symlink("a", "."),
        Item::File("up/x", b"pwned"),
    ];
    assert!(sb.extract(ArchiveKind::Tar, &items).is_err());
    assert_eq!(
        std::fs::read_link(sb.dest().join("a")).unwrap(),
        Path::new("d/e")
    );
    sb.assert_outside_untouched();

    // A link left by an earlier extraction is not replaced either.
    let sb = Sandbox::new();
    std::fs::create_dir_all(sb.dest().join("d/e")).unwrap();
    std::os::unix::fs::symlink("d/e", sb.dest().join("a")).unwrap();
    std::fs::write(sb.dest().join("f"), b"file").unwrap();
    for kind in FORMATS {
        assert!(sb.extract(kind, &[Item::Symlink("a", ".")]).is_err());
        assert!(sb.extract(kind, &[Item::Symlink("f", ".")]).is_err());
    }
    assert_eq!(
        std::fs::read_link(sb.dest().join("a")).unwrap(),
        Path::new("d/e")
    );
    assert_eq!(std::fs::read(sb.dest().join("f")).unwrap(), b"file");
}

#[cfg(unix)]
#[test]
fn refuses_writing_through_an_existing_symlink() {
    for kind in FORMATS {
        let sb = Sandbox::new();
        std::os::unix::fs::symlink(sb.outside(), sb.dest().join("dir")).unwrap();
        assert!(sb.extract(kind, &[Item::File("dir/x", b"pwned")]).is_err());
        assert!(sb.extract(kind, &[Item::Dir("dir/sub/")]).is_err());
        assert!(sb.extract(kind, &[Item::Symlink("dir/l", "../l")]).is_err());
        sb.assert_outside_untouched();
    }
    // Linking to `dir/secret` would share the outside file's inode.
    let sb = Sandbox::new();
    std::os::unix::fs::symlink(sb.outside(), sb.dest().join("dir")).unwrap();
    let items = [Item::HardLink("h", "dir/secret")];
    assert!(sb.extract(ArchiveKind::Tar, &items).is_err());
    assert!(!sb.has("h"));
    sb.assert_outside_untouched();
}

#[cfg(unix)]
#[test]
fn replaces_a_final_symlink_instead_of_following_it() {
    for kind in FORMATS {
        let sb = Sandbox::new();
        let secret = format!("{}/secret", sb.outside());
        std::os::unix::fs::symlink(&secret, sb.dest().join("f")).unwrap();
        sb.extract(kind, &[Item::File("f", b"mine")]).unwrap();
        assert!(!sb.dest().join("f").symlink_metadata().unwrap().is_symlink());
        assert_eq!(std::fs::read(sb.dest().join("f")).unwrap(), b"mine");
        sb.assert_outside_untouched();
    }
}

#[cfg(unix)]
#[test]
fn keeps_links_inside_the_tree() {
    for kind in FORMATS {
        let sb = Sandbox::new();
        let mut items = vec![
            Item::File("Game/lib64/libfoo.so", b"so"),
            Item::Symlink("Game/lib", "lib64"),
            Item::File("Game/bin/game", b"elf"),
            Item::Symlink("Game/bin/game.x86_64", "game"),
            Item::Symlink("Game/bin/libfoo.so", "../lib/libfoo.so"),
            // A link may name a folder that comes later in the archive.
            Item::Symlink("Game/pfx/dosdevices/c:", "../drive_c"),
            Item::Dir("Game/pfx/drive_c/"),
            Item::File("Game/pfx/drive_c/x.txt", b"c"),
        ];
        if kind == ArchiveKind::Tar {
            items.push(Item::HardLink("Game/bin/game-copy", "Game/bin/game"));
        }
        assert!(sb.extract(kind, &items).unwrap());
        // Extracting again (a resumed install) keeps the same links.
        assert!(sb.extract(kind, &items).unwrap(), "{kind:?} again");
        let game = sb.dest().join("Game");
        assert_eq!(std::fs::read(game.join("lib/libfoo.so")).unwrap(), b"so");
        assert_eq!(std::fs::read(game.join("bin/game.x86_64")).unwrap(), b"elf");
        assert_eq!(std::fs::read(game.join("bin/libfoo.so")).unwrap(), b"so");
        assert_eq!(
            std::fs::read(game.join("pfx/dosdevices/c:/x.txt")).unwrap(),
            b"c"
        );
        if kind == ArchiveKind::Tar {
            assert_eq!(std::fs::read(game.join("bin/game-copy")).unwrap(), b"elf");
        }
        sb.assert_outside_untouched();
    }
}
