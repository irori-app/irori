//! Unpacking tar (any compression), zip and single gzip files into an empty
//! staging folder. Entries with absolute paths or `..` are refused, and
//! nothing is written through a link that leads outside the staging folder.
//! Blocking: call from `spawn_blocking`.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use anyhow::Result;
use irori_core::cmd_spec::CancellationToken;
use irori_depot::archive::{self, ArchiveFormat as DepotFormat, ExtractOptions, ExtractOutcome};
use irori_runtime::Cancelled;
use irori_runtime::download::{Compression, detect_compression};

use crate::model::ArchiveFormat;

/// The archive kind of `path`, from its name and first bytes.
pub(crate) fn detect(path: &Path) -> io::Result<ArchiveFormat> {
    let mut header = [0u8; 512];
    let n = File::open(path)?.read(&mut header)?;
    let header = &header[..n];
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if header.starts_with(b"PK\x03\x04") || header.starts_with(b"PK\x05\x06") {
        return Ok(ArchiveFormat::Zip);
    }
    let tar_name = [
        ".tar",
        ".tar.gz",
        ".tgz",
        ".tar.xz",
        ".txz",
        ".tar.lzma",
        ".tar.bz2",
        ".tbz2",
        ".tbz",
        ".tar.zst",
        ".tzst",
    ]
    .iter()
    .any(|ext| name.ends_with(ext));
    if tar_name || header.get(257..262) == Some(b"ustar") {
        return Ok(ArchiveFormat::Tar);
    }
    match detect_compression(header) {
        Compression::Gzip if name.ends_with(".gz") => Ok(ArchiveFormat::Gzip),
        Compression::None => {
            let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
            let format = match ext {
                "exe" | "msi" | "7z" | "rar" | "deb" | "cab" => ext,
                "appimage" => "AppImage",
                _ => "auto",
            };
            Ok(ArchiveFormat::External(format.into()))
        }
        _ => Ok(ArchiveFormat::Tar),
    }
}

/// Unpack a tarball (gzip, bzip2, xz, zstd or plain) into `dest`.
pub(crate) fn extract_tar(archive: &Path, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    let mut header = [0u8; 6];
    let n = File::open(archive).and_then(|mut f| f.read(&mut header))?;
    let compression = detect_compression(header.get(..n).unwrap_or_default());
    let opts = ExtractOptions {
        require_non_empty: true,
        normalize_unix_modes: false,
        ..Default::default()
    };
    match archive::extract(
        archive,
        Some(DepotFormat::Tar(compression)),
        dest,
        opts,
        cancel,
    )? {
        ExtractOutcome::Done => Ok(()),
        ExtractOutcome::Cancelled => Err(Cancelled.into()),
    }
}

/// Unpack a zip archive into `dest`.
pub(crate) fn extract_zip(archive: &Path, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    let opts = ExtractOptions {
        normalize_unix_modes: false,
        ..Default::default()
    };
    match archive::extract(archive, Some(DepotFormat::Zip), dest, opts, cancel)? {
        ExtractOutcome::Done => Ok(()),
        ExtractOutcome::Cancelled => Err(Cancelled.into()),
    }
}

/// Decompress one gzip file into `dest`, named without `.gz`.
pub(crate) fn gunzip(archive: &Path, dest: &Path) -> Result<()> {
    let _ = archive::gunzip_file(archive, dest, &CancellationToken::new())?;
    Ok(())
}

/// `path` itself, or the files matching its last component's `*`/`?`
/// pattern (sorted).
pub(crate) fn glob(path: &Path) -> Vec<PathBuf> {
    if path.exists() {
        return vec![path.to_path_buf()];
    }
    let (Some(dir), Some(pattern)) = (path.parent(), path.file_name().and_then(|n| n.to_str()))
    else {
        return Vec::new();
    };
    if !pattern.contains(['*', '?']) {
        return Vec::new();
    }
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .filter(|e| wildcard(pattern, &e.file_name().to_string_lossy()))
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// `*` and `?` matching.
fn wildcard(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut pi, mut ni, mut star, mut mark) = (0, 0, None, 0);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

/// The only entry of `dir`, when it is a folder (Lutris moves its contents
/// up).
pub(crate) fn single_folder(dir: &Path) -> Option<PathBuf> {
    let mut entries = std::fs::read_dir(dir).ok()?.filter_map(Result::ok);
    let first = entries.next()?;
    if entries.next().is_some() {
        return None;
    }
    let meta = std::fs::symlink_metadata(first.path()).ok()?;
    meta.is_dir().then(|| first.path())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;
    use std::io::Write as _;

    pub(crate) fn make_zip(path: &Path, files: &[(&str, &[u8])]) {
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, data) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    pub(crate) fn make_tar_gz(path: &Path, files: &[(&str, &[u8])]) {
        let enc = flate2::write::GzEncoder::new(File::create(path).unwrap(), Default::default());
        let mut tar = tar::Builder::new(enc);
        for (name, data) in files {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o755);
            h.set_cksum();
            tar.append_data(&mut h, name, *data).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
    }

    #[test]
    fn detects_formats() {
        let tmp = tempfile::tempdir().unwrap();
        let z = tmp.path().join("a.zip");
        make_zip(&z, &[("x", b"1")]);
        assert_eq!(detect(&z).unwrap(), ArchiveFormat::Zip);
        let t = tmp.path().join("a.bin");
        make_tar_gz(&t, &[("x", b"1")]);
        assert_eq!(detect(&t).unwrap(), ArchiveFormat::Tar);
        let e = tmp.path().join("setup.exe");
        fs::write(&e, b"MZ....").unwrap();
        assert_eq!(detect(&e).unwrap(), ArchiveFormat::External("exe".into()));
    }

    #[test]
    fn unpacks_zip_and_tar() {
        let tmp = tempfile::tempdir().unwrap();
        let z = tmp.path().join("a.zip");
        make_zip(&z, &[("dir/a.txt", b"zip"), ("b.txt", b"b")]);
        let out = tmp.path().join("z");
        extract_zip(&z, &out, &CancellationToken::new()).unwrap();
        assert_eq!(fs::read(out.join("dir/a.txt")).unwrap(), b"zip");
        let t = tmp.path().join("a.tar.gz");
        make_tar_gz(&t, &[("top/run.sh", b"#!/bin/sh")]);
        let out = tmp.path().join("t");
        extract_tar(&t, &out, &CancellationToken::new()).unwrap();
        assert_eq!(fs::read(out.join("top/run.sh")).unwrap(), b"#!/bin/sh");
    }

    #[test]
    fn refuses_escaping_tar_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path().join("evil.tar");
        // Write the header by hand: `tar::Builder` refuses `..` itself.
        let mut h = tar::Header::new_old();
        h.as_old_mut().name[..9].copy_from_slice(b"../escape");
        h.set_size(1);
        h.set_mode(0o644);
        h.set_cksum();
        let mut data = h.as_bytes().to_vec();
        data.extend_from_slice(b"x");
        data.resize(512 * 2, 0);
        data.extend_from_slice(&[0; 1024]);
        fs::write(&t, data).unwrap();
        let out = tmp.path().join("out");
        assert!(extract_tar(&t, &out, &CancellationToken::new()).is_err());
        assert!(!tmp.path().join("escape").exists());
    }

    #[test]
    fn wildcards_match() {
        assert!(wildcard("*.zip", "a.zip"));
        assert!(wildcard("data?.cab", "data1.cab"));
        assert!(!wildcard("*.zip", "a.rar"));
        assert!(wildcard("a*b*c", "aXXbYYc"));
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_tar_link_leading_out_of_the_tree() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("a.tar.gz");
        let enc = flate2::write::GzEncoder::new(
            File::create(&archive).unwrap(),
            flate2::Compression::fast(),
        );
        let mut tar = tar::Builder::new(enc);
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        header.set_mode(0o777);
        tar.append_link(&mut header, "a.txt.tmp", "/tmp/outside")
            .unwrap();
        tar.into_inner().unwrap().finish().unwrap();

        let dest = dir.path().join("out");
        let e = extract_tar(&archive, &dest, &CancellationToken::new()).unwrap_err();
        assert!(format!("{e:#}").contains("unsafe link"), "{e:#}");
    }

    #[cfg(unix)]
    #[test]
    fn a_tar_keeps_no_setuid_bit() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("a.tar.gz");
        let enc = flate2::write::GzEncoder::new(
            File::create(&archive).unwrap(),
            flate2::Compression::fast(),
        );
        let mut tar = tar::Builder::new(enc);
        let mut header = tar::Header::new_gnu();
        header.set_size(1);
        header.set_mode(0o4755);
        header.set_cksum();
        tar.append_data(&mut header, "prog", &b"x"[..]).unwrap();
        tar.into_inner().unwrap().finish().unwrap();

        let dest = dir.path().join("out");
        extract_tar(&archive, &dest, &CancellationToken::new()).unwrap();
        let mode = fs::metadata(dest.join("prog"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o7000, 0);
    }
}
