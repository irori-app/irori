use super::*;

#[tokio::test]
#[ignore = "requires installed Next, Vulkan and a desktop session"]
async fn installed_next_cube() -> Result<()> {
    let mut p = irori_settings_schema::MangoHudProfile {
        gpu_stats: true,
        gpu_junction_temp: true,
        gpu_mem_temp: true,
        vram: true,
        frame_timing: true,
        fps: true,
        frametime: true,
        orientation: irori_settings_schema::HudOrientation::Horizontal,
        next_auto_wrap: true,
        gpu_core_clock: true,
        gpu_power: true,
        cpu_stats: true,
        cpu_mhz: true,
        ram: true,
        ..Default::default()
    };
    set_display_size(960, 600);
    let (sender, rx) = std::sync::mpsc::channel();
    let run = live_test(preview_config(&p, Some(60)), rx);
    let change = async move {
        tokio::time::sleep(std::time::Duration::from_millis(1300)).await;
        p.ungrouped = true;
        sender
            .send(CubeCommand::Profile(
                preview_config(&p, Some(144)),
                "Delete".into(),
            ))
            .unwrap();
        // Keep the sender alive past the previous 300-frame shutdown.
        tokio::time::sleep(std::time::Duration::from_secs(8)).await;
        sender
            .send(CubeCommand::Toggle)
            .expect("cube closed before stop");
    };
    let (result, ()) = tokio::join!(run, change);
    result
}

#[test]
fn next_values_keep_separate_colors() {
    let mut p = irori_settings_schema::MangoHudProfile {
        gpu_stats: true,
        gpu_temp: true,
        palette: irori_settings_schema::HudColorPalette::Custom,
        ..Default::default()
    };
    p.value_colors.insert("gpu_temp".into(), "12AB34".into());
    p.value_colors.insert("gpu_stats".into(), "56CD78".into());
    let config: serde_json::Value = serde_json::from_str(&super::preview_config(&p, None)).unwrap();
    let rows = config["windows"][0]["table"]["rows"].as_array().unwrap();
    for (name, hex) in [("LOAD", "56CD78"), ("TEMP", "12AB34")] {
        assert!(
            rows.iter()
                .flat_map(|row| row.as_array().unwrap())
                .any(|cell| cell["value"][0] == "GPU"
                    && cell["value"][2] == name
                    && cell["color"] == hex)
        );
    }
}

#[tokio::test]
#[ignore = "uses upstream releases, private D-Bus and Vulkan"]
async fn managed_roundtrip() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let d = temp.path().to_owned();
    let installed = run_in(d.clone(), Action::Install(false), None).await?;
    assert!(installed.current.is_some());
    assert!(!installed.automatic);
    let active = installed.current.clone();
    let mut broken = installed.clone();
    let bad = Version {
        tag: "v0.8.5-rc1".into(),
        digest: "a".repeat(64),
    };
    fs::write(path(&d, &bad)?, b"incomplete")?;
    broken.previous = Some(bad);
    save(&d, &broken)?;
    assert!(run_in(d.clone(), Action::Rollback, None).await.is_err());
    assert_eq!(read(&d)?.current, active);
    assert!(
        run_in(d.clone(), Action::Automatic(true), None)
            .await?
            .automatic
    );
    assert!(
        !run_in(d.clone(), Action::Automatic(false), None)
            .await?
            .automatic
    );
    run_in(
        d.clone(),
        Action::Test,
        Some(preview_config(&Default::default(), Some(60))),
    )
    .await?;
    assert!(run_in(d, Action::Remove, None).await?.current.is_none());
    Ok(())
}

#[test]
fn scheduled_updates_only_advance_rc_versions() {
    let v = |s: &str| Version {
        tag: s.into(),
        digest: "a".repeat(64),
    };
    let a = v("v0.8.5-rc2");
    assert!(advances(&a, &v("v0.8.5-rc10")));
    assert!(!advances(&a, &a));
    assert!(!advances(&a, &v("v0.8.4-rc3")));
    assert!(!advances(&a, &v("v0.9.0-nightly")));
}

#[test]
fn only_beta_with_valid_digest() {
    let release = |prerelease, digest: &str| Release {
        tag_name: "v1-rc1".into(),
        prerelease,
        draft: false,
        assets: vec![Asset {
            name: "MangoHud-1.tar.gz".into(),
            digest: Some(format!("sha256:{digest}")),
            size: 800,
        }],
    };
    assert!(
        newest(vec![
            release(false, &"a".repeat(64)),
            release(true, "broken")
        ])
        .is_err()
    );
    assert!(newest(vec![release(true, &"a".repeat(64))]).is_ok());
}

#[test]
fn state_survives_abandoned_stage() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = State::default();
    let v = |tag: &str| Version {
        tag: tag.into(),
        digest: "a".repeat(64),
    };
    s.activate(v("one"));
    s.activate(v("two"));
    save(dir.path(), &s).unwrap();
    s.activate(v("unfinished"));
    let saved = read(dir.path()).unwrap();
    assert_eq!(saved.current, Some(v("two")));
    assert_eq!(saved.previous, Some(v("one")));
    assert!(!saved.due());
    assert!(
        path(
            dir.path(),
            &Version {
                tag: "".into(),
                digest: "../foo".into()
            }
        )
        .is_err()
    );
}
