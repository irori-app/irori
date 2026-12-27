use super::*;
use irori_depot::test_server::{Resp, TestServer};
use sha2::{Digest as _, Sha256};

#[cfg(unix)]
fn probe(exe: &str, os: Os) -> Probe<'_> {
    Probe {
        exe: Path::new(exe),
        os,
        appimage: None,
        appdir: None,
        setup: false,
        portable: false,
    }
}

// The probes are Unix paths, which Windows reads differently.
#[cfg(unix)]
#[test]
fn layouts_follow_how_irori_was_unpacked() {
    assert_eq!(
        layout(&probe("/home/a/Irori/irori", Os::Linux)),
        Some(Layout::Tarball {
            dir: "/home/a/Irori".into()
        })
    );
    let appimage = Path::new("/home/a/Apps/Irori.AppImage");
    assert_eq!(
        layout(&Probe {
            appimage: Some(appimage),
            appdir: Some(Path::new("/tmp/.mount_IroriX")),
            ..probe("/tmp/.mount_IroriX/usr/bin/irori", Os::Linux)
        }),
        Some(Layout::AppImage {
            file: appimage.into()
        })
    );
    assert_eq!(
        layout(&probe(
            "/Applications/Irori.app/Contents/MacOS/irori",
            Os::Mac
        )),
        Some(Layout::MacApp {
            bundle: "/Applications/Irori.app".into()
        })
    );
    assert_eq!(layout(&probe("/opt/irori/irori", Os::Mac)), None);
    let windows = |setup, portable| {
        layout(&Probe {
            setup,
            portable,
            ..probe("/c/Irori/irori.exe", Os::Windows)
        })
    };
    assert!(matches!(
        windows(true, false),
        Some(Layout::WindowsSetup { .. })
    ));
    assert!(matches!(
        windows(false, true),
        Some(Layout::WindowsPortable { .. })
    ));
    assert!(matches!(
        windows(false, false),
        Some(Layout::WindowsZip { .. })
    ));
}

#[cfg(unix)]
#[test]
fn ignores_inherited_appimage_outside_appdir() {
    let parent_appimage = Path::new("/opt/antigravity/Antigravity.AppImage");
    // Inherited $APPIMAGE with no $APPDIR must not hijack a tarball install.
    assert_eq!(
        layout(&Probe {
            appimage: Some(parent_appimage),
            appdir: None,
            ..probe("/tmp/irori/bin/irori", Os::Linux)
        }),
        Some(Layout::Tarball {
            dir: "/tmp/irori/bin".into()
        })
    );
    // Inherited $APPIMAGE + $APPDIR from a parent AppImage mount whose exe
    // is outside $APPDIR must also resolve to Tarball.
    assert_eq!(
        layout(&Probe {
            appimage: Some(parent_appimage),
            appdir: Some(Path::new("/tmp/.mount_Antigravity")),
            ..probe("/tmp/irori/bin/irori", Os::Linux)
        }),
        Some(Layout::Tarball {
            dir: "/tmp/irori/bin".into()
        })
    );
    // Empty, root, relative, or traversal $APPDIR must never match.
    for bad_dir in ["", "/", "relative/mount", "/tmp/.."] {
        assert_eq!(
            layout(&Probe {
                appimage: Some(parent_appimage),
                appdir: Some(Path::new(bad_dir)),
                ..probe("/tmp/irori/bin/irori", Os::Linux)
            }),
            Some(Layout::Tarball {
                dir: "/tmp/irori/bin".into()
            })
        );
    }
    // Traversal $APPDIR even when exe has the same literal prefix must not match.
    assert_eq!(
        layout(&Probe {
            appimage: Some(parent_appimage),
            appdir: Some(Path::new("/tmp/..")),
            ..probe("/tmp/../usr/bin/irori", Os::Linux)
        }),
        Some(Layout::Tarball {
            dir: "/tmp/../usr/bin".into()
        })
    );
    // Genuine AppImage mount running its own binary inside $APPDIR.
    let irori_appimage = Path::new("/home/a/Apps/Irori.AppImage");
    assert_eq!(
        layout(&Probe {
            appimage: Some(irori_appimage),
            appdir: Some(Path::new("/tmp/.mount_Irori123")),
            ..probe("/tmp/.mount_Irori123/usr/bin/irori", Os::Linux)
        }),
        Some(Layout::AppImage {
            file: irori_appimage.into()
        })
    );
}

#[cfg(target_os = "linux")]
#[test]
fn detect_returns_tarball_when_exe_is_outside_appdir() {
    assert!(
        matches!(detect(), Some(Layout::Tarball { .. })),
        "detect() must resolve to Tarball when current_exe is outside any AppImage $APPDIR"
    );
}

#[test]
fn assets_are_named_as_the_release_names_them() {
    let dir = PathBuf::from("/x");
    let asset = |l: Layout, arch| l.asset("1.4.0", arch).unwrap();
    assert_eq!(
        asset(Layout::Tarball { dir: dir.clone() }, "x86_64"),
        "Irori-1.4.0-linux.tar.gz"
    );
    assert_eq!(
        asset(Layout::Tarball { dir: dir.clone() }, "aarch64"),
        "Irori-1.4.0-linux-arm64.tar.gz"
    );
    assert_eq!(
        asset(Layout::AppImage { file: dir.clone() }, "aarch64"),
        "Irori-1.4.0-aarch64.AppImage"
    );
    assert_eq!(
        asset(
            Layout::MacApp {
                bundle: dir.clone()
            },
            "aarch64"
        ),
        "Irori-1.4.0-macos-arm64.zip"
    );
    assert_eq!(
        asset(Layout::WindowsPortable { dir: dir.clone() }, "x86_64"),
        "Irori-1.4.0-windows-portable.zip"
    );
    assert_eq!(
        asset(Layout::WindowsSetup { dir: dir.clone() }, "aarch64"),
        "Irori-1.4.0-windows-arm64-setup.exe"
    );
    assert_eq!(Layout::WindowsZip { dir }.asset("1.4.0", "riscv64"), None);
}

/// Installing depends on the release publishing `SHA256SUMS` over every
/// package, under the names [`Layout::asset`] asks for.
#[test]
fn the_release_publishes_checksums_of_every_package() {
    let workflow = include_str!("../../../../.github/workflows/release.yml");
    assert!(workflow.contains("sha256sum -- * > SHA256SUMS"));
    for name in [
        "Irori-$VERSION-linux.tar.gz",
        "Irori-$VERSION-linux-arm64.tar.gz",
        "Irori-$VERSION-x86_64.AppImage",
        "Irori-$VERSION-aarch64.AppImage",
        "Irori-$VERSION-windows.zip",
        "Irori-$VERSION-windows-portable.zip",
        "Irori-$VERSION-windows-setup.exe",
        "Irori-$VERSION-windows-arm64.zip",
        "Irori-$VERSION-windows-arm64-portable.zip",
        "Irori-$VERSION-windows-arm64-setup.exe",
    ] {
        assert!(
            workflow.contains(name),
            "{name} isn't required by the release"
        );
    }
    // The macOS zips are among the release's files, which the checksums
    // cover whole.
    assert!(workflow.contains("macos-*"));
    let package = include_str!("../../../../packaging/package.py");
    assert!(package.contains(r#"f"Irori-{version}-macos-{arch}.zip""#));
}

#[test]
fn checksums_are_found_by_exact_name_only() {
    let a = "a".repeat(64);
    let b = "B".repeat(64);
    let sums = format!("{a}  Irori-1.4.0-linux.tar.gz\n{b} *Irori-1.4.0-windows.zip\nshort  x\n");
    assert_eq!(
        expected_digest(&sums, "Irori-1.4.0-linux.tar.gz"),
        Some(a.clone())
    );
    assert_eq!(
        expected_digest(&sums, "Irori-1.4.0-windows.zip"),
        Some(b.to_lowercase())
    );
    assert_eq!(expected_digest(&sums, "Irori-1.4.0-linux"), None);
    assert_eq!(expected_digest(&sums, "x"), None);
    // A lone digest never stands in for a missing name.
    assert_eq!(expected_digest(&format!("{a}\n"), "anything"), None);
}

#[test]
fn team_identifiers_are_read_from_codesign() {
    let signed = "Executable=/A\nIdentifier=app.irori.Irori\nTeamIdentifier=ABCDE12345\n";
    assert_eq!(team_identifier(signed), Some("ABCDE12345".into()));
    assert_eq!(team_identifier("TeamIdentifier=not set\n"), None);
    assert_eq!(team_identifier(""), None);
}

fn release(assets: &[(&str, &str, Option<&str>)]) -> GhRelease {
    GhRelease {
        tag_name: "v1.4.0".into(),
        draft: false,
        prerelease: false,
        assets: assets
            .iter()
            .map(|(name, url, digest)| GhAsset {
                name: (*name).into(),
                browser_download_url: (*url).into(),
                digest: digest.map(str::to_string),
            })
            .collect(),
    }
}

#[test]
fn releases_without_checksums_or_off_github_are_refused() {
    let base = "https://github.com/irori-app/irori/releases/download/v1.4.0/";
    let asset = "Irori-1.4.0-linux.tar.gz";
    let good = release(&[
        (asset, &format!("{base}{asset}"), Some("sha256:ABC")),
        (SUMS, &format!("{base}{SUMS}"), None),
    ]);
    let picked = pick(&good, "1.4.0", asset, DOWNLOADS).unwrap();
    assert_eq!(picked.github_digest.as_deref(), Some("abc"));
    let no_sums = release(&[(asset, &format!("{base}{asset}"), None)]);
    let e = pick(&no_sums, "1.4.0", asset, DOWNLOADS).unwrap_err();
    assert!(format!("{e:#}").contains("no checksums"));
    let elsewhere = release(&[
        (asset, "https://example.com/x", None),
        (SUMS, &format!("{base}{SUMS}"), None),
    ]);
    assert!(pick(&elsewhere, "1.4.0", asset, DOWNLOADS).is_err());
    assert!(pick(&good, "1.5.0", asset, DOWNLOADS).is_err());
    let mut draft = good.clone();
    draft.draft = true;
    assert!(pick(&draft, "1.4.0", asset, DOWNLOADS).is_err());
}

pub(super) fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn swaps_keep_the_old_files_and_roll_back() {
    let dir = tempfile::tempdir().unwrap();
    let install = dir.path().join("Irori");
    let stage = install.join(STAGE_DIR).join("1.4.0/files");
    write(&install.join("irori"), "old irori");
    write(&install.join("irori-sign-in"), "old sign-in");
    write(&stage.join("irori"), "new irori");
    write(&stage.join("irori-sign-in"), "new sign-in");
    let swaps = program_swaps(&stage, &install, &["irori", "irori-sign-in"], "irori").unwrap();
    assert_eq!(swaps.len(), 2);
    apply(&swaps).unwrap();
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap();
    assert_eq!(read(install.join("irori")), "new irori");
    assert_eq!(read(install.join("irori.irori-old")), "old irori");
    assert_eq!(read(install.join("irori-sign-in")), "new sign-in");
    roll_back(&swaps);
    assert_eq!(read(install.join("irori")), "old irori");
    assert_eq!(read(install.join("irori-sign-in")), "old sign-in");
    assert!(!install.join("irori.irori-old").exists());
}

#[test]
fn a_failed_swap_leaves_the_install_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let install = dir.path().join("Irori");
    let stage = install.join(STAGE_DIR).join("files");
    write(&install.join("irori"), "old irori");
    write(&install.join("irori-sign-in"), "old sign-in");
    write(&stage.join("irori"), "new irori");
    let swaps = vec![
        Swap {
            new: stage.join("irori"),
            target: install.join("irori"),
        },
        // Its new file is missing: the second step fails.
        Swap {
            new: stage.join("irori-sign-in"),
            target: install.join("irori-sign-in"),
        },
    ];
    assert!(apply(&swaps).is_err());
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap();
    assert_eq!(read(install.join("irori")), "old irori");
    assert_eq!(read(install.join("irori-sign-in")), "old sign-in");
}

#[test]
fn only_programs_the_install_has_are_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let install = dir.path().join("bin");
    let out = dir.path().join("out");
    write(&install.join("irori"), "old");
    write(&out.join("irori"), "new");
    write(&out.join("irori-sign-in"), "new");
    let swaps = program_swaps(&out, &install, &["irori", "irori-sign-in"], "irori").unwrap();
    assert_eq!(swaps.len(), 1);
    assert!(program_swaps(&out, &install, &["irori.exe"], "irori.exe").is_err());
}

#[test]
fn installs_missing_ext_host_and_rolls_back_cleanly() {
    let dir = tempfile::tempdir().unwrap();

    // Linux tarball: older install has only `irori`, update adds `irori-ext-host`
    // while keeping optional `irori-sign-in` skipped when absent.
    let install = dir.path().join("linux");
    let out = dir.path().join("linux-stage");
    write(&install.join("irori"), "old irori");
    write(&out.join("irori"), "new irori");
    write(&out.join("irori-sign-in"), "new sign-in");
    write(&out.join("irori-ext-host"), "new ext-host");

    let swaps = program_swaps(
        &out,
        &install,
        &["irori", "irori-sign-in", "irori-ext-host"],
        "irori",
    )
    .unwrap();
    let targets: Vec<_> = swaps
        .iter()
        .map(|s| s.target.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(targets, vec!["irori", "irori-ext-host"]);

    apply(&swaps).unwrap();
    assert_eq!(
        std::fs::read_to_string(install.join("irori")).unwrap(),
        "new irori"
    );
    assert_eq!(
        std::fs::read_to_string(install.join("irori-ext-host")).unwrap(),
        "new ext-host"
    );
    assert!(!install.join("irori-sign-in").exists());

    // Rollback restores old `irori` and removes newly added `irori-ext-host`.
    roll_back(&swaps);
    assert_eq!(
        std::fs::read_to_string(install.join("irori")).unwrap(),
        "old irori"
    );
    assert!(!install.join("irori-ext-host").exists());

    // Windows zip / portable: installs missing `irori-ext-host.exe` too.
    let win_install = dir.path().join("win");
    let win_out = dir.path().join("win-stage");
    write(&win_install.join("irori.exe"), "old");
    write(&win_out.join("irori.exe"), "new");
    write(&win_out.join("irori-ext-host.exe"), "new host");
    let win_swaps = program_swaps(
        &win_out,
        &win_install,
        &["irori.exe", "irori-ext-host.exe"],
        "irori.exe",
    )
    .unwrap();
    assert_eq!(win_swaps.len(), 2);
    apply(&win_swaps).unwrap();
    assert_eq!(
        std::fs::read_to_string(win_install.join("irori-ext-host.exe")).unwrap(),
        "new host"
    );
}

pub(super) fn tarball(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let gz = flate2::write::GzEncoder::new(&mut out, flate2::Compression::fast());
        let mut tar = tar::Builder::new(gz);
        for (name, data) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            tar.append_data(&mut header, name, *data).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
    }
    out
}

#[test]
fn the_tarball_gives_up_only_its_programs() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("a.tar.gz");
    std::fs::write(
        &archive,
        tarball(&[
            ("Irori/irori", b"new"),
            ("Irori/LICENSE", b"text"),
            ("Irori/sub/irori-sign-in", b"elsewhere"),
            ("Other/irori-sign-in", b"elsewhere"),
        ]),
    )
    .unwrap();
    let out = dir.path().join("out");
    extract_tar_programs(&archive, &out, &["irori", "irori-sign-in"]).unwrap();
    assert_eq!(std::fs::read(out.join("irori")).unwrap(), b"new");
    assert!(!out.join("irori-sign-in").exists());
    assert!(!out.join("LICENSE").exists());
}

#[test]
fn the_windows_zip_gives_up_its_programs_and_libraries() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("a.zip");
    {
        let file = std::fs::File::create(&archive).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        for (name, data) in [
            ("Irori/irori.exe", "exe"),
            ("Irori/vcruntime140.dll", "dll"),
            ("Irori/install.ps1", "script"),
            ("Irori/../evil.exe", "no"),
            ("Elsewhere/irori.exe", "no"),
        ] {
            zip.start_file(name, options).unwrap();
            std::io::Write::write_all(&mut zip, data.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }
    let out = dir.path().join("out");
    let mut names = extract_zip_programs(&archive, &out).unwrap();
    names.sort();
    assert_eq!(names, vec!["irori.exe", "vcruntime140.dll"]);
    assert!(!dir.path().join("evil.exe").exists());
}

fn sha256(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn bytes(body: Vec<u8>) -> Resp {
    Resp {
        status: 200,
        body,
        ..Default::default()
    }
}

/// A stand-in for GitHub serving release 1.4.0's tarball and checksums.
fn release_server(package: Vec<u8>, listed: String, github: Option<String>) -> TestServer {
    let asset = "Irori-1.4.0-linux.tar.gz";
    TestServer::start(move |req| {
        let base = format!(
            "http://{}/download/",
            req.header("host").unwrap_or_default()
        );
        match req.path.as_str() {
            "/tag/v1.4.0" => Resp::json(serde_json::json!({
                "tag_name": "v1.4.0",
                "assets": [
                    {"name": asset, "browser_download_url": format!("{base}{asset}"),
                     "digest": github.as_ref().map(|d| format!("sha256:{d}"))},
                    {"name": SUMS, "browser_download_url": format!("{base}{SUMS}")},
                ]
            })),
            "/download/SHA256SUMS" => bytes(format!("{listed}  {asset}\n").into_bytes()),
            "/download/Irori-1.4.0-linux.tar.gz" => bytes(package.clone()),
            _ => Resp::status(404),
        }
    })
}

async fn stage_from(server: &TestServer, layout: &Layout) -> Result<Staged> {
    let source = Source {
        release_by_tag: server.url("/tag/v"),
        downloads: server.url("/download/"),
    };
    stage(
        &source,
        layout,
        "1.3.0",
        "1.4.0",
        "x86_64",
        &irori_core::install::ignore_progress(),
        &CancellationToken::new(),
    )
    .await
}

#[tokio::test]
async fn a_checked_download_is_staged_beside_the_install() {
    let dir = tempfile::tempdir().unwrap();
    let install = dir.path().join("Irori");
    write(&install.join("irori"), "old");
    let layout = Layout::Tarball {
        dir: install.clone(),
    };
    let package = tarball(&[("Irori/irori", b"new irori")]);
    let digest = sha256(&package);
    let server = release_server(package, digest.clone(), Some(digest));
    let staged = stage_from(&server, &layout).await.unwrap();
    assert_eq!(staged.from, "1.3.0");
    assert_eq!(staged.swaps.len(), 1);
    let read = |p: &Path| std::fs::read_to_string(p).unwrap();
    assert_eq!(read(&staged.swaps[0].new), "new irori");
    // The install itself is untouched until the restart.
    assert_eq!(read(&install.join("irori")), "old");
    apply(&staged.swaps).unwrap();
    assert_eq!(read(&install.join("irori")), "new irori");
}

#[tokio::test]
async fn a_download_that_doesnt_match_is_thrown_away() {
    let dir = tempfile::tempdir().unwrap();
    let install = dir.path().join("Irori");
    write(&install.join("irori"), "old");
    let layout = Layout::Tarball {
        dir: install.clone(),
    };
    let server = release_server(b"tampered".to_vec(), "0".repeat(64), None);
    let e = stage_from(&server, &layout).await.unwrap_err();
    assert!(format!("{e:#}").contains("doesn't match"));
    assert!(!install.join(STAGE_DIR).exists());
    assert_eq!(
        std::fs::read_to_string(install.join("irori")).unwrap(),
        "old"
    );

    // Checksums that disagree with GitHub's own digest stop it before
    // anything is downloaded.
    let package = tarball(&[("Irori/irori", b"new irori")]);
    let server = release_server(package.clone(), sha256(&package), Some("1".repeat(64)));
    let e = stage_from(&server, &layout).await.unwrap_err();
    assert!(format!("{e:#}").contains("disagree"));
    assert!(!install.join(STAGE_DIR).exists());
}

#[tokio::test]
async fn formats_rate_limit_and_not_found_errors_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::Tarball {
        dir: dir.path().join("Irori"),
    };

    let reset = irori_core::util::unix_now() + 245;
    let rate_limited = TestServer::start(move |_| Resp {
        status: 403,
        headers: vec![
            ("x-ratelimit-remaining".into(), "0".into()),
            ("x-ratelimit-reset".into(), reset.to_string()),
        ],
        ..Default::default()
    });
    let err = stage_from(&rate_limited, &layout).await.unwrap_err();
    let text = format!("{err:#}");
    assert!(
        text.contains("GitHub's rate limit was reached") && text.contains("minutes"),
        "unexpected rate limit message: {text}"
    );
    assert!(
        !text.contains("http://") && !text.contains("https://"),
        "error must not leak raw request URL: {text}"
    );

    let rate_limited_no_reset = TestServer::start(|_| Resp {
        status: 403,
        headers: vec![("x-ratelimit-remaining".into(), "0".into())],
        ..Default::default()
    });
    let err = stage_from(&rate_limited_no_reset, &layout)
        .await
        .unwrap_err();
    assert_eq!(
        format!("{err:#}"),
        "GitHub's rate limit was reached. Try again later, or download it from the release page."
    );

    let too_many = TestServer::start(|_| Resp {
        status: 429,
        headers: vec![("retry-after".into(), "120".into())],
        ..Default::default()
    });
    let err = stage_from(&too_many, &layout).await.unwrap_err();
    assert_eq!(
        format!("{err:#}"),
        "GitHub's rate limit was reached. Try again in about 2 minutes, or download it from the release page."
    );

    let missing = TestServer::start(|_| Resp::status(404));
    let err = stage_from(&missing, &layout).await.unwrap_err();
    assert_eq!(format!("{err:#}"), "Release v1.4.0 was not found on GitHub");

    let server_error = TestServer::start(|_| Resp::status(502));
    let err = stage_from(&server_error, &layout).await.unwrap_err();
    assert_eq!(format!("{err:#}"), "GitHub returned HTTP 502");

    // Secondary HTTP errors during SHA256SUMS and package download must
    // also stay clean without leaking raw reqwest URLs.
    let asset = "Irori-1.4.0-linux.tar.gz";
    let digest = "a".repeat(64);
    let sums_forbidden = TestServer::start(move |req| {
        let base = format!(
            "http://{}/download/",
            req.header("host").unwrap_or_default()
        );
        match req.path.as_str() {
            "/tag/v1.4.0" => Resp::json(serde_json::json!({
                "tag_name": "v1.4.0",
                "assets": [
                    {"name": asset, "browser_download_url": format!("{base}{asset}")},
                    {"name": SUMS, "browser_download_url": format!("{base}{SUMS}")},
                ]
            })),
            "/download/SHA256SUMS" => Resp {
                status: 403,
                headers: vec![("x-ratelimit-remaining".into(), "0".into())],
                ..Default::default()
            },
            _ => Resp::status(404),
        }
    });
    let err = stage_from(&sums_forbidden, &layout).await.unwrap_err();
    let text = format!("{err:#}");
    assert_eq!(
        text,
        "GitHub's rate limit was reached. Try again later, or download it from the release page."
    );
    assert!(!text.contains("http://") && !text.contains("https://"));

    let package_missing = TestServer::start(move |req| {
        let base = format!(
            "http://{}/download/",
            req.header("host").unwrap_or_default()
        );
        match req.path.as_str() {
            "/tag/v1.4.0" => Resp::json(serde_json::json!({
                "tag_name": "v1.4.0",
                "assets": [
                    {"name": asset, "browser_download_url": format!("{base}{asset}")},
                    {"name": SUMS, "browser_download_url": format!("{base}{SUMS}")},
                ]
            })),
            "/download/SHA256SUMS" => bytes(format!("{digest}  {asset}\n").into_bytes()),
            "/download/Irori-1.4.0-linux.tar.gz" => Resp::status(404),
            _ => Resp::status(404),
        }
    });
    let err = stage_from(&package_missing, &layout).await.unwrap_err();
    let text = format!("{err:#}");
    assert_eq!(text, "The update package wasn't found on GitHub");
    assert!(!text.contains("http://") && !text.contains("https://"));
}

#[cfg(unix)]
#[test]
fn wait_until_gone_and_starts_well_track_child_lifecycle() {
    let mut short = std::process::Command::new("sh")
        .args(["-c", "sleep 0.05"])
        .spawn()
        .unwrap();
    let short_pid = short.id();
    let reaper = std::thread::spawn(move || {
        let _ = short.wait();
    });
    let started = Instant::now();
    assert!(wait_until_gone(short_pid, Duration::from_secs(5)));
    let _ = reaper.join();
    assert!(started.elapsed() < Duration::from_secs(1));

    let mut lingering = std::process::Command::new("sh")
        .args(["-c", "sleep 10"])
        .spawn()
        .unwrap();
    assert!(!wait_until_gone(lingering.id(), Duration::from_millis(40)));
    let _ = lingering.kill();
    let _ = lingering.wait();

    let crashing = std::process::Command::new("sh")
        .args(["-c", "exit 1"])
        .spawn()
        .unwrap();
    assert!(!starts_well(crashing, Duration::from_secs(2)));

    let handover = std::process::Command::new("sh")
        .args(["-c", "exit 0"])
        .spawn()
        .unwrap();
    assert!(starts_well(handover, Duration::from_secs(2)));

    let mut healthy = std::process::Command::new("sh")
        .args(["-c", "sleep 10"])
        .spawn()
        .unwrap();
    let healthy_pid = healthy.id();
    let copy = std::process::Command::new("sh")
        .args(["-c", "sleep 0.2"])
        .spawn()
        .unwrap();
    assert!(starts_well(copy, Duration::from_millis(50)));
    let _ = healthy.kill();
    let _ = healthy.wait();
    assert!(wait_until_gone(healthy_pid, Duration::from_secs(1)));
}

#[cfg(unix)]
#[test]
fn wait_until_gone_poll_recognizes_zombie_reaped_and_running() {
    // Unreaped child exits into zombie state: poll fallback must treat it as gone.
    let mut zombie = std::process::Command::new("sh")
        .args(["-c", "sleep 0.05"])
        .spawn()
        .unwrap();
    let started = Instant::now();
    assert!(wait_until_gone_poll(zombie.id(), Duration::from_secs(2)));
    let _ = zombie.wait();
    assert!(started.elapsed() < Duration::from_secs(1));

    let mut running = std::process::Command::new("sh")
        .args(["-c", "sleep 10"])
        .spawn()
        .unwrap();
    let pid = running.id();
    assert!(!wait_until_gone_poll(pid, Duration::from_millis(40)));
    let _ = running.kill();
    let _ = running.wait();
    assert!(wait_until_gone_poll(pid, Duration::from_secs(1)));
}
