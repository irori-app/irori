use super::*;
use irori_depot::test_server::{Resp, TestServer};
use sha2::{Digest as _, Sha256};
use std::io::Write as _;

fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut out);
        for (name, data) in entries {
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zip.start_file(*name, options).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }
    out.into_inner()
}

#[test]
fn names_the_build_for_the_computer() {
    assert_eq!(
        archive_name("x86_64"),
        Some("ffmpeg-master-latest-win64-lgpl.zip")
    );
    assert_eq!(
        archive_name("aarch64"),
        Some("ffmpeg-master-latest-winarm64-lgpl.zip")
    );
    assert_eq!(archive_name("x86"), None);
}

#[tokio::test]
async fn installs_only_a_build_matching_its_checksum() {
    let file = "ffmpeg-master-latest-win64-lgpl.zip";
    let archive = zip_bytes(&[
        ("ffmpeg-master-latest-win64-lgpl/LICENSE.txt", b"LGPL"),
        (
            "ffmpeg-master-latest-win64-lgpl/bin/ffmpeg.exe",
            b"MZ ffmpeg",
        ),
        (
            "ffmpeg-master-latest-win64-lgpl/bin/ffprobe.exe",
            b"MZ ffprobe",
        ),
        ("../../evil.exe", b"never written"),
    ]);
    let good = hex::encode(Sha256::digest(&archive));
    let sums =
        |digest: &str| format!("{}  other.zip\n{digest}  {file}\n", "0".repeat(64)).into_bytes();
    let (right, wrong) = (sums(&good), sums(&"a".repeat(64)));
    let server = {
        let archive = archive.clone();
        TestServer::start(move |req| match req.path.as_str() {
            "/good/checksums.sha256" => Resp {
                status: 200,
                body: right.clone(),
                ..Default::default()
            },
            "/bad/checksums.sha256" => Resp {
                status: 200,
                body: wrong.clone(),
                ..Default::default()
            },
            p if p.ends_with(file) => Resp {
                status: 200,
                body: archive.clone(),
                ..Default::default()
            },
            _ => Resp::status(404),
        })
    };
    let dir = tempfile::tempdir().unwrap();
    let cancel = CancellationToken::new();

    let err = install(&server.url("/bad"), file, dir.path(), &cancel)
        .await
        .unwrap_err();
    assert!(format!("{err:#}").contains("checksum"));
    assert!(!dir.path().join("ffmpeg.exe").exists());
    assert!(!dir.path().join(".download").exists());

    let program = install(&server.url("/good"), file, dir.path(), &cancel)
        .await
        .unwrap();
    assert_eq!(program, dir.path().join("ffmpeg.exe"));
    assert_eq!(std::fs::read(&program).unwrap(), b"MZ ffmpeg");
    // Only ffmpeg.exe comes out; the download is gone.
    let left: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, ["ffmpeg.exe"]);
    assert!(!dir.path().parent().unwrap().join("evil.exe").exists());

    let missing = install(&server.url("/good"), "other.zip", dir.path(), &cancel).await;
    assert!(missing.is_err());
}
