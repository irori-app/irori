use super::*;

#[test]
fn repo_url_matches_recomp_api_precedence_and_empty_host_guard() {
    let gh = CatalogEntry {
        repo: Some("owner/project".into()),
        ..Default::default()
    };
    assert_eq!(
        gh.repo_url().as_deref(),
        Some("https://github.com/owner/project")
    );

    let gl = CatalogEntry {
        gitlab: Some("/group/proj".into()),
        repo: Some("ignored/repo".into()),
        ..Default::default()
    };
    assert_eq!(
        gl.repo_url().as_deref(),
        Some("https://gitlab.com/group/proj")
    );

    let custom = CatalogEntry {
        server: Some("https://codeberg.org/".into()),
        repo: Some("/owner/proj".into()),
        ..Default::default()
    };
    assert_eq!(
        custom.repo_url().as_deref(),
        Some("https://codeberg.org/owner/proj")
    );

    // Regression test: an empty gitlab/server must not fabricate a GitHub URL.
    let empty_gitlab = CatalogEntry {
        gitlab: Some("   ".into()),
        repo: Some("owner/project".into()),
        ..Default::default()
    };
    assert_eq!(empty_gitlab.repo_url(), None);

    let empty_server = CatalogEntry {
        server: Some(String::new()),
        repo: Some("owner/project".into()),
        ..Default::default()
    };
    assert_eq!(empty_server.repo_url(), None);

    // Regression test: whitespace-only precomputed `repo_url` must fall through cleanly.
    let blank_precomputed = CatalogEntry {
        repo_url: Some("   ".into()),
        repo: Some("owner/project".into()),
        ..Default::default()
    };
    assert_eq!(
        blank_precomputed.repo_url().as_deref(),
        Some("https://github.com/owner/project")
    );
}

#[test]
fn format_path_for_target_and_source_badges() {
    let p = Path::new("/games/mario.z64");
    assert_eq!(format_path_for_target(p, false), "/games/mario.z64");
    if cfg!(windows) {
        assert_eq!(format_path_for_target(p, true), "/games/mario.z64");
    } else {
        assert_eq!(format_path_for_target(p, true), r"Z:\games\mario.z64");
    }

    assert_eq!(DetectedSource::RomFile("z64".into()).short_label(), "Z64");
    assert_eq!(DetectedSource::RomFile(String::new()).short_label(), "ROM");
    assert_eq!(DetectedSource::RomDump.short_label(), "Dump");
    assert_eq!(
        DetectedSource::StoreInstall(Runner::Steam).short_label(),
        "Steam"
    );
}
