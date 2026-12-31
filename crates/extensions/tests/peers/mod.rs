//! Exercise both sides through installed, consented helper processes.
use super::*;
#[tokio::test]
async fn peers_require_reciprocal_compatible_grants_and_clear_messages_on_unload() -> Result<()> {
    let h = TestHarness::new()?;
    let linked = |id: &str, peer: &str| {
        manifest_with_perms(
            id,
            id,
            ExtensionPermissions {
                library_read: true,
                peers: vec![peer.into()],
                ..Default::default()
            },
        )
    };
    let source = linked("community.sender", "community.reader@1");
    let reader = linked("community.reader", "community.sender@1");
    let script = r#"irori.registerHook("metadata.resolve",async p=>{
        try {return await irori.callHost("host.peers."+p.method,p.args);}
        catch(e){if (p.method==="status") throw e;return "denied";}
    });"#;
    h.install_and_register(source.clone(), script)?;
    let call = |id: &'static str, method: &'static str, args| {
        h.ext_host
            .invoke_hook(id, "metadata.resolve", json!({"method":method,"args":args}))
    };
    let status = || {
        call(
            "community.sender",
            "status",
            json!({"peer":"community.reader"}),
        )
    };
    let send = |topic: String, value| {
        call(
            "community.sender",
            "publish",
            json!({"peer":"community.reader","topic":topic,"value":value}),
        )
    };
    let read = || {
        call(
            "community.reader",
            "read",
            json!({"peer":"community.sender","topic":"demo"}),
        )
    };
    assert_eq!(status().await?["state"], "unavailable");
    let mut incompatible = reader.clone();
    incompatible.version = "2.1.1".into();
    h.ext_host
        .register_extension(DEFAULT_SLOT_ID, incompatible, script.into());
    assert_eq!(status().await?["state"], "incompatible");
    h.ext_host.register_extension(
        DEFAULT_SLOT_ID,
        linked("community.reader", "community.sender@2"),
        script.into(),
    );
    assert_eq!(status().await?["state"], "not_linked");
    assert_eq!(send("demo".into(), json!(1)).await?, "denied");
    h.ext_host.unload_extension(&reader.id).await?;
    h.install_and_register(reader.clone(), script)?;
    assert_eq!(status().await?["state"], "ready");
    assert_eq!(send("../x".into(), json!(1)).await?, "denied");
    assert_eq!(
        send("demo".into(), json!("x".repeat(4096))).await?,
        "denied"
    );
    assert_eq!(send("demo".into(), json!({"score":10})).await?, true);
    assert_eq!(read().await?, json!({"score":10}));
    for n in 1..8 {
        assert_eq!(send(format!("sample-{n}"), json!(n)).await?, true);
    }
    assert_eq!(send("last".into(), json!(9)).await?, "denied");
    assert_eq!(send("demo".into(), json!(42)).await?, true);
    assert_eq!(read().await?, 42);
    h.ext_host.set_enabled_extensions([reader.id.clone()]);
    assert_eq!(read().await?, "denied");
    h.ext_host.unload_extension(&source.id).await?;
    h.ext_host
        .register_extension(DEFAULT_SLOT_ID, source, script.into());
    assert!(read().await?.is_null());
    Ok(())
}

#[test]
fn peers_refuse_self_duplicate_and_ambiguous_grants() -> Result<()> {
    for targets in [
        vec!["community.sender@1"],
        vec!["community.other@1", "community.other@2"],
        vec!["other@01"],
        vec!["other@*"],
        vec!["other@1.0"],
        vec!["other@1"; 9],
    ] {
        let h = TestHarness::new()?;
        let m = manifest_with_perms(
            "community.sender",
            "Sender",
            ExtensionPermissions {
                peers: targets.into_iter().map(str::to_owned).collect(),
                ..Default::default()
            },
        );
        assert!(h.install_and_register(m, "void 0;").is_err());
    }
    Ok(())
}

#[tokio::test]
async fn paired_examples_survive_an_absent_peer_and_only_send_on_click() -> Result<()> {
    let h = TestHarness::new()?;
    let base =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/extensions/paired");
    let add = |folder: &str| -> Result<()> {
        let root = base.join(folder);
        let m: ExtensionManifest =
            serde_json::from_slice(&std::fs::read(root.join("extension.json"))?)?;
        h.install_and_register(m, &std::fs::read_to_string(root.join("index.js"))?)
    };
    let click = |id: &'static str| {
        h.ext_host.invoke_hook_with_options(
            id,
            "ui.action",
            json!({"action_id":"test","slot":"sidebar_page"}),
            Some("sidebar_page"),
            None,
        )
    };
    add("reader")?;
    assert!(
        click("demo.reader").await?["notice"]
            .as_str()
            .unwrap()
            .contains("Ative")
    );
    add("sender")?;
    assert!(
        click("demo.reader").await?["notice"]
            .as_str()
            .unwrap()
            .contains("Sem sinal")
    );
    assert!(
        click("demo.sender").await?["notice"]
            .as_str()
            .unwrap()
            .contains("enviado")
    );
    assert_eq!(click("demo.reader").await?["notice"], "Sinal recebido!");
    Ok(())
}

#[test]
fn adding_a_peer_or_changing_major_demands_renewed_consent() {
    let before = ExtensionPermissions::default();
    let pair = |major: u8| ExtensionPermissions {
        peers: vec![format!("community.share@{major}")],
        ..Default::default()
    };
    use irori_extensions::PermissionDiff;
    assert!(PermissionDiff::compute(&before, &pair(1)).is_escalation());
    assert!(PermissionDiff::compute(&pair(1), &pair(2)).is_escalation());
    assert!(!PermissionDiff::compute(&pair(1), &before).is_escalation());
}
