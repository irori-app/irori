//! Real `irori-ext-host` subprocess E2E tests for PR 1:
//! - Storage game KV (`host.storage.game.*`), IDs (`host.ids.*`), secrets.has,
//!   settings (`host.settings.{get,all,get_secret}` never leaking secrets).
//! - PublishedDataStore (`host.data.*`) + inter-ext `host.ext.{capabilities,run,emit}`
//!   (semver, depth=1 recursion block, GestureToken forwarding, 2 KiB args cap).
//! - `optional_permissions` on-demand prompt hook.
//! - `launch.before` authorized veto vs unauthorized veto ignored + `launch.after`.
//! - Zero workers when extensions are disabled or under `--safe-mode`.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use anyhow::{Context as _, Result};
use irori_addon_options::{
    DataScope, DataValueType, ExtensionControl, ExtensionSettingField, ExtensionSettingsSchema,
    Label, LaunchPermissions, PeerExtensionsPermissions, PublishedDataKeySpec,
};
use irori_core::cmd_spec::CancellationToken;
use irori_extensions::{
    ExtensionManifest, ExtensionPermissions, LaunchAfterRequest, LaunchBeforeRequest, WorkerKey,
};
use serde_json::{Value, json};

use super::TestHarness;

fn manifest(
    id: &str,
    version: &str,
    events: &[&str],
    permissions: ExtensionPermissions,
) -> ExtensionManifest {
    ExtensionManifest {
        commands: Vec::new(),
        options: None,
        manifest_version: 1,
        id: id.into(),
        name: id.into(),
        version: version.into(),
        api_version: "1".into(),
        entry: "index.js".into(),
        events: serde_json::from_value(json!(events)).unwrap_or_default(),
        permissions,
    }
}

#[tokio::test]
async fn real_worker_storage_ids_secrets_settings_and_optional_perms() -> Result<()> {
    let h = TestHarness::new()?;
    let ext_id = "community.pr1.storage";
    let schema = ExtensionSettingsSchema {
        version: 1,
        fields: vec![
            ExtensionSettingField {
                id: "theme".into(),
                label: Label::Text("Theme".into()),
                description: None,
                control: ExtensionControl::Text {
                    default: "dark".into(),
                    placeholder: None,
                    max_len: None,
                },
            },
            ExtensionSettingField {
                id: "api_token".into(),
                label: Label::Text("API Token".into()),
                description: None,
                control: ExtensionControl::Secret { placeholder: None },
            },
        ],
        translations: BTreeMap::new(),
    };
    let perms = ExtensionPermissions {
        library_read: true,
        kv: true,
        secrets: true,
        settings_schema: Some(Box::new(schema)),
        optional_permissions: vec!["hosts".into()],
        ..Default::default()
    };
    let caps = h.ext_host.host_capabilities().context("caps")?;
    caps.set_settings_resolver(Arc::new(|_| {
        BTreeMap::from([
            ("theme".into(), json!("solar")),
            ("api_token".into(), json!("SHOULD_BE_STRIPPED")),
        ])
    }));
    caps.secrets().set(
        &WorkerKey::default_slot(ext_id),
        "setting:api_token",
        "real-secret-42",
    )?;

    let bundle = r#"
        irori.registerHook("metadata.resolve", async () => {
            await irori.storage.game.set({ game: "steam:42", key: "rank", value: "S" });
            const rank = await irori.storage.game.get({ game: "steam:42", key: "rank" });
            const gameKeys = await irori.storage.game.list({ game: "steam:42" });
            await irori.ids.set({ game: "steam:42", id: "igdb:999" });
            const found = await irori.ids.find({ id: "igdb:999" });
            const hasSec = await irori.secrets.has({ key: "setting:api_token" });
            const allSettings = await irori.settingsApi.all({});
            const secVal = await irori.settingsApi.getSecret({ key: "api_token" });
            let leakErr = false;
            try { await irori.settingsApi.get({ key: "api_token" }); } catch (_) { leakErr = true; }
            return {
                rank: rank.value,
                gameKeys: gameKeys.keys,
                found: found.games,
                hasSec: hasSec.has,
                allSettings: allSettings.settings,
                secVal: secVal.value,
                leakErr,
            };
        });
    "#;
    let m = manifest(ext_id, "1.0.0", &["metadata.resolve"], perms);
    h.install_and_register(m, bundle)?;

    // Zero workers before first call!
    assert_eq!(h.ext_host.active_worker_count(), 0);

    let out = h
        .ext_host
        .invoke_hook(ext_id, "metadata.resolve", json!({}))
        .await?;
    assert_eq!(out["rank"], "S");
    assert_eq!(out["gameKeys"], json!(["rank"]));
    assert_eq!(out["found"], json!(["steam:42"]));
    assert_eq!(out["hasSec"], true);
    assert_eq!(out["allSettings"], json!({ "theme": "solar" }));
    assert!(out["allSettings"].get("api_token").is_none());
    assert_eq!(out["secVal"], "real-secret-42");
    assert_eq!(out["leakErr"], true);

    h.ext_host.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn real_worker_data_bus_and_ext_run_depth_semver_and_gesture() -> Result<()> {
    let h = TestHarness::new()?;

    let provider_perms = ExtensionPermissions {
        exposed_commands: vec!["refresh".into(), "recurse".into()],
        data: vec![PublishedDataKeySpec {
            key: "score".into(),
            scope: DataScope::Game,
            value_type: DataValueType::Number,
            expose: true,
            sync: true,
            enum_values: vec![],
        }],
        extensions: PeerExtensionsPermissions {
            run: vec!["community.pr1.consumer@^1.0".into()],
            ..Default::default()
        },
        ..Default::default()
    };
    let provider_bundle = r#"
        irori.registerHook("command.run", async (p) => {
            if (p.command === "recurse") {
                return await irori.ext.run({ extension: "community.pr1.consumer", command: "noop", args: {} });
            }
            await irori.data.setGame({ key: "score", game: p.args.game, value: 97 });
            return { updated: true, caller: p.caller };
        });
    "#;
    h.install_and_register(
        manifest(
            "community.pr1.provider",
            "1.4.0",
            &["command.run"],
            provider_perms,
        ),
        provider_bundle,
    )?;

    let consumer_perms = ExtensionPermissions {
        exposed_commands: vec!["noop".into()],
        extensions: PeerExtensionsPermissions {
            read: vec!["community.pr1.provider@^1.2".into()],
            run: vec!["community.pr1.provider@^1.2".into()],
            ..Default::default()
        },
        ..Default::default()
    };
    let consumer_bundle = r#"
        irori.registerHook("command.run", async (p) => {
            if (p.command === "noop") return { ok: true };
            const caps = await irori.ext.capabilities({ extension: "community.pr1.provider" });
            const runRes = await irori.ext.run({
                extension: "community.pr1.provider",
                command: "refresh",
                args: { game: "steam:10" },
            });
            const readRes = await irori.data.read({
                extension: "community.pr1.provider",
                key: "score",
                game: "steam:10",
            });
            let depthBlocked = false;
            try {
                await irori.ext.run({
                    extension: "community.pr1.provider",
                    command: "recurse",
                    args: {},
                });
            } catch (_) {
                depthBlocked = true;
            }
            return { caps, runRes, readVal: readRes.value, depthBlocked };
        });
    "#;
    h.install_and_register(
        manifest(
            "community.pr1.consumer",
            "1.0.0",
            &["command.run"],
            consumer_perms,
        ),
        consumer_bundle,
    )?;

    // Zero workers before invoke.
    assert_eq!(h.ext_host.active_worker_count(), 0);
    let out = h
        .ext_host
        .invoke_hook_with_gesture(
            &WorkerKey::default_slot("community.pr1.consumer"),
            "command.run",
            json!({ "command": "run" }),
            None,
            Some(5_000),
            CancellationToken::new(),
        )
        .await?;
    assert_eq!(out["caps"]["available"], true);
    assert_eq!(out["caps"]["compatible"], true);
    assert_eq!(out["runRes"]["updated"], true);
    assert_eq!(out["readVal"], 97);
    assert_eq!(out["depthBlocked"], true);

    // Zero-wake direct host read from PublishedDataStore after workers shut down.
    h.ext_host.shutdown().await;
    assert_eq!(h.ext_host.active_worker_count(), 0);
    assert_eq!(
        h.ext_host
            .host_capabilities()
            .context("caps")?
            .data_store()
            .read_game("community.pr1.provider", "score", "steam:10"),
        Some(json!(97))
    );
    assert_eq!(h.ext_host.active_worker_count(), 0);
    Ok(())
}

#[tokio::test]
async fn real_worker_launch_before_authorized_veto_and_launch_after() -> Result<()> {
    let h = TestHarness::new()?;
    let veto_m = manifest(
        "community.pr1.veto",
        "1.0.0",
        &["launch.before", "launch.after"],
        ExtensionPermissions {
            launch: LaunchPermissions {
                hook: true,
                veto: true,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let non_veto_m = manifest(
        "community.pr1.noveto",
        "1.0.0",
        &["launch.before"],
        ExtensionPermissions {
            pre_launch_hook: true,
            ..Default::default()
        },
    );
    h.install_and_register(
        veto_m,
        r#"
            irori.registerHook("launch.before", () => ({ cancel: true, reason: "Backup running" }));
            irori.registerHook("launch.after", () => ({ ok: true }));
        "#,
    )?;
    h.install_and_register(
        non_veto_m,
        r#"irori.registerHook("launch.before", () => ({ cancel: true, reason: "Unauthorized" }));"#,
    )?;

    let decisions = h
        .ext_host
        .run_launch_before(
            &LaunchBeforeRequest {
                runner: "steam".into(),
                app_name: "42".into(),
                title: "Test".into(),
                sandboxed: false,
            },
            CancellationToken::new(),
        )
        .await;
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0].ext_id, "community.pr1.veto");
    assert!(decisions[0].cancel);
    assert_eq!(
        decisions[0].cancel_reason.as_deref(),
        Some("Backup running")
    );

    // launch.after completes cleanly fail-open.
    h.ext_host
        .run_launch_after(
            &LaunchAfterRequest {
                runner: "steam".into(),
                app_name: "42".into(),
                title: "Test".into(),
                duration_secs: 60,
                crashed: false,
            },
            CancellationToken::new(),
        )
        .await;

    // Safe mode suppresses everything with zero workers.
    h.ext_host.shutdown().await;
    h.ext_host.set_suppressed(true);
    let suppressed = h
        .ext_host
        .run_launch_before(&LaunchBeforeRequest::default(), CancellationToken::new())
        .await;
    assert!(suppressed.is_empty());
    assert_eq!(h.ext_host.active_worker_count(), 0);
    Ok(())
}

#[tokio::test]
async fn optional_permission_prompt_grants_and_denies_on_demand() -> Result<()> {
    let h = TestHarness::new()?;
    let ext_id = "community.pr1.opt";
    let allow = Arc::new(AtomicBool::new(false));
    let prompt_calls = Arc::new(AtomicUsize::new(0));
    let a_cb = Arc::clone(&allow);
    let c_cb = Arc::clone(&prompt_calls);
    let caps = h.ext_host.host_capabilities().context("caps")?;
    let prompt: irori_extensions::OptionalPermissionPrompt = Arc::new(move |_ext, _perm| {
        let granted = a_cb.load(Ordering::Relaxed);
        c_cb.fetch_add(1, Ordering::Relaxed);
        Box::pin(async move { granted })
    });
    let resolver: irori_extensions::SettingsResolver =
        Arc::new(|_| std::collections::BTreeMap::new());
    let data_cb: irori_extensions::DataChangeCallback =
        Arc::new(|_c: irori_extensions::PublishedDataChange| {});
    let store: &Arc<irori_extensions::PublishedDataStore> = caps.data_store();
    store.set_on_change(data_cb);
    caps.set_settings_resolver(resolver);
    caps.set_optional_permission_prompt(prompt);
    let _bus: &Arc<irori_extensions::ExtensionEventBus> = h.ext_host.event_bus();
    let _sched: &Arc<irori_extensions::ExtensionScheduler> = h.ext_host.scheduler();
    assert_eq!(irori_extensions::EventCause::User.ext_id(), None);

    let m = manifest(
        ext_id,
        "1.0.0",
        &["command.run"],
        ExtensionPermissions {
            optional_permissions: vec!["kv".into(), "library.read.games".into()],
            ..Default::default()
        },
    );
    let host_for_lib = Arc::clone(&h.ext_host);
    caps.bind_library(Arc::new(move |ctx, method, _params| {
        let host = Arc::clone(&host_for_lib);
        Box::pin(async move {
            anyhow::ensure!(host.accepts_data_call(&ctx, &method), "data access revoked");
            anyhow::ensure!(
                ctx.manifest
                    .permissions
                    .has_library_read(irori_addon_options::LibraryReadScope::Games),
                "missing effective library.read.games"
            );
            Ok(json!({ "items": ["steam:1"], "total": 1 }))
        })
    }));
    h.install_and_register(
        m,
        r#"
            irori.registerHook("command.run", async () => {
                await irori.kv.set({ key: "k", value: "v" });
                const kv = await irori.kv.get({ key: "k" });
                const lib = await irori.library.query({});
                return { value: kv.value, total: lib.total };
            });
        "#,
    )?;

    // Denied by user prompt -> fails.
    assert!(
        h.ext_host
            .invoke_hook(ext_id, "command.run", json!({}))
            .await
            .is_err()
    );
    assert_eq!(prompt_calls.load(Ordering::Relaxed), 1);

    // Approved on retry -> both `kv` and `OpTarget::Library` (`library.read.games`) succeed and cache!
    allow.store(true, Ordering::Relaxed);
    let v1: Value = h
        .ext_host
        .invoke_hook(ext_id, "command.run", json!({}))
        .await?;
    assert_eq!(v1["value"], "v");
    assert_eq!(v1["total"], 1);
    let v2: Value = h
        .ext_host
        .invoke_hook(ext_id, "command.run", json!({}))
        .await?;
    assert_eq!(v2["value"], "v");
    assert_eq!(v2["total"], 1);
    assert_eq!(prompt_calls.load(Ordering::Relaxed), 3);
    h.ext_host.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn pr2_real_worker_html_files_assets_hardware_images_emulators_and_metadata_v2() -> Result<()>
{
    use irori_extensions::hooks::metadata_v2::{
        IdPattern, MatchBasis, MetadataCallStatus, MetadataFindHit, MetadataFindRequest,
        MetadataRomHashes, is_unreachable_error, sanitize_description_html, verify_find_hits,
    };
    use irori_extensions::{
        AuthPermissions, BrowserOpenHook, EmulatorsProvider, FileAccess, FileGrantTarget,
        FileHandleGrant, FilePickKind, FilePickPermission, FilePickerHook, FilesPermissions,
        HttpBroker, ImagesPermissions, OAuthCallbackHook, SaveAsHook,
    };

    // 1. Metadata v2 pure contracts: IdPattern, sanitize_description_html, verify_find_hits, unreachable
    let pat = IdPattern::compile(r"\b(?:SLUS|SCUS)-\d{5}\b", "SLUS-12345")?;
    assert_eq!(pat.extract_unique("Play SLUS_12345 today"), None);
    assert_eq!(
        pat.extract_unique("Game_SLUS-12345_v1"),
        Some("SLUS-12345".into())
    );
    assert_eq!(pat.extract_unique("SLUS-12345 and SCUS-99999"), None);
    assert!(IdPattern::compile(r"\bA-\d{5}\b", "A-12345").is_err());
    assert!(IdPattern::compile(r"\bSLUS-.*\b", "SLUS-12345").is_err());
    assert!(IdPattern::compile(r"\bSLUS-\d{2}\b", "SLUS-12").is_err());

    assert_eq!(
        sanitize_description_html("<p>Hello <b>World</b><br/></p>")?,
        "<p>Hello <b>World</b><br/></p>"
    );
    assert!(sanitize_description_html("<p onclick=\"x\">bad</p>").is_err());
    assert!(sanitize_description_html("<script>alert(1)</script>").is_err());
    assert!(sanitize_description_html("<p>\u{202e}rtl</p>").is_err());

    let mut req = MetadataFindRequest {
        title: "Doom".into(),
        year: Some(2016),
        hashes: Some(MetadataRomHashes {
            crc32: Some("abcd1234".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    req.ids.insert("steam".into(), "379720".into());
    let checked = verify_find_hits(
        &req,
        vec![
            MetadataFindHit {
                id: "1".into(),
                title: "Doom".into(),
                year: Some(1993),
                matched_by: Some(MatchBasis::ExactTitle),
                matched_value: None,
            },
            MetadataFindHit {
                id: "2".into(),
                title: "Doom".into(),
                year: Some(2016),
                matched_by: Some(MatchBasis::ExactTitle),
                matched_value: None,
            },
            MetadataFindHit {
                id: "3".into(),
                title: "Other".into(),
                year: None,
                matched_by: Some(MatchBasis::Id),
                matched_value: Some("999999".into()),
            },
            MetadataFindHit {
                id: "4".into(),
                title: "Rom".into(),
                year: None,
                matched_by: Some(MatchBasis::Hash),
                matched_value: Some("ABCD1234".into()),
            },
        ],
    );
    assert_eq!(checked[0].matched_by, Some(MatchBasis::Title));
    assert_eq!(checked[1].matched_by, Some(MatchBasis::ExactTitle));
    assert_eq!(checked[2].matched_by, Some(MatchBasis::Title));
    assert_eq!(checked[3].matched_by, Some(MatchBasis::Hash));
    assert!(is_unreachable_error("HTTP 503 service unavailable"));

    // 2. Real irori-ext-host worker exercising PR 2 ops end-to-end
    let h = TestHarness::new()?;
    let caps = h.ext_host.host_capabilities().context("caps")?;
    let _broker: &Arc<HttpBroker> = caps.http_broker();
    let work_dir = h._tmp.path().join("workspace").join("roms");
    std::fs::create_dir_all(&work_dir)?;
    let work_dir_c = work_dir.clone();
    let picker: FilePickerHook = Arc::new(move |_, _| Some(work_dir_c.clone()));
    let save_out = work_dir.join("saved.txt");
    let save_c = save_out.clone();
    let saver: SaveAsHook = Arc::new(move |_, _| Some(save_c.clone()));
    caps.files().set_picker_hook(picker);
    caps.files().set_save_as_hook(saver);
    let browser: BrowserOpenHook = Arc::new(|_| Ok(()));
    let oauth: OAuthCallbackHook =
        Arc::new(|_, _, _| Box::pin(async { Ok(json!({ "code": "abc" })) }));
    let emus: EmulatorsProvider = Arc::new(|| vec![json!({ "id": "snes9x", "name": "Snes9x" })]);
    caps.set_browser_hook(browser);
    caps.set_oauth_hook(oauth);
    caps.set_emulators_provider(emus);

    let ext_id = "community.pr2.all";
    let m = manifest(
        ext_id,
        "1.0.0",
        &[
            "command.run",
            "metadata.find",
            "metadata.fetch",
            "metadata.test",
        ],
        ExtensionPermissions {
            hosts: vec!["https://*.example.org".into()],
            files: FilesPermissions {
                picks: vec![FilePickPermission {
                    id: "roms".into(),
                    purpose: "roms".into(),
                    kind: FilePickKind::Folder,
                    access: FileAccess::ReadWrite,
                    grant: FileGrantTarget::SelfOnly,
                }],
                export: true,
            },
            auth: AuthPermissions {
                web_login: false,
                oauth: true,
            },
            system_hardware: true,
            images: ImagesPermissions {
                palette: true,
                render: true,
            },
            library_read_scopes: vec![
                irori_extensions::LibraryReadScope::Games,
                irori_extensions::LibraryReadScope::Emulators,
            ],
            ..Default::default()
        },
    );
    h.install_and_register(
        m,
        r#"
            irori.registerHook("command.run", async () => {
                const doc = irori.html.parse('<section id="m"><h1 data-id="7">Title &amp; More</h1><li class="x">One</li></section>');
                const picked = await irori.files.pick({ purpose: "roms" });
                await irori.files.writeText({ handle: picked.handle, rel: "a.txt", text: "hi" });
                const rd = await irori.files.readText({ handle: picked.handle, rel: "a.txt" });
                const hw = await irori.system.hardware();
                const emus = await irori.emulators.list();
                const asset = await irori.assets.readText({ path: "hello.txt" });
                const pal = await irori.images.palette({ asset: "px.png", count: 2 });
                const oauth = await irori.auth.oauth({ url: "https://auth.example.org/authorize" });
                return {
                    h1: doc.text('#m > h1'),
                    attr: doc.attr('h1[data-id]', 'data-id'),
                    rd: rd.text,
                    os: hw.os,
                    emu: emus.emulators[0].id,
                    asset: asset.text,
                    color: pal.colors[0],
                    code: oauth.code,
                };
            });
            irori.registerHook("metadata.find", () => ({
                hits: [{ id: "m1", title: "Doom", year: 2016, matched_by: "exact_title" }]
            }));
            irori.registerHook("metadata.fetch", () => ({
                title: "Doom",
                description_html: "<p>Good <b>game</b></p>"
            }));
            irori.registerHook("metadata.test", () => {
                throw new Error("HTTP 503 service unavailable");
            });
        "#,
    )?;
    // Seed bundle assets/
    let bundle_assets = caps.layout().bundle_dir(ext_id).join("assets");
    std::fs::create_dir_all(&bundle_assets)?;
    std::fs::write(bundle_assets.join("hello.txt"), "bundled")?;
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        2,
        2,
        image::Rgba([0x40, 0x60, 0x80, 0xff]),
    ))
    .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)?;
    std::fs::write(bundle_assets.join("px.png"), png)?;
    caps.files()
        .register_bundle_dir(ext_id, caps.layout().bundle_dir(ext_id));

    let res = h
        .ext_host
        .invoke_hook_with_gesture(
            &WorkerKey::default_slot(ext_id),
            "command.run",
            json!({}),
            None,
            Some(5000),
            CancellationToken::new(),
        )
        .await?;
    assert_eq!(res["h1"], "Title & More");
    assert_eq!(res["attr"], "7");
    assert_eq!(res["rd"], "hi");
    assert!(res["os"].is_string());
    assert_eq!(res["emu"], "snes9x");
    assert_eq!(res["asset"], "bundled");
    assert_eq!(res["color"], "#406080");
    assert_eq!(res["code"], "abc");
    let grants: Vec<FileHandleGrant> = caps.files().list_grants(ext_id);
    assert_eq!(grants.len(), 1);

    // Metadata v2 hooks + 503 unreachable does NOT trip kill-switch even after 4 calls
    let found = h
        .ext_host
        .run_metadata_find(ext_id, &req, CancellationToken::new())
        .await;
    assert!(matches!(found, MetadataCallStatus::Ok(ref hits) if hits.len() == 1));
    let fetched = h
        .ext_host
        .run_metadata_fetch(ext_id, "m1", CancellationToken::new())
        .await;
    assert!(
        matches!(fetched, MetadataCallStatus::Ok(ref v) if v["description_html"] == "<p>Good <b>game</b></p>")
    );
    for _ in 0..4 {
        let st = h
            .ext_host
            .run_metadata_test(ext_id, CancellationToken::new())
            .await;
        assert!(matches!(st, MetadataCallStatus::Unreachable(_)));
    }
    assert!(!h.ext_host.is_auto_disabled(ext_id));

    h.ext_host.shutdown().await;
    Ok(())
}
