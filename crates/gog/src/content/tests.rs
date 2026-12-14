use serde_json::json;

use super::*;
use crate::plan::{BuildFiles, plan, resolve_dependencies};

#[test]
fn only_strong_etags_tell_versions_apart() {
    assert!(is_strong_etag("\"4e4d\""));
    assert!(!is_strong_etag("W/\"4e4d\""));
    assert!(!is_strong_etag(""));
    assert!(!is_strong_etag("  "));
}

#[test]
fn plain_endpoints_get_the_file_appended() {
    let e: Endpoint = serde_json::from_value(json!({
        "url_format": "https://cdn/content-system/v2/dependencies/store",
        "parameters": {}
    }))
    .unwrap();
    assert_eq!(
        e.url_for("2c/5f/2c5f").as_deref(),
        Some("https://cdn/content-system/v2/dependencies/store/2c/5f/2c5f")
    );
}

#[test]
fn galaxy_paths_and_endpoints() {
    assert_eq!(galaxy_path("abcdef"), "ab/cd/abcdef");
    assert_eq!(galaxy_path("ab/cd/x"), "ab/cd/x");
    let e: Endpoint = serde_json::from_value(json!({
        "url_format": "{base_url}/token=nva={expires}~hmac={hmac}{path}",
        "parameters": {"base_url": "https://cdn", "path": "/content-system/v2/store/1/", "expires": 5, "hmac": "h"}
    }))
    .unwrap();
    assert_eq!(
        e.url_for("ab/cd/abcd").unwrap(),
        "https://cdn/token=nva=5~hmac=h/content-system/v2/store/1//ab/cd/abcd"
    );
    let plain = Endpoint {
        url: Some("https://redist".into()),
        ..Default::default()
    };
    assert_eq!(plain.url_for("x").unwrap(), "https://redist/x");
}

#[test]
fn parses_v2_meta_and_depots() {
    let meta = BuildMeta::parse(json!({
        "version": 2, "baseProductId": "1", "installDirectory": "Game", "clientId": "c", "clientSecret": "s",
        "dependencies": ["MSVC2017"],
        "products": [{"productId": "1", "name": "Game"}, {"productId": "2", "name": "DLC"}],
        "depots": [
            {"productId": "1", "languages": ["*"], "manifest": "aaaa", "size": 100, "compressedSize": 50},
            {"productId": "1", "languages": ["en-US"], "manifest": "bbbb", "size": 10, "compressedSize": 5},
            {"productId": "1", "languages": ["German"], "manifest": "cccc", "size": 20, "compressedSize": 7},
            {"productId": "1", "languages": ["*"], "manifest": "dddd", "size": 1, "compressedSize": 1, "osBitness": ["32"]},
            {"productId": "2", "languages": ["*"], "manifest": "eeee", "size": 3, "compressedSize": 2}
        ]}))
    .unwrap();
    assert_eq!(meta.generation, 2);
    assert_eq!(meta.languages(), ["de-DE", "en-US"]);
    let en = meta.depots_for(&["1".into()], "en-US");
    let names: Vec<&str> = en.iter().map(|d| d.manifest.as_str()).collect();
    assert_eq!(names, ["aaaa", "bbbb"]);
    assert_eq!(meta.size_of("1", "de-DE"), (57, 120));
    assert_eq!(meta.size_of("2", "en-US"), (2, 3));

    let items = parse_v2_depot(
        &json!({"depot": {"items": [
            {"type": "DepotFile", "path": "bin\\game.exe", "flags": ["executable"], "md5": "m",
             "chunks": [{"md5": "c", "size": 10, "compressedMd5": "z", "compressedSize": 5}]},
            {"type": "DepotFile", "path": "setup.exe", "flags": ["support"], "chunks": []},
            {"type": "DepotLink", "path": "lib/a.so", "target": "a.so.1"},
            {"type": "DepotDirectory", "path": "saves"}
        ]}}),
        "1",
    )
    .unwrap();
    assert!(
        matches!(&items[0], DepotItem::File { path, executable: true, md5: Some(_), .. } if path == "bin/game.exe")
    );
    assert!(matches!(&items[1], DepotItem::File { support: true, .. }));
    assert!(matches!(&items[2], DepotItem::Link { .. }));
    assert_eq!(items[3].path(), "saves");
}

#[test]
fn parses_v1_meta_and_depots() {
    let meta = BuildMeta::parse(json!({"version": 1, "product": {
    "rootGameID": "10", "installDirectory": "Old", "timestamp": "123",
    "gameIDs": [{"gameID": "10", "name": {"en": "Old"}}, {"gameID": 11, "name": {"en": "Old DLC"}}],
    "depots": [
        {"gameIDs": ["10"], "languages": ["Neutral"], "manifest": "a.json", "size": "100"},
        {"gameIDs": ["10", 11], "languages": ["English"], "manifest": "b.json", "size": "5"},
        {"redist": "DOSBOX", "size": 1}
    ]}}))
    .unwrap();
    assert_eq!(meta.generation, 1);
    assert_eq!(meta.dependencies, ["DOSBOX"]);
    assert_eq!(meta.products[1].id, "11");
    assert_eq!(meta.depots_for(&["10".into()], "en-US").len(), 2);
    assert_eq!(meta.depots_for(&["11".into()], "en-US").len(), 1);
    let (files, dirs) = parse_v1_depot(
        &json!({"depot": {"files": [
            {"path": "/game.exe", "size": 50, "offset": 100, "hash": "h", "executable": true},
            {"path": "\\sub\\lib.dll", "size": 20, "offset": 150, "hash": "h2"},
            {"path": "/data", "directory": true},
            {"path": "\\extra", "directory": true}]}}),
        "10",
    )
    .unwrap();
    assert_eq!(
        (files[0].offset, files[0].size, files[0].path.as_str()),
        (100, 50, "game.exe")
    );
    assert_eq!(files[1].path, "sub/lib.dll");
    assert_eq!(dirs, ["data", "extra"]);
}

#[test]
fn strips_leading_slashes_in_v2_depots_and_preserves_traversal_guards() {
    let items = parse_v2_depot(
        &json!({"depot": {"items": [
            {"type": "DepotFile", "path": "/3DfxSpl2.dll",
             "chunks": [{"md5": "08a1b06fe2fee5a1e3b33f1d71b84705", "size": 10,
                         "compressedMd5": "6ba8d419d77fe763b422eb06b7a55f4b", "compressedSize": 5}]},
            {"type": "DepotFile", "path": "\\glide2x.dll",
             "chunks": [{"md5": "08a1b06fe2fee5a1e3b33f1d71b84705", "size": 10,
                         "compressedMd5": "6ba8d419d77fe763b422eb06b7a55f4b", "compressedSize": 5}]},
            {"type": "DepotFile", "path": "/\\sub\\GOGLauncher.exe", "chunks": []},
            {"type": "DepotLink", "path": "/lib/link.so", "target": "real.so"},
            {"type": "DepotDirectory", "path": "/"},
            {"type": "DepotDirectory", "path": "\\empty_dir"}
        ]}}),
        "redist",
    )
    .unwrap();
    let planned = plan(
        &BuildFiles {
            generation: 2,
            items,
            ..Default::default()
        },
        None,
        &|_, _| false,
    )
    .unwrap();
    let game_paths: Vec<&str> = planned.game.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        game_paths,
        ["3DfxSpl2.dll", "glide2x.dll", "sub/GOGLauncher.exe"]
    );
    assert_eq!(
        planned.links,
        [("lib/link.so".to_string(), "real.so".to_string())]
    );
    assert_eq!(planned.dirs, ["empty_dir"]);

    for bad in ["/../escape.dll", "\\..\\escape.dll", "/C:/escape.dll"] {
        let items = parse_v2_depot(
            &json!({"depot": {"items": [{"type": "DepotFile", "path": bad, "chunks": []}]}}),
            "1",
        )
        .unwrap();
        let res = plan(
            &BuildFiles {
                generation: 2,
                items,
                ..Default::default()
            },
            None,
            &|_, _| false,
        );
        assert!(res.is_err(), "{bad:?} must still be rejected");
    }
}

#[tokio::test]
async fn resolves_and_plans_non_global_dependency_depot_with_leading_slashes() {
    use std::io::Write as _;

    let manifest_hash = "2fd451bc5aee15566d6553673c620670";
    let depot_json = json!({
        "depot": {
            "items": [
                {
                    "type": "DepotFile",
                    "path": "/3DfxSpl2.dll",
                    "chunks": [{
                        "md5": "08a1b06fe2fee5a1e3b33f1d71b84705",
                        "size": 1105408,
                        "compressedMd5": "6ba8d419d77fe763b422eb06b7a55f4b",
                        "compressedSize": 336299
                    }]
                },
                {
                    "type": "DepotFile",
                    "path": "/glide2x.dll",
                    "chunks": [{
                        "md5": "d38cb102dc2766f4002105206cff38e0",
                        "size": 1527808,
                        "compressedMd5": "ce43c832134eef099829cb506d0a3c90",
                        "compressedSize": 657098
                    }]
                }
            ]
        }
    });
    let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(depot_json.to_string().as_bytes()).unwrap();
    let depot_body = enc.finish().unwrap();

    let server = irori_depot::test_server::TestServer::start(move |req| {
        if req.path == format!("/content-system/v2/dependencies/meta/2f/d4/{manifest_hash}") {
            irori_depot::test_server::Resp {
                status: 200,
                body: depot_body.clone(),
                ..Default::default()
            }
        } else {
            irori_depot::test_server::Resp::status(404)
        }
    });
    let client = Client::new(Endpoints {
        cdn: server.base(),
        ..Default::default()
    })
    .unwrap();
    let repo = Repository {
        build_id: "1".into(),
        depots: vec![DependencyDepot {
            dependency_id: "nGlide".into(),
            executable: DependencyExecutable::default(),
            manifest: manifest_hash.into(),
            size: 2633216,
            compressed_size: 993397,
            readable_name: "nGlide".into(),
        }],
    };
    let items = resolve_dependencies(&client, &repo, &["nGlide".into()], false)
        .await
        .unwrap();
    let planned = plan(
        &BuildFiles {
            generation: 2,
            items,
            ..Default::default()
        },
        None,
        &|_, _| false,
    )
    .unwrap();
    let paths: Vec<&str> = planned.game.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["3DfxSpl2.dll", "glide2x.dll"]);
}

#[test]
fn selects_builds() {
    let b: Builds = serde_json::from_value(json!({"items": [
        {"build_id": "3", "branch": "beta", "generation": 2},
        {"build_id": "2", "branch": null, "generation": 2},
        {"build_id": 1, "branch": null, "generation": 1}]}))
    .unwrap();
    assert_eq!(b.select(None, None).unwrap().build_id, "2");
    assert_eq!(b.select(Some("beta"), None).unwrap().build_id, "3");
    assert_eq!(b.select(Some("gone"), None).unwrap().build_id, "2");
    assert_eq!(b.select(None, Some("1")).unwrap().generation, 1);
    assert!(b.select(None, Some("9")).is_none());
    assert_eq!(b.branches(), ["beta"]);
}

#[test]
fn inflates_zlib_and_uncompressed_json_with_leading_whitespace_or_bom() {
    use std::io::Write as _;

    let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(br#"{"version":2}"#).unwrap();
    let compressed = enc.finish().unwrap();
    assert_eq!(inflate(&compressed).unwrap(), br#"{"version":2}"#);

    assert_eq!(inflate(br#"{"version":1}"#).unwrap(), br#"{"version":1}"#);
    assert_eq!(
        inflate(b"\n{\n  \"version\": 1\n}").unwrap(),
        b"{\n  \"version\": 1\n}"
    );
    assert_eq!(inflate(b"\r\n\t [1, 2]").unwrap(), b"[1, 2]");
    assert_eq!(
        inflate(b"\xEF\xBB\xBF\n{\"version\":1}").unwrap(),
        b"{\"version\":1}"
    );
    assert!(inflate(b"not valid zlib or json").is_err());
}

#[tokio::test]
async fn fetches_uncompressed_v1_meta_and_depot_with_leading_newline() {
    let meta_body = b"\n{\n  \"product\": {\n    \"rootGameID\": \"1441704976\",\n    \"timestamp\": 50078739,\n    \"installDirectory\": \"Return to Castle Wolfenstein\",\n    \"gameIDs\": [{\"gameID\": \"1441704976\", \"name\": {\"en\": \"Return to Castle Wolfenstein\"}}],\n    \"depots\": [{\"gameIDs\": [\"1441704976\"], \"languages\": [\"Neutral\"], \"manifest\": \"depot.json\", \"size\": \"1274800\"}]\n  },\n  \"version\": 1\n}".to_vec();
    let depot_body = b"\xEF\xBB\xBF\n{\n  \"version\": 1,\n  \"depot\": {\n    \"files\": [\n      {\"path\": \"1441704976/support.exe\", \"size\": 1274800, \"offset\": 0, \"hash\": \"abc\", \"support\": true}\n    ]\n  }\n}".to_vec();

    let server = irori_depot::test_server::TestServer::start(move |req| {
        if req.path == "/v1/repository.json" {
            irori_depot::test_server::Resp {
                status: 200,
                body: meta_body.clone(),
                ..Default::default()
            }
        } else if req.path == "/content-system/v1/manifests/1441704976/windows/50078739/depot.json"
        {
            irori_depot::test_server::Resp {
                status: 200,
                body: depot_body.clone(),
                ..Default::default()
            }
        } else {
            irori_depot::test_server::Resp::status(404)
        }
    });
    let client = Client::new(Endpoints {
        cdn: server.base(),
        ..Default::default()
    })
    .unwrap();
    let build = BuildItem {
        build_id: "48442691146817137".into(),
        generation: 1,
        link: Some(server.url("/v1/repository.json")),
        ..Default::default()
    };
    let (meta, _) = client.build_meta(&build).await.unwrap();
    assert_eq!(meta.generation, 1);
    assert_eq!(meta.base_product, "1441704976");
    assert_eq!(meta.timestamp, "50078739");
    assert_eq!(meta.depots.len(), 1);

    let depot = client
        .v1_depot("1441704976", "windows", "50078739", "depot.json")
        .await
        .unwrap();
    let (files, _) = parse_v1_depot(&depot, "1441704976").unwrap();
    assert_eq!(files.len(), 1);
    assert!(files[0].support);
    assert_eq!(files[0].path, "1441704976/support.exe");
}
