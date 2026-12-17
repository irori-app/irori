//! Unit tests for GOG build summarization, language selection, and import scanning.

use irori_core::InstallPlatform;
use irori_gog_api::content::{BuildMeta, Builds, Repository};
use serde_json::json;

use super::summary::{
    BuildSummary, build_update, choose_language, info_cache_key, ini_product_id,
    installer_downlink, linux_installers, map_install_info, pick_installer, scan_import, summarize,
};

#[test]
fn build_ids_decide_updates() {
    assert_eq!(build_update(Some("b1"), "b1"), Some(false));
    assert_eq!(build_update(Some("b1"), "b2"), Some(true));
    assert_eq!(build_update(None, "b2"), None);
    assert_eq!(build_update(Some(""), "b2"), None);
    assert_eq!(build_update(Some("b1"), ""), None);
}

const INFO: &str = r#"{"size": {"*": {"download_size": 10, "disk_size": 20},
    "en-US": {"download_size": 100, "disk_size": 200}, "de-DE": {"download_size": 110, "disk_size": 210}},
  "languages": ["de-DE", "en-US"], "build_id": "6014", "version_name": "2.5", "version_etag": "\"e\"",
  "folder_name": "Cyberpunk 2077", "branches": ["beta"], "dependencies": ["MSVC2015"],
  "dlcs": [{"title": "PL", "id": "1256837418", "size": {"*": {"download_size": 1, "disk_size": 2},
                                                      "en-US": {"download_size": 5, "disk_size": 6}}}],
  "builds": {"items": [
     {"build_id": "1", "os": "windows", "branch": null, "version_name": "2.4", "date_published": "2026-01-01T00:00:00+0000", "generation": 2},
     {"build_id": "2", "os": "windows", "branch": "beta", "version_name": "2.5b", "date_published": "2026-02-01T00:00:00+0000", "generation": 2}],
    "has_private_branches": false}}"#;

#[test]
fn maps_build_summaries() {
    let raw: BuildSummary = serde_json::from_str(INFO).unwrap();
    let lang = choose_language(&raw.languages, None, "en");
    assert_eq!(lang.as_deref(), Some("en-US"));
    let i = map_install_info(
        "1",
        "CP",
        InstallPlatform::Windows,
        &raw,
        lang.as_deref(),
        &["1256837418".into()],
    );
    assert_eq!(i.download_size, 10 + 100 + 1 + 5);
    assert_eq!(i.disk_size, 20 + 200 + 2 + 6);
    assert_eq!(i.branches, vec!["beta"]);
    assert_eq!(i.builds[0].build_id, "2");
    assert_eq!(i.builds[0].branch.as_deref(), Some("beta"));
    assert_eq!(i.dlcs[0].app_name, "1256837418");
    assert!(i.dlcs[0].is_installed);
    assert_eq!(i.dependencies, vec!["MSVC2015"]);
    let de = i
        .language_sizes
        .iter()
        .find(|l| l.language == "de-DE")
        .unwrap();
    assert_eq!(de.download_size, 10 + 110 + 1);
    assert!(!i.is_native);
}

#[test]
fn summarizes_builds() {
    let meta = BuildMeta::parse(json!({"version": 2, "baseProductId": "1", "installDirectory": "Game",
        "products": [{"productId": "1", "name": "Game"}, {"productId": "2", "name": "DLC"},
                     {"productId": "3", "name": "Unowned"}],
        "depots": [
            {"productId": "1", "languages": ["*"], "manifest": "a", "size": 100, "compressedSize": 50},
            {"productId": "1", "languages": ["English"], "manifest": "b", "size": 10, "compressedSize": 5},
            {"productId": "1", "languages": ["Deutsch", "de"], "manifest": "c", "size": 12, "compressedSize": 6},
            {"productId": "2", "languages": ["en-US"], "manifest": "d", "size": 4, "compressedSize": 2}],
        "dependencies": ["MSVC2017", "ISI"]}))
    .unwrap();
    let builds: Builds = serde_json::from_value(json!({"items": [
        {"build_id": "9", "os": "windows", "branch": "beta", "version_name": "1b", "generation": 2},
        {"build_id": "8", "os": "windows", "version_name": "1", "generation": 2}]}))
    .unwrap();
    let repo: Repository = serde_json::from_value(json!({"depots": [
        {"dependencyId": "MSVC2017", "executable": {"path": "MSVC2017/vc.exe"}, "manifest": "m", "size": 30, "compressedSize": 20},
        {"dependencyId": "ISI", "executable": {"path": "__redist/ISI/si.exe"}, "manifest": "n", "size": 1000, "compressedSize": 900}]}))
    .unwrap();
    let item = builds.items[1].clone();
    let s = summarize(
        builds,
        &item,
        &meta,
        Some("\"t\""),
        &["2".into()],
        Some(&repo),
    );
    assert_eq!(
        s.size["*"].download_size,
        50 + 20,
        "game-folder redistributables count"
    );
    assert_eq!(s.size["en-US"].disk_size, 10);
    assert_eq!(s.size["de-DE"].disk_size, 12);
    assert_eq!(s.dlcs.len(), 1);
    assert_eq!(s.dlcs[0].size["en-US"].download_size, 2);
    assert_eq!(s.total_for("en-US").download_size, 50 + 20 + 5 + 2);
    assert_eq!(s.languages, ["de-DE", "en-US"]);
    assert_eq!((s.build_id.as_str(), s.version_name.as_str()), ("8", "1"));
    assert_eq!(s.folder_name, "Game");
    assert_eq!(s.branches, ["beta"]);
    assert_eq!(s.version_etag, "\"t\"");
}

#[test]
fn picks_linux_installers() {
    let p = json!({"downloads": {"installers": [
        {"os": "windows", "language": "en"},
        {"os": "linux", "language": "en", "version": "1", "files": [{"downlink": "https://d/en"}]},
        {"os": "linux", "language": "de", "version": "1", "files": [{"downlink": "https://d/de"}]}]}});
    let all = linux_installers(&p);
    assert_eq!(all.len(), 2);
    let de = pick_installer(&all, "de-DE").unwrap();
    assert_eq!(installer_downlink(de).as_deref(), Some("https://d/de"));
    let fr = pick_installer(&all, "fr-FR").unwrap();
    assert_eq!(installer_downlink(fr).as_deref(), Some("https://d/en"));
    assert!(pick_installer(&[], "en-US").is_none());
}

#[test]
fn chooses_languages() {
    let langs = vec![
        "fr-FR".to_string(),
        "de-DE".to_string(),
        "en-US".to_string(),
    ];
    assert_eq!(
        choose_language(&langs, Some("fr-FR"), "en").as_deref(),
        Some("fr-FR")
    );
    assert_eq!(
        choose_language(&langs, Some("undefined"), "de").as_deref(),
        Some("de-DE")
    );
    assert_eq!(
        choose_language(&langs, None, "pt").as_deref(),
        Some("en-US")
    );
    assert_eq!(choose_language(&[], None, "pt"), None);
    assert_eq!(
        choose_language(&["pl".into()], None, "").as_deref(),
        Some("pl")
    );
}

#[test]
fn parses_uninstaller_ini() {
    let ini = "[Setup]\nAppName=x\n[InstallSettings]\nProductID = 1256837418\nOther=1\n";
    assert_eq!(ini_product_id(ini).as_deref(), Some("1256837418"));
    assert_eq!(ini_product_id("[Setup]\nproductID=1"), None);
}

#[test]
fn scans_installed_games() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(
        d.path().join("goggame-1.info"),
        r#"{"gameId": "1", "rootGameId": "1", "name": "Game", "buildId": "5", "languages": ["de-DE"]}"#,
    )
    .unwrap();
    std::fs::write(
        d.path().join("goggame-2.info"),
        r#"{"gameId": 2, "rootGameId": "1", "name": "DLC"}"#,
    )
    .unwrap();
    std::fs::write(d.path().join("goggame-1.id"), r#"{"buildId": 77}"#).unwrap();
    let s = scan_import(d.path()).unwrap();
    assert_eq!(s.app_name, "1");
    assert_eq!(s.build_id, "77");
    assert_eq!(s.dlcs, ["2"]);
    assert_eq!(s.language.as_deref(), Some("de-DE"));
    assert_eq!(s.platform, InstallPlatform::Windows);

    let l = tempfile::tempdir().unwrap();
    std::fs::write(
        l.path().join("gameinfo"),
        "Game\n2.1 (gog-3)\n\nen-US\n1\n\n55\n",
    )
    .unwrap();
    let s = scan_import(l.path()).unwrap();
    assert_eq!(s.platform, InstallPlatform::Linux);
    assert_eq!(s.app_name, "1");
    assert_eq!(s.version_name.as_deref(), Some("2.1 (gog-3)"));
    assert!(scan_import(tempfile::tempdir().unwrap().path()).is_none());
}

#[test]
fn cache_key_hides_password() {
    let k = info_cache_key("1", "windows", None, None, "secret");
    assert!(k.starts_with("1_windows_null__"));
    assert!(!k.contains("secret"));
}
