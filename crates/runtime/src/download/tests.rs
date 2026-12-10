use super::*;

fn make_tar(dir: &Path) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_gnu();
    let data = b"#!/bin/sh\necho hi\n";
    header.set_size(data.len() as u64);
    header.set_mode(0o755);
    header.set_cksum();
    builder
        .append_data(&mut header, "GE-Proton9-1/proton", &data[..])
        .unwrap();
    let mut header = tar::Header::new_gnu();
    header.set_size(3);
    header.set_mode(0o644);
    header.set_cksum();
    builder
        .append_data(&mut header, "GE-Proton9-1/files/bin/wine", &b"elf"[..])
        .unwrap();
    let mut link = tar::Header::new_gnu();
    link.set_entry_type(tar::EntryType::Symlink);
    link.set_size(0);
    link.set_cksum();
    builder
        .append_link(&mut link, "GE-Proton9-1/files/bin/wine64", "wine")
        .unwrap();
    let _ = dir;
    builder.into_inner().unwrap()
}

fn extract_with(compressed: Vec<u8>, name: &str) {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join(name);
    std::fs::write(&archive, compressed).unwrap();
    let dest = dir.path().join("out");
    extract_tar(
        &archive,
        &dest,
        1,
        irori_core::install::ignore_progress(),
        &CancellationToken::new(),
    )
    .unwrap();
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt as _;
    #[cfg(unix)]
    {
        let mode = std::fs::metadata(dest.join("proton"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111);
    }
    assert_eq!(std::fs::read(dest.join("files/bin/wine")).unwrap(), b"elf");
    assert_eq!(
        std::fs::read_link(dest.join("files/bin/wine64")).unwrap(),
        PathBuf::from("wine")
    );
}

#[test]
fn extracts_all_formats() {
    let raw = make_tar(Path::new("."));
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    std::io::Write::write_all(&mut gz, &raw).unwrap();
    extract_with(gz.finish().unwrap(), "a.tar.gz");
    let mut xz = xz2::write::XzEncoder::new(Vec::new(), 1);
    std::io::Write::write_all(&mut xz, &raw).unwrap();
    extract_with(xz.finish().unwrap(), "a.tar.xz");
    extract_with(zstd::encode_all(&raw[..], 1).unwrap(), "a.tar.zst");
    extract_with(raw, "a.tar");
}

#[test]
fn corrupt_archive_fails() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("bad.tar.gz");
    std::fs::write(&archive, [0x1f, 0x8b, 0, 1, 2, 3, 4, 5]).unwrap();
    let res = extract_tar(
        &archive,
        &dir.path().join("out"),
        1,
        irori_core::install::ignore_progress(),
        &CancellationToken::new(),
    );
    assert!(res.is_err());
}

#[test]
fn rejects_escaping_paths() {
    assert!(strip_components(Path::new("a/../../etc"), 1).is_err());
    assert!(strip_components(Path::new("/etc/passwd"), 0).is_err());
    assert_eq!(strip_components(Path::new("top/"), 1).unwrap(), None);
    assert_eq!(
        strip_components(Path::new("./top/x/y"), 1).unwrap(),
        Some(PathBuf::from("x/y"))
    );
}

/// One entry of a hand-built archive.
enum Item<'a> {
    File(&'a str, &'a [u8]),
    Dir(&'a str),
    Symlink(&'a str, &'a str),
    HardLink(&'a str, &'a str),
}

fn build_tar(items: &[Item]) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for item in items {
        let mut header = tar::Header::new_gnu();
        header.set_mode(0o644);
        match *item {
            Item::File(path, data) => {
                header.set_size(data.len() as u64);
                builder.append_data(&mut header, path, data).unwrap();
            }
            Item::Dir(path) => {
                header.set_entry_type(tar::EntryType::Directory);
                header.set_mode(0o755);
                header.set_size(0);
                builder
                    .append_data(&mut header, path, std::io::empty())
                    .unwrap();
            }
            Item::Symlink(path, target) | Item::HardLink(path, target) => {
                header.set_entry_type(match item {
                    Item::Symlink(..) => tar::EntryType::Symlink,
                    _ => tar::EntryType::Link,
                });
                header.set_size(0);
                builder.append_link(&mut header, path, target).unwrap();
            }
        }
    }
    builder.into_inner().unwrap()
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

    fn extract(&self, items: &[Item], strip: usize) -> Result<()> {
        let archive = self.root.join("a.tar");
        std::fs::write(&archive, build_tar(items)).unwrap();
        extract_tar(
            &archive,
            &self.dest(),
            strip,
            irori_core::install::ignore_progress(),
            &CancellationToken::new(),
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
}

#[test]
fn refuses_writing_through_an_archive_symlink() {
    let sb = Sandbox::new();
    let outside = sb.outside();
    let res = sb.extract(
        &[
            Item::Symlink("dir", &outside),
            Item::File("dir/x", b"pwned"),
            Item::Dir("dir/sub"),
        ],
        0,
    );
    assert!(res.is_err());
    sb.assert_outside_untouched();
}

#[test]
fn refuses_absolute_link_targets() {
    let sb = Sandbox::new();
    let outside = sb.outside();
    assert!(sb.extract(&[Item::Symlink("abs", &outside)], 0).is_err());
    assert!(sb.dest().join("abs").symlink_metadata().is_err());
    assert!(sb.extract(&[Item::Symlink("root", "/")], 0).is_err());
    assert!(sb.dest().join("root").symlink_metadata().is_err());
}

#[test]
fn skips_mesa_system_drirc_symlink_without_weakening_guard() {
    let sb = Sandbox::new();
    sb.extract(
        &[
            Item::File("proton-wineland/proton", b"#!/bin/sh\n"),
            Item::File(
                "proton-wineland/files/share/mesa/drirc.d/00-mesa-defaults.conf",
                b"<driconf/>",
            ),
            Item::Symlink(
                "proton-wineland/files/share/mesa/drirc.d/99-system.conf",
                "/etc/drirc",
            ),
        ],
        1,
    )
    .unwrap();
    assert_eq!(
        std::fs::read(
            sb.dest()
                .join("files/share/mesa/drirc.d/00-mesa-defaults.conf")
        )
        .unwrap(),
        b"<driconf/>"
    );
    // The external symlink is skipped rather than created on disk.
    assert!(
        sb.dest()
            .join("files/share/mesa/drirc.d/99-system.conf")
            .symlink_metadata()
            .is_err()
    );
    // Non-drirc.d paths or other absolute targets remain rejected.
    assert!(
        sb.extract(
            &[Item::Symlink(
                "proton-wineland/files/share/other/99-system.conf",
                "/etc/drirc",
            )],
            1,
        )
        .is_err()
    );
    assert!(
        sb.extract(
            &[Item::Symlink(
                "proton-wineland/files/share/mesa/drirc.d/99-system.conf",
                "/etc/passwd",
            )],
            1,
        )
        .is_err()
    );
    sb.assert_outside_untouched();
}

#[test]
fn refuses_link_targets_climbing_out() {
    let sb = Sandbox::new();
    let res = sb.extract(&[Item::Symlink("up", "../outside")], 0);
    assert!(res.is_err());
    assert!(sb.dest().join("up").symlink_metadata().is_err());
    let res = sb.extract(&[Item::Symlink("a/b/up", "../../../outside/secret")], 0);
    assert!(res.is_err());
    // With `strip`, a link climbing out of the top folder leaves `dest`.
    let res = sb.extract(&[Item::Symlink("top/up", "../../outside")], 1);
    assert!(res.is_err());
    sb.assert_outside_untouched();
}

#[test]
fn refuses_hard_links_outside() {
    let sb = Sandbox::new();
    let res = sb.extract(&[Item::HardLink("h", "../outside/secret")], 0);
    assert!(res.is_err());
    sb.assert_outside_untouched();
}

#[cfg(unix)]
#[test]
fn refuses_links_resolving_out_through_earlier_links() {
    let sb = Sandbox::new();
    // Read lexically, `self/..` is `dest`; on disk it is `dest/..`.
    let res = sb.extract(
        &[
            Item::Symlink("self", "."),
            Item::Symlink("up", "self/.."),
            Item::File("up/x", b"pwned"),
        ],
        0,
    );
    assert!(res.is_err());
    assert!(sb.dest().join("up").symlink_metadata().is_err());
    sb.assert_outside_untouched();
}

#[cfg(unix)]
#[test]
fn refuses_links_replacing_entries() {
    let sb = Sandbox::new();
    // `up -> a/..` is `dest` while `a` is a folder link, `dest/..` after.
    let res = sb.extract(
        &[
            Item::Dir("d/e"),
            Item::Symlink("a", "d/e"),
            Item::Symlink("up", "a/.."),
            Item::Symlink("a", "."),
            Item::File("up/x", b"pwned"),
        ],
        0,
    );
    assert!(res.is_err());
    assert_eq!(
        std::fs::read_link(sb.dest().join("a")).unwrap(),
        Path::new("d/e")
    );
    sb.assert_outside_untouched();
}

#[cfg(unix)]
#[test]
fn keeps_a_repeated_identical_link() {
    let sb = Sandbox::new();
    // `tar -r` appends a second copy of an entry instead of replacing it.
    sb.extract(
        &[
            Item::File("lib64/libfoo.so", b"so"),
            Item::Symlink("lib", "lib64"),
            Item::Symlink("lib", "lib64"),
        ],
        0,
    )
    .unwrap();
    assert_eq!(
        std::fs::read(sb.dest().join("lib/libfoo.so")).unwrap(),
        b"so"
    );
    sb.assert_outside_untouched();
}

#[cfg(unix)]
#[test]
fn refuses_writing_through_an_existing_symlink() {
    let sb = Sandbox::new();
    std::os::unix::fs::symlink(sb.outside(), sb.dest().join("dir")).unwrap();
    assert!(sb.extract(&[Item::File("dir/x", b"pwned")], 0).is_err());
    assert!(sb.extract(&[Item::Dir("dir/sub")], 0).is_err());
    assert!(sb.extract(&[Item::Dir("dir")], 0).is_err());
    // Linking to `dir/secret` would share the outside file's inode.
    assert!(sb.extract(&[Item::HardLink("h", "dir/secret")], 0).is_err());
    assert!(sb.dest().join("h").symlink_metadata().is_err());
    assert!(sb.extract(&[Item::Symlink("dir/l", "../l")], 0).is_err());
    sb.assert_outside_untouched();
}

#[cfg(unix)]
#[test]
fn replaces_a_final_symlink_instead_of_following_it() {
    let sb = Sandbox::new();
    let secret = format!("{}/secret", sb.outside());
    std::os::unix::fs::symlink(&secret, sb.dest().join("f")).unwrap();
    sb.extract(&[Item::File("f", b"mine")], 0).unwrap();
    assert!(!sb.dest().join("f").symlink_metadata().unwrap().is_symlink());
    assert_eq!(std::fs::read(sb.dest().join("f")).unwrap(), b"mine");
    sb.assert_outside_untouched();
}

#[cfg(unix)]
#[test]
fn keeps_links_inside_the_tree() {
    let sb = Sandbox::new();
    sb.extract(
        &[
            Item::File("GE-Proton/files/lib64/libfoo.so", b"so"),
            Item::Symlink("GE-Proton/files/lib", "lib64"),
            Item::File("GE-Proton/files/bin/wine", b"elf"),
            Item::Symlink("GE-Proton/files/bin/wine64", "wine"),
            Item::Symlink("GE-Proton/files/bin/libfoo.so", "../lib/libfoo.so"),
            Item::HardLink(
                "GE-Proton/files/bin/wine-preloader",
                "GE-Proton/files/bin/wine",
            ),
            // A link may name a folder that comes later in the archive.
            Item::Symlink("GE-Proton/files/share/pfx/dosdevices/c:", "../drive_c"),
            Item::Dir("GE-Proton/files/share/pfx/drive_c"),
            Item::File("GE-Proton/files/share/pfx/drive_c/x.txt", b"c"),
        ],
        1,
    )
    .unwrap();
    let files = sb.dest().join("files");
    assert_eq!(std::fs::read(files.join("lib/libfoo.so")).unwrap(), b"so");
    assert_eq!(std::fs::read(files.join("bin/wine64")).unwrap(), b"elf");
    assert_eq!(std::fs::read(files.join("bin/libfoo.so")).unwrap(), b"so");
    assert_eq!(
        std::fs::read(files.join("bin/wine-preloader")).unwrap(),
        b"elf"
    );
    assert_eq!(
        std::fs::read(files.join("share/pfx/dosdevices/c:/x.txt")).unwrap(),
        b"c"
    );
    sb.assert_outside_untouched();
}

#[test]
fn checksum_parsing_is_exact() {
    let digest = "a".repeat(128);
    let other = "b".repeat(128);
    let text = format!("{other}  other.tar.gz\n{digest}  GE-Proton9-1.tar.gz\n");
    assert_eq!(
        parse_sha512sum(&text, "GE-Proton9-1.tar.gz"),
        Some(digest.clone())
    );
    assert_eq!(
        parse_sha512sum(&format!("{digest} *dir/x.tar.xz"), "x.tar.xz"),
        Some(digest.clone())
    );
    assert_eq!(
        parse_sha512sum(&digest.to_uppercase(), "x"),
        Some(digest.clone())
    );
    assert_eq!(parse_sha512sum("not a digest", "x"), None);
    assert_eq!(parse_sha512sum(&text, "missing.tar.gz"), None);
    assert!(checksum_matches(&digest, &digest.to_uppercase()));
    let longer = format!("{digest}{other}");
    assert!(!checksum_matches(&longer, &digest));
}

#[test]
fn sha256_checksum_files() {
    let digest = "c".repeat(64);
    let text = format!("{digest}  proton-EM-10.0-37-HDR.tar.xz\n");
    assert_eq!(
        parse_checksum(&text, "proton-EM-10.0-37-HDR.tar.xz", DigestKind::Sha256),
        Some(digest.clone())
    );
    // A SHA-256 line is no SHA-512 digest, and the other way round.
    assert_eq!(parse_sha512sum(&text, "proton-EM-10.0-37-HDR.tar.xz"), None);
    let long = format!("{}  x.tar.xz", "d".repeat(128));
    assert_eq!(parse_checksum(&long, "x.tar.xz", DigestKind::Sha256), None);
    assert_eq!(
        DigestKind::of_checksum_file("https://x/a.sha256sum"),
        Some(DigestKind::Sha256)
    );
    assert_eq!(
        DigestKind::of_checksum_file("a.sha512sum"),
        Some(DigestKind::Sha512)
    );
    assert_eq!(DigestKind::of_checksum_file("a.tar.xz"), None);
}

#[tokio::test]
async fn a_download_is_hashed_with_the_published_kind() {
    use std::io::Write as _;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        for _ in 0..2 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            let mut reply = Vec::new();
            write!(
                reply,
                "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello"
            )
            .unwrap();
            sock.write_all(&reply).await.unwrap();
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let progress: ProgressSink = std::sync::Arc::new(|_| {});
    let cancel = CancellationToken::new();
    let url = format!("http://{addr}/a.tar.xz");
    let got = download_hashed(
        &url,
        &dir.path().join("a"),
        &progress,
        &cancel,
        DigestKind::Sha256,
    )
    .await
    .unwrap();
    assert_eq!(got.digest_kind, DigestKind::Sha256);
    assert_eq!(got.digest, hex::encode(Sha256::digest(b"hello")));
    let got = download(&url, &dir.path().join("b"), &progress, &cancel)
        .await
        .unwrap();
    assert_eq!(got.digest, hex::encode(Sha512::digest(b"hello")));
}

#[test]
fn progress_math() {
    let p = transfer_progress(50, Some(100), Duration::from_secs(1));
    assert_eq!(p.percent, Some(50.0));
    assert_eq!(p.download_speed, Some(50));
    assert_eq!(p.eta_secs, Some(1));
    assert_eq!(
        transfer_progress(1, None, Duration::from_secs(1)).percent,
        None
    );
}

#[test]
fn detects_compression() {
    assert_eq!(detect_compression(&[0x1f, 0x8b, 8]), Compression::Gzip);
    assert_eq!(
        detect_compression(&[0xfd, b'7', b'z', b'X', b'Z', 0]),
        Compression::Xz
    );
    assert_eq!(
        detect_compression(&[0x28, 0xb5, 0x2f, 0xfd]),
        Compression::Zstd
    );
    assert_eq!(detect_compression(b"ustar"), Compression::None);
}
