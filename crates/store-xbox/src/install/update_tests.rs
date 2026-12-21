#![expect(clippy::disallowed_methods, reason = "offline unit test HTTP client")]

use super::*;
#[test]
fn streaming_update_completed_never_skips_zero_length_or_oversized_replacements() {
    let root = tempfile::tempdir().unwrap();
    let files = HashMap::from([
        (
            "zero.bin".to_owned(),
            SegmentFile {
                offset: 0,
                length: 0,
                keep_encrypted: false,
                data_hashs: vec![],
            },
        ),
        (
            "short.bin".to_owned(),
            SegmentFile {
                offset: 4096,
                length: 3,
                keep_encrypted: false,
                data_hashs: vec![],
            },
        ),
    ]);
    fs::write(root.path().join("zero.bin"), b"must be emptied").unwrap();
    fs::write(root.path().join("short.bin"), b"new trailing old bytes").unwrap();
    let mut journal = resume::Journal::open(root.path(), "fixture", &files).unwrap();
    journal.checkpoint("short.bin", 3).unwrap();
    for name in ["zero.bin", "short.bin"] {
        assert!(!completed(&journal, root.path(), name, &files[name]));
    }
    fs::write(root.path().join("zero.bin"), []).unwrap();
    fs::write(root.path().join("short.bin"), b"new").unwrap();
    for name in ["zero.bin", "short.bin"] {
        assert!(completed(&journal, root.path(), name, &files[name]));
    }
}

#[test]
fn streaming_update_stages_and_commits_without_touching_old_file_until_ready() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("game.bin"), b"old valid file").unwrap();
    let stage = staging(root).unwrap();
    fs::write(stage.join("game.bin"), b"new valid file").unwrap();
    assert_eq!(fs::read(root.join("game.bin")).unwrap(), b"old valid file");
    commit(&stage, root, "game.bin").unwrap();
    assert!(crate::install::state::incomplete(root).unwrap());
    assert_eq!(fs::read(root.join("game.bin")).unwrap(), b"new valid file");
    assert!(!stage.join("game.bin").exists());
    assert!(commit(&stage, root, "../outside").is_err());
}

#[test]
fn streaming_update_recovery_rechecks_old_metadata_and_preserves_optional_placeholders() {
    let root = tempfile::tempdir().unwrap();
    let file = |length| SegmentFile {
        offset: 0,
        length,
        keep_encrypted: false,
        data_hashs: vec![[7; 20]; 2],
    };
    let files = HashMap::from([
        ("game.bin".to_owned(), file(8192)),
        ("optional.ucas".to_owned(), file(8192)),
    ]);
    fs::write(root.path().join("game.bin"), b"partly replaced game").unwrap();
    fs::write(root.path().join("optional.ucas"), []).unwrap();
    assert!(
        pending(root.path(), &files, &files, false)
            .unwrap()
            .is_empty()
    );
    begin(root.path(), &files, &[]).unwrap();
    let recovered = pending(root.path(), &files, &files, true).unwrap();
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].0, "game.bin");
    assert_eq!(
        fs::metadata(root.path().join("optional.ucas"))
            .unwrap()
            .len(),
        0
    );
    // A prior target may have deliberately replaced a full file with an
    // empty one. A newer target reverting to old metadata must repair it.
    fs::write(root.path().join("game.bin"), []).unwrap();
    let recovered = pending(root.path(), &files, &files, true).unwrap();
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].0, "game.bin");
    // A torn/old-format barrier has no trustworthy placeholder snapshot.
    fs::write(root.path().join(crate::install::state::INCOMPLETE), b"{").unwrap();
    assert_eq!(pending(root.path(), &files, &files, true).unwrap().len(), 2);
}

#[test]
fn streaming_update_interrupted_multifile_commit_remains_blocked_until_recovery_finishes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let files = HashMap::from([
        (
            "one.bin".to_owned(),
            SegmentFile {
                offset: 0,
                length: 3,
                keep_encrypted: false,
                data_hashs: vec![[7; 20]],
            },
        ),
        (
            "two.bin".to_owned(),
            SegmentFile {
                offset: 4096,
                length: 3,
                keep_encrypted: false,
                data_hashs: vec![[8; 20]],
            },
        ),
    ]);
    for name in files.keys() {
        fs::write(root.join(name), b"old").unwrap();
    }
    let final_path = root.join(".irori-xbox.msixvc");
    let cache = root.join(".irori-xbox-tmp.msixvc");
    fs::write(&final_path, b"old metadata").unwrap();
    let stage = staging(root).unwrap();
    let mut journal = resume::Journal::open(root, "new version", &files).unwrap();
    fs::write(stage.join("one.bin"), b"new").unwrap();
    commit(&stage, root, "one.bin").unwrap();
    journal.checkpoint("one.bin", 3).unwrap();
    drop(journal); // Model cancellation/restart after only the first replacement.
    assert_eq!(fs::read(root.join("one.bin")).unwrap(), b"new");
    assert_eq!(fs::read(root.join("two.bin")).unwrap(), b"old");
    assert!(crate::install::state::launch_guard(root).is_err());
    let reopened = resume::Journal::open(root, "new version", &files).unwrap();
    assert!(completed(&reopened, root, "one.bin", &files["one.bin"]));
    assert!(!completed(&reopened, root, "two.bin", &files["two.bin"]));
    fs::write(stage.join("two.bin"), b"new").unwrap();
    commit(&stage, root, "two.bin").unwrap();
    fs::write(&cache, b"new metadata").unwrap();
    crate::install::state::finish(root, &cache, &final_path).unwrap();
    assert!(crate::install::state::launch_guard(root).is_ok());
    assert_eq!(fs::read(root.join("two.bin")).unwrap(), b"new");
}
#[test]
fn streaming_update_rejects_symlinked_stage_and_commit_targets() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(other.path(), dir.path().join(".irori-xbox-update")).unwrap();
    assert!(staging(dir.path()).is_err());
    fs::remove_file(dir.path().join(".irori-xbox-update")).unwrap();
    let stage = staging(dir.path()).unwrap();
    fs::write(stage.join("game.bin"), b"new").unwrap();
    std::os::unix::fs::symlink(other.path().join("save.bin"), dir.path().join("game.bin")).unwrap();
    assert!(commit(&stage, dir.path(), "game.bin").is_err());
    assert!(stage.join("game.bin").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn streaming_update_reuses_complete_ciphertext_tail_on_initial_and_resumed_updates() {
    for offset in [0, PAGE_SIZE as u64] {
        let root = tempfile::tempdir().unwrap();
        let bytes = [vec![3u8; PAGE_SIZE], vec![7u8; PAGE_SIZE]].concat();
        let hashes = bytes
            .chunks_exact(PAGE_SIZE)
            .map(|page| {
                let digest = irori_msixvc::streaming::resume_digest(page);
                std::array::from_fn(|i| {
                    u8::from_str_radix(digest.get(i * 2..i * 2 + 2).unwrap(), 16).unwrap()
                })
            })
            .collect();
        let file = SegmentFile {
            offset: 0,
            length: 5000,
            keep_encrypted: true,
            data_hashs: hashes,
        };
        let installed = root.path().join("installed.exe");
        fs::write(&installed, &bytes).unwrap();
        let mut header = vec![0u8; 0x3000];
        header[512..520].copy_from_slice(b"msft-xvd");
        header[528..536].copy_from_slice(&116444736000000000u64.to_le_bytes());
        header[652..656].copy_from_slice(&4u32.to_le_bytes());
        let xvd = XvdFile::parse(&mut std::io::Cursor::new(header))
            .await
            .unwrap();
        let target = root.path().join("staged.exe");
        let mut out = tokio::fs::File::create(&target).await.unwrap();
        out.write_all(&bytes[..offset as usize]).await.unwrap();
        let (_sender, pause) = watch::channel(false);
        let (tx, _rx) = tokio::sync::mpsc::channel(16);
        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            transfer(
                &xvd,
                &reqwest::Client::new(),
                "http://127.0.0.1:9/must-not-download",
                &installed,
                Some(&file),
                &file,
                &mut out,
                [0; 32],
                offset,
                pause,
                4,
                &tx,
                |_| Ok(()),
            ),
        )
        .await
        .unwrap()
        .unwrap();
        out.flush().await.unwrap();
        assert_eq!(
            fs::read(&target).unwrap(),
            bytes,
            "the physical ciphertext tail must not be truncated to 5000 logical bytes"
        );
        assert_eq!(fs::read(&installed).unwrap(), bytes);
    }
}
#[test]
fn streaming_update_space_uses_largest_staged_file_not_sum_of_replacements() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let stage = staging(root).unwrap();
    let files = HashMap::from([
        (
            "a".into(),
            SegmentFile {
                offset: 0,
                length: 8192,
                keep_encrypted: false,
                data_hashs: vec![],
            },
        ),
        (
            "b".into(),
            SegmentFile {
                offset: 0,
                length: 8192,
                keep_encrypted: false,
                data_hashs: vec![],
            },
        ),
    ]);
    for name in files.keys() {
        fs::write(root.join(name), vec![1; 8192]).unwrap();
    }
    let journal = resume::Journal::open(&stage, "test", &files).unwrap();
    let unallocated: u64 = files
        .keys()
        .map(|name| {
            use std::os::unix::fs::MetadataExt;
            let allocated = fs::metadata(root.join(name)).unwrap().blocks() * 512;
            8192u64.saturating_sub(allocated)
        })
        .sum();
    assert_eq!(
        required_space(root, files.iter(), &journal).unwrap(),
        unallocated + 8192 + 64 * 1024 * 1024
    );
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn streaming_update_reuses_relocated_pages_and_downloads_modified_or_corrupt_pages_only() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    for (corrupt, initial) in [(false, 0usize), (true, 0), (false, PAGE_SIZE)] {
        let dir = tempfile::tempdir().unwrap();
        let original = [
            vec![1u8; PAGE_SIZE],
            vec![2u8; PAGE_SIZE],
            vec![3u8; PAGE_SIZE],
        ]
        .concat();
        let remote = [
            vec![2u8; PAGE_SIZE],
            vec![7u8; PAGE_SIZE],
            vec![1u8; PAGE_SIZE],
        ]
        .concat();
        let hash = |page: &[u8]| {
            let h = irori_msixvc::streaming::resume_digest(page);
            std::array::from_fn(|i| {
                u8::from_str_radix(h.get(i * 2..i * 2 + 2).unwrap(), 16).unwrap()
            })
        };
        let old = SegmentFile {
            offset: 0,
            length: original.len() as u64,
            keep_encrypted: false,
            data_hashs: original.chunks_exact(PAGE_SIZE).map(hash).collect(),
        };
        let file = SegmentFile {
            offset: 0,
            length: remote.len() as u64,
            keep_encrypted: false,
            data_hashs: remote.chunks_exact(PAGE_SIZE).map(hash).collect(),
        };
        let mut local = original.clone();
        if corrupt {
            local[PAGE_SIZE + 100] ^= 1;
        }
        let installed = dir.path().join("old.bin");
        fs::write(&installed, &local).unwrap();
        // Minimal unencrypted XVD header, no services, keys or game data.
        let mut header = vec![0u8; 0x3000];
        header[512..520].copy_from_slice(b"msft-xvd");
        header[528..536].copy_from_slice(&116444736000000000u64.to_le_bytes());
        header[652..656].copy_from_slice(&4u32.to_le_bytes());
        let xvd = XvdFile::parse(&mut std::io::Cursor::new(header))
            .await
            .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let expected_start = if corrupt { 0 } else { PAGE_SIZE };
        let expected_end = PAGE_SIZE * 2 - 1;
        let body = remote.clone();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = vec![];
            while !request.ends_with(b"\r\n\r\n") {
                request.push(socket.read_u8().await.unwrap());
                assert!(request.len() < 8192);
            }
            assert!(
                String::from_utf8(request)
                    .unwrap()
                    .to_lowercase()
                    .contains(&format!("range: bytes={expected_start}-{expected_end}\r\n"))
            );
            socket.write_all(format!("HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {expected_start}-{expected_end}/{}\r\nConnection: close\r\n\r\n",expected_end-expected_start+1,body.len()).as_bytes()).await.unwrap();
            socket
                .write_all(&body[expected_start..=expected_end])
                .await
                .unwrap();
        });
        let output = dir.path().join("new.bin");
        let mut out = tokio::fs::File::create(&output).await.unwrap();
        out.write_all(&remote[..initial]).await.unwrap();
        let (_control, pause) = watch::channel(false);
        let (tx, mut rx) = tokio::sync::mpsc::channel(64);
        let mut positions = vec![];
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            transfer(
                &xvd,
                &reqwest::Client::new(),
                &format!("http://{address}/fixture"),
                &installed,
                Some(&old),
                &file,
                &mut out,
                [0; 32],
                initial as u64,
                pause,
                4,
                &tx,
                |n| {
                    positions.push(n);
                    Ok(())
                },
            ),
        )
        .await
        .unwrap()
        .unwrap();
        out.flush().await.unwrap();
        server.await.unwrap();
        assert_eq!(fs::read(&output).unwrap(), remote);
        assert_eq!(fs::read(&installed).unwrap(), local);
        let (mut network, mut reused) = (0, 0);
        drop(tx);
        while let Some(event) = rx.recv().await {
            if let ProgressEvent::Traffic {
                network: n,
                reused: r,
            } = event
            {
                network += n;
                reused += r;
            }
        }
        assert_eq!(network, (expected_end - expected_start + 1) as u64);
        assert_eq!(network + reused, (remote.len() - initial) as u64);
    }
}
