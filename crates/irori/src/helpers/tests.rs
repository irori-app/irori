use super::*;

#[test]
fn log_filter_always_disables_nested_comet_targets() {
    use tracing_subscriber::Layer as _;
    use tracing_subscriber::layer::SubscriberExt as _;

    let filter = log_filter_from(
        "info",
        Some("debug,comet=trace,comet::api::gog::users=trace,comet[req]=debug"),
    );
    let subscriber = tracing_subscriber::registry().with(
        tracing_subscriber::fmt::layer()
            .with_writer(std::io::sink)
            .with_filter(filter),
    );
    let _guard = tracing::subscriber::set_default(subscriber);
    assert!(
        !tracing::enabled!(target: "comet::api::gog::users", tracing::Level::ERROR),
        "nested comet::* ERROR events must be suppressed even with explicit IRORI_LOG target"
    );
    assert!(
        !tracing::enabled!(target: "comet::api::gog::users", tracing::Level::TRACE),
        "nested comet::* TRACE events must be suppressed even with explicit IRORI_LOG target"
    );
    assert!(
        tracing::enabled!(target: "irori::helpers", tracing::Level::DEBUG),
        "non-comet DEBUG events from IRORI_LOG remain enabled"
    );
    drop(_guard);

    let only_comet = log_filter_from("info", Some("comet::api=trace"));
    let subscriber = tracing_subscriber::registry().with(
        tracing_subscriber::fmt::layer()
            .with_writer(std::io::sink)
            .with_filter(only_comet),
    );
    let _guard = tracing::subscriber::set_default(subscriber);
    assert!(
        !tracing::enabled!(target: "comet::api", tracing::Level::ERROR),
        "comet-only IRORI_LOG must still suppress comet::api"
    );
    assert!(
        tracing::enabled!(target: "irori::helpers", tracing::Level::INFO),
        "comet-only IRORI_LOG falls back to default INFO level"
    );
}

fn init_isolated_backend() -> (irori_services::Backend, std::path::PathBuf) {
    let dir = Box::leak(Box::new(tempfile::tempdir().expect("tempdir")));
    let _ = irori_core::Paths::init(irori_core::Paths::under(dir.path()));
    let state_dir = irori_core::Paths::get().state_dir();
    irori_extensions::BootSentinel::clear_after_first_frame(&state_dir);
    let backend =
        irori_services::Backend::start_for_tests(|_, _| vec![]).expect("isolated backend");
    (backend, state_dir)
}

#[gpui_kit::test]
fn boot_honors_explicit_icons_with_and_without_a_desktop_theme(cx: &mut gpui_kit::TestAppContext) {
    let (backend, _) = init_isolated_backend();
    let root = backend.packs.packs_root();
    for (id, icon) in [("example.desktop", "pause"), ("example.icons", "play")] {
        let dir = root.join(id);
        std::fs::create_dir_all(dir.join("icons")).unwrap();
        std::fs::write(dir.join("manifest.json"),format!(r##"{{
            "manifest_version":2,"id":"{id}","name":"Pack","version":"1.0",
            "seed":{{"background":"#111722","surface":"#202A36","foreground":"#EBF6FA","accent":"#73E3BF"}}
        }}"##)).unwrap();
        std::fs::write(dir.join(format!("icons/{icon}.svg")),
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M1 1L8 8Z"/></svg>"#).unwrap();
    }
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        for primary in [Some("example.desktop".to_string()), None] {
            backend.settings.update_app(|s| {
                s.ui.pack_slots.primary_pack = primary;
                s.ui.pack_slots.icon_pack = Some("example.icons".into());
            });
            let icons = crate::icons::IconOverlayHandle::default();
            apply_boot_safety(&crate::cli::Cli::default(), icons.clone(), &backend, cx);
            assert!(icons.0.read().get("icons/play.svg").is_some());
            assert!(icons.0.read().get("icons/pause.svg").is_none());
        }
    });
}

#[gpui_kit::test]
fn apply_boot_safety_safe_mode_strips_theme_and_suppresses_ext_host(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (backend, state_dir) = init_isolated_backend();
    backend.settings.update_app(|s| {
        s.ui.theme = irori_settings_schema::ThemePreference::Dark;
        s.ui.theme_name = "Catppuccin Mocha".into();
        s.enabled_extensions = vec!["community.hltb".into()];
    });

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        let cli = crate::cli::Cli {
            safe_mode: true,
            ..Default::default()
        };
        apply_boot_safety(
            &cli,
            crate::icons::IconOverlayHandle::default(),
            &backend,
            cx,
        );
    });
    cx.run_until_parked();

    assert!(backend.ext_host.is_suppressed());
    assert!(backend.boot_guard.is_suppressed());
    assert!(!irori_extensions::BootSentinel::sentinel_path(&state_dir).exists());
    assert!(arm_boot_sentinel(&backend).is_none());
    assert!(!irori_extensions::BootSentinel::sentinel_path(&state_dir).exists());
}

#[gpui_kit::test]
fn boot_sentinel_start_hidden_enabled_extensions_and_first_frame_clear(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (backend, state_dir) = init_isolated_backend();
    let sentinel = irori_extensions::BootSentinel::sentinel_path(&state_dir);
    backend.settings.update_app(|s| {
        s.ui.theme = irori_settings_schema::ThemePreference::Dark;
        s.ui.theme_name = "Catppuccin Mocha".into();
        s.enabled_extensions = vec!["community.hltb".into()];
    });
    backend
        .ext_host
        .set_enabled_extensions(["community.deals".to_string()]);

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        let cli = crate::cli::Cli::default();
        apply_boot_safety(
            &cli,
            crate::icons::IconOverlayHandle::default(),
            &backend,
            cx,
        );
    });
    cx.run_until_parked();

    // Hidden startup (`--minimized` / `start_in_tray`) does not arm before a window opens.
    assert!(!backend.ext_host.is_suppressed());
    assert!(!sentinel.exists());

    // First window open arms sentinel with active pack and actual enabled extensions.
    let armed = arm_boot_sentinel(&backend);
    assert_eq!(armed.as_deref(), Some(state_dir.as_path()));
    assert!(sentinel.is_file());
    let record: irori_extensions::boot_sentinel::SentinelRecord =
        serde_json::from_slice(&std::fs::read(&sentinel).expect("read sentinel"))
            .expect("parse sentinel");
    assert_eq!(record.active_pack.as_deref(), Some("Catppuccin Mocha"));
    assert_eq!(
        record.enabled_extensions,
        vec!["community.deals".to_string(), "community.hltb".to_string()]
    );

    // Scheduling clear does not clear on `cx.defer` / `run_until_parked` before GPU paint.
    let vcx = cx.add_empty_window();
    vcx.update(|window, _| {
        clear_after_first_paint(armed, window);
    });
    vcx.run_until_parked();
    assert!(
        sentinel.is_file(),
        "boot sentinel must survive cx.defer before first frame"
    );

    // First next-frame callback fires before frame 1 GPU present; sentinel must remain armed.
    vcx.update(|window, cx| {
        assert_eq!(window.simulate_next_frame(cx), 1);
    });
    assert!(
        sentinel.is_file(),
        "boot sentinel must stay armed through frame 1 GPU present"
    );

    // Second next-frame callback fires strictly after frame 1 GPU present and clears sentinel.
    vcx.update(|window, cx| {
        assert_eq!(window.simulate_next_frame(cx), 1);
    });
    assert!(
        !sentinel.exists(),
        "boot sentinel must clear after the first rendered frame"
    );
}

#[tokio::test]
async fn backend_shutdown_clears_armed_pre_paint_boot_sentinel() {
    let (backend, state_dir) = init_isolated_backend();
    let sentinel = irori_extensions::BootSentinel::sentinel_path(&state_dir);
    backend.settings.update_app(|s| {
        s.enabled_extensions = vec!["community.store".into()];
    });

    let _ = backend.boot_guard.begin_startup(false);
    assert!(arm_boot_sentinel(&backend).is_some());
    assert!(sentinel.is_file());

    backend.shutdown().await;
    assert!(
        !sentinel.exists(),
        "Backend::shutdown must clear an armed pre-paint boot sentinel"
    );
}

#[gpui_kit::test]
fn safe_mode_suppresses_pack_slots_and_pack_dev_startup_packs(cx: &mut gpui_kit::TestAppContext) {
    let (backend, _) = init_isolated_backend();
    let pack_dir = tempfile::tempdir().expect("pack tempdir");
    std::fs::write(
        pack_dir.path().join("manifest.json"),
        r##"{
            "manifest_version": 2,
            "name": "Dev Pack",
            "seed": {
                "background": "#121016",
                "surface": "#1c1824",
                "foreground": "#f3effa",
                "accent": "#ff6b2c"
            }
        }"##,
    )
    .expect("write manifest");

    backend.settings.update_app(|s| {
        s.ui.pack_slots.primary_pack = Some("community.ember-dusk".into());
    });

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        let cli = crate::cli::Cli {
            safe_mode: true,
            pack_dev: Some(pack_dir.path().to_path_buf()),
            ..Default::default()
        };
        apply_boot_safety(
            &cli,
            crate::icons::IconOverlayHandle::default(),
            &backend,
            cx,
        );
    });
    cx.run_until_parked();

    assert!(backend.boot_guard.is_suppressed());
    assert_eq!(cx.read(irori_ui::pack_theme::active_pack_revision), 0);
}

#[gpui_kit::test]
fn apply_boot_safety_recovered_from_trial_crash_preserves_discarded_trial_for_shell_notice(
    cx: &mut gpui_kit::TestAppContext,
) {
    // The restart uses a real backend whose I/O executor wakes GPUI.
    cx.executor().allow_parking();
    let (_prev_backend, state_dir) = init_isolated_backend();
    let trial_id = "community.trial-crash";
    irori_extensions::BootSentinel::arm_trial(&state_dir, trial_id).expect("arm trial sentinel");

    let backend =
        irori_services::Backend::start_for_tests(|_, _| vec![]).expect("isolated backend");
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        let cli = crate::cli::Cli::default();
        apply_boot_safety(
            &cli,
            crate::icons::IconOverlayHandle::default(),
            &backend,
            cx,
        );
    });
    cx.run_until_parked();

    assert!(
        !backend.boot_guard.is_suppressed(),
        "trial crash recovery must keep installed packs and extensions intact"
    );
    assert!(!backend.ext_host.is_suppressed());
    assert_eq!(
        backend.boot_guard.discarded_trial().as_deref(),
        Some(trial_id),
        "apply_boot_safety must not consume discarded_trial before AppShell displays the notice"
    );
    assert_eq!(
        backend.boot_guard.take_discarded_trial().as_deref(),
        Some(trial_id)
    );
    assert!(backend.boot_guard.take_discarded_trial().is_none());
}
