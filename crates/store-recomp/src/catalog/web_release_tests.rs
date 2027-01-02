use super::*;

#[test]
fn parses_github_expanded_assets_rows_and_digests() {
    let html = r#"
        <ul data-view-component="true">
          <li class="Box-row">
            <a href="/diasurgical/DevilutionX/releases/download/1.5.5/devilutionx-linux-x86_64.appimage">
              <span>devilutionx-linux-x86_64.appimage</span>
            </a>
            <span class="Truncate-text">sha256:38a88b3e1f127ec8436949a1766937838ba6596a15686773c69c7e0482816c61</span>
          </li>
          <li class="Box-row">
            <a href="/diasurgical/DevilutionX/releases/download/1.5.5/My%20Game%20Linux.zip">
              <span>My Game Linux.zip</span>
            </a>
          </li>
          <li class="Box-row">
            <a href="/diasurgical/DevilutionX/archive/refs/tags/1.5.5.zip">Source code (zip)</a>
          </li>
          <li class="Box-row">
            <a href="https://evil.example/diasurgical/DevilutionX/releases/download/1.5.5/fake.zip">Fake</a>
          </li>
          <li class="Box-row">
            <a href="/other-org/DevilutionX/releases/download/1.5.5/other.zip">Other</a>
          </li>
        </ul>
        "#;
    let base = reqwest::Url::parse("https://github.com").unwrap();
    let assets = parse_expanded_assets_html(html, &base, "diasurgical", "devilutionx", None);
    assert_eq!(assets.len(), 2);
    assert_eq!(assets[0].name, "devilutionx-linux-x86_64.appimage");
    assert_eq!(
        assets[0].browser_download_url,
        "https://github.com/diasurgical/DevilutionX/releases/download/1.5.5/devilutionx-linux-x86_64.appimage"
    );
    assert_eq!(
        assets[0].sha256.as_deref(),
        Some("38a88b3e1f127ec8436949a1766937838ba6596a15686773c69c7e0482816c61")
    );
    assert_eq!(assets[1].name, "My Game Linux.zip");
    assert_eq!(assets[1].sha256, None);
}

#[test]
fn accepts_transferred_repo_links_from_redirected_path() {
    let html = r#"
        <ul>
          <li>
            <a href="/new-org/new-repo/releases/download/v2.0/port-linux.tar.gz">port-linux.tar.gz</a>
          </li>
        </ul>
        "#;
    let base = reqwest::Url::parse("https://github.com").unwrap();
    let effective = extract_owner_repo_from_path("/new-org/new-repo/releases/expanded_assets/v2.0");
    let assets = parse_expanded_assets_html(html, &base, "old-org", "old-repo", effective.as_ref());
    assert_eq!(assets.len(), 1);
    assert_eq!(assets[0].name, "port-linux.tar.gz");
}

#[test]
fn extracts_and_decodes_tag_from_latest_redirect() {
    assert_eq!(
        extract_tag_from_redirect_path("/diasurgical/DevilutionX/releases/tag/1.5.5").as_deref(),
        Some("1.5.5")
    );
    assert_eq!(
        extract_tag_from_redirect_path("/org/repo/releases/tag/v1.0%2Bhotfix/").as_deref(),
        Some("v1.0+hotfix")
    );
    assert_eq!(
        extract_tag_from_redirect_path("/org/repo/releases/tag/release/1.2").as_deref(),
        Some("release/1.2")
    );
    assert_eq!(extract_tag_from_redirect_path("/org/repo/releases"), None);
    assert_eq!(
        extract_tag_from_redirect_path("/org/repo/releases/tag/..%2Fevil"),
        None
    );
}

#[tokio::test]
async fn resolve_direct_catalog_asset_supports_verified_forgejo_and_requires_sha256() {
    let server = irori_test_server::TestServer::start(|req| {
        if req.path == "/MagicBeanDev/Longshot/releases/download/v4.3.1/longshot-linux.zip" {
            irori_test_server::Resp {
                status: 200,
                headers: vec![("Content-Length".into(), "4096".into())],
                body: vec![0u8; 4096],
                ..Default::default()
            }
        } else {
            irori_test_server::Resp::status(404)
        }
    });
    let layout = Layout {
        github_api_base: Some(server.url("")),
        ..Layout::default()
    };
    let mut entry = CatalogEntry {
        id: "longshot".into(),
        name: "Longshot".into(),
        host: Some("forgejo".into()),
        repo: Some("git.magicbean.dev/MagicBeanDev/Longshot".into()),
        tag: Some("v4.3.1".into()),
        systems: vec!["linux".into()],
        ..Default::default()
    };
    // Missing sha256 must be rejected for Forgejo hosts.
    entry.files.insert(
        "linux".into(),
        irori_recomp_api::FileDigest {
            name: Some("longshot-linux.zip".into()),
            sha256: None,
            scan: Some("green".into()),
            reviewed: false,
        },
    );
    assert!(
        resolve_direct_catalog_asset(&layout, &entry, Os::Linux, None)
            .await
            .is_none()
    );

    let sha = "c5".repeat(32);
    entry.files.get_mut("linux").unwrap().sha256 = Some(sha.clone());
    let (rel, asset, _kind) = resolve_direct_catalog_asset(&layout, &entry, Os::Linux, None)
        .await
        .expect("verified forgejo asset resolves");
    assert_eq!(rel.tag_name, "v4.3.1");
    assert_eq!(asset.name, "longshot-linux.zip");
    assert_eq!(asset.size, 4096);
    assert_eq!(asset.sha256.as_deref(), Some(sha.as_str()));
    assert_eq!(
        rel.html_url.as_deref(),
        Some("https://git.magicbean.dev/MagicBeanDev/Longshot/releases/tag/v4.3.1")
    );
}
