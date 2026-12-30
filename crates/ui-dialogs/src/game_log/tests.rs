use std::path::Path;

use super::*;

#[test]
fn levels_avoid_substring_false_positives() {
    assert_eq!(
        LineLevel::of("0124:err:module:load failed"),
        LineLevel::Error
    );
    assert_eq!(
        LineLevel::of("2026-11-28T11:32:01.000Z  ERROR irori: boom"),
        LineLevel::Error
    );
    assert_eq!(LineLevel::of("[ERROR] launch failed"), LineLevel::Error);
    assert_eq!(LineLevel::of("0124:fixme:ntdll:stub"), LineLevel::Warning);
    assert_eq!(LineLevel::of("WARN something slow"), LineLevel::Warning);
    // Must not false-positive on "override", "deferred", or "stderr".
    assert_eq!(
        LineLevel::of("Prefix override=d3d12 (stderr attached)"),
        LineLevel::Info
    );
    assert_eq!(
        LineLevel::of("info: VK_KHR_surface not deferred"),
        LineLevel::Info
    );
}

#[test]
fn parses_tracing_wine_and_dxvk_lines() {
    let t = parse_line(
        0,
        "2026-11-28T11:32:01.386469Z  INFO irori_services::updates: Registered tools",
    );
    assert_eq!(t.level, LineLevel::Info);
    assert_eq!(t.ts_short.as_deref(), Some("11:32:01"));
    assert_eq!(t.module.as_ref(), "irori_services::updates");
    assert_eq!(t.message.as_ref(), "Registered tools");

    let w = parse_line(
        1,
        "0124:fixme:ntdll:NtQuerySystemInformation info_class 0x10",
    );
    assert_eq!(w.level, LineLevel::Warning);
    assert_eq!(w.module.as_ref(), "wine:ntdll");
    assert!(w.message.starts_with("fixme:"));

    let d = parse_line(2, "info:  DXVK: v2.5.3");
    assert_eq!(d.level, LineLevel::Info);
    assert_eq!(d.module.as_ref(), "dxvk");
    assert_eq!(d.message.as_ref(), "DXVK: v2.5.3");
}

#[test]
fn collapses_consecutive_duplicates_and_filters_problems() {
    let raw = [
        "2026-11-28T11:32:05.596151Z  INFO irori_epic: Epic library: 659 apps",
        "2026-11-28T11:32:43.799630Z  INFO irori_epic: Epic library: 659 apps",
        "2026-11-28T11:32:44.000000Z  WARN irori_epic::extra: Failed to get info from Epic API: HTTP status client error (404 Not Found) for url (https://store-content.ak.epicgames.com/x)",
        "2026-11-28T11:32:45.000000Z  ERROR gpui::asset_cache: Failed to load asset: Other(loading image asset from \"https://cdn2.unrealengine.com/x\")",
        "2026-11-28T11:32:46.000000Z  ERROR irori_gog: Auth failed",
    ];
    let lines: Vec<ParsedLine> = raw
        .iter()
        .enumerate()
        .map(|(i, l)| parse_line(i, l))
        .collect();
    let all = build_rows(&lines, 0, false, "");
    assert_eq!(all.len(), 4);
    assert_eq!(all[0].count, 2);

    let v = verdict(&lines, 0);
    assert_eq!(
        v,
        Verdict {
            errors: 1,
            warnings: 0,
            harmless: 2,
        }
    );

    let only_problems = build_rows(&lines, 0, true, "");
    assert_eq!(only_problems.len(), 1);
    assert_eq!(only_problems[0].entry_idx, 4);

    let searched = build_rows(&lines, 0, true, "auth");
    assert_eq!(searched.len(), 1);
    assert!(build_rows(&lines, 0, true, "epic").is_empty());
}

#[test]
fn friendly_source_maps_known_modules_and_falls_back() {
    irori_ui::i18n::register(irori_ui::i18n::CATALOGS);
    assert_eq!(friendly_source("irori_epic::extra").as_ref(), "Epic");
    assert_eq!(friendly_source("irori_gog::api").as_ref(), "GOG");
    assert_eq!(friendly_source("wine:module").as_ref(), "Wine");
    assert_eq!(
        friendly_source("irori_services_metadata::media::ffmpeg").as_ref(),
        t("ui.logs.source.media").as_ref()
    );
    assert_eq!(
        friendly_source("irori_services::ffmpeg").as_ref(),
        t("ui.logs.source.media").as_ref()
    );
    assert_eq!(friendly_source("custom::sub::mod").as_ref(), "custom::mod");
    assert!(!friendly_source("gpui_windows::directx").is_empty());
    assert!(!friendly_source("output").is_empty());
}

#[test]
fn verdict_marks_harmless_epic_and_image_entries_clean_but_keeps_real_errors() {
    let harmless_session = [
        "2026-12-09T18:42:59.664Z  INFO irori: Irori 1.5.0 starting",
        "2026-12-09T18:44:16.263Z  WARN irori_epic::extra: Failed to get info from Epic API: HTTP status client error (404 Not Found)",
        "2026-12-09T18:44:18.467Z  WARN irori_epic::extra: Failed to get info from Epic API: HTTP status client error (404 Not Found)",
        "2026-12-09T18:44:33.903Z  ERROR gpui::asset_cache: Failed to load asset: Other(loading image asset)",
    ];
    let lines: Vec<ParsedLine> = harmless_session
        .iter()
        .enumerate()
        .map(|(i, l)| parse_line(i, l))
        .collect();
    let v = verdict(&lines, 0);
    assert_eq!(v.errors, 0);
    assert_eq!(v.warnings, 0);
    assert_eq!(v.harmless, 3);

    let real_err = [parse_line(
        0,
        "0124:err:module:import_dll Library MSVCP140.dll not found",
    )];
    let v2 = verdict(&real_err, 0);
    assert_eq!(v2.errors, 1);
    assert_eq!(v2.harmless, 0);
}

#[test]
fn finds_case_insensitive_highlight_ranges() {
    let ranges = find_highlight_ranges("Library VCRUNTIME140_1.dll not found", "vcruntime");
    assert_eq!(ranges, vec![8..17]);
}

#[test]
fn tail_parsing() {
    let t = parse_tail("partial\na\nb\nc", true, 10);
    assert!(t.truncated);
    assert_eq!(t.lines.len(), 3);
    assert_eq!(t.lines[0].1.as_ref(), "a");
    let t = parse_tail("a\nb\nc\nd", false, 2);
    assert!(t.truncated);
    assert_eq!(
        t.lines.iter().map(|l| l.1.as_ref()).collect::<Vec<_>>(),
        vec!["c", "d"]
    );
    let t = parse_tail("a\nb", false, 10);
    assert!(!t.truncated);
}

#[test]
fn filters_lines_by_level_and_text() {
    let lines = parse_tail(
        "Descriptor heap\nerr: descriptor lost\nStarted\nwarn: slow",
        false,
        10,
    )
    .lines;
    assert_eq!(visible_lines(&lines, false, "", false), vec![0, 1, 2, 3]);
    assert_eq!(
        visible_lines(&lines, false, "DESCRIPTOR", false),
        vec![0, 1]
    );
    assert_eq!(visible_lines(&lines, false, "descriptor", true), vec![2, 3]);
    assert_eq!(visible_lines(&lines, true, "", false), vec![1, 3]);
    assert_eq!(visible_lines(&lines, true, "descriptor", false), vec![1]);
    assert_eq!(visible_lines(&lines, true, "descriptor", true), vec![3]);
    assert_eq!(visible_lines(&lines, false, "  ", true), vec![0, 1, 2, 3]);
}

#[tokio::test(flavor = "current_thread")]
async fn reads_missing_and_present_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("game.log");
    assert!(read_tail(&path, 10).await.unwrap().is_none());
    assert!(stamp(&path).await.is_none());
    std::fs::write(&path, "one\nerr: two\n").unwrap();
    assert_eq!(stamp(&path).await.map(|s| s.0), Some(13));
    let tail = read_tail(&path, 10).await.unwrap().unwrap();
    assert_eq!(tail.lines.len(), 2);
    assert_eq!(tail.lines[1].0, LineLevel::Error);
}

#[test]
fn hides_header_and_wine_fixme_noise_and_builds_issue_bundle() {
    let raw = [
        "{\"wineVersion\":{\"name\":\"GE-Proton9-22\"}}",
        "Launch command: umu-run game.exe",
        "0124:fixme:ntdll:NtQuerySystemInformation stub",
        "0124:err:module:import_dll Library MSVCP140.dll not found",
    ];
    let lines: Vec<ParsedLine> = raw
        .iter()
        .enumerate()
        .map(|(i, l)| parse_line(i, l))
        .collect();
    let summary = extract_launch_summary(&lines);
    assert_eq!(summary.output_start, 2);
    assert_eq!(summary.runtime.as_deref(), Some("GE-Proton9-22"));
    let rows = build_rows(&lines, summary.output_start, false, "");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].entry_idx, 3);

    let env = irori_services::DiagnosticEnv {
        version: "1.8.0",
        install_format: "AppImage",
        os: "CachyOS Linux".into(),
        arch: "x86_64",
        kernel: Some("6.14.2".into()),
        desktop: Some("KDE (wayland)".into()),
    };
    let bundle = build_issue_bundle(
        &env,
        Some("Dead Island 2"),
        summary.runtime.as_deref(),
        &["Missing MSVCP140.dll (vcrun2022)".into()],
        &lines,
        &rows,
        Some(Path::new("/home/edward")),
    );
    assert!(bundle.contains("- Irori: 1.8.0 (AppImage)"));
    assert!(bundle.contains("- OS: CachyOS Linux (x86_64, kernel 6.14.2)"));
    assert!(bundle.contains("- Desktop: KDE (wayland)"));
    assert!(bundle.contains("Dead Island 2"));
    assert!(bundle.contains("GE-Proton9-22"));
    assert!(bundle.contains("MSVCP140.dll"));
}

#[test]
fn upload_env_header_prepends_only_when_missing_or_truncated() {
    let env = irori_services::DiagnosticEnv {
        version: "1.8.0",
        install_format: "Flatpak",
        os: "Fedora Linux 42".into(),
        arch: "x86_64",
        kernel: Some("6.14.2".into()),
        desktop: Some("GNOME (wayland)".into()),
    };

    let launcher_log = "2026-12-23T13:00:00Z  INFO irori: Irori 1.7.0 (Flatpak) starting\n";
    assert_eq!(env.ensure_upload_header(launcher_log, false), launcher_log);

    let game_log = "Irori 1.8.0 (Flatpak) — Hades II (legendary:hades2)\nStarted: now\n";
    assert_eq!(env.ensure_upload_header(game_log, false), game_log);

    let install_log = "downloading chunk 1/10\nerr: checksum mismatch\n";
    let stamped = env.ensure_upload_header(install_log, false);
    assert!(stamped.starts_with("# Irori 1.8.0 (Flatpak)\n# OS: Fedora Linux 42"));
    assert!(stamped.contains("# Desktop: GNOME (wayland)\n\n"));
    assert!(stamped.ends_with(install_log));

    let truncated_log = "INFO irori: Irori 1.8.0 mentioned mid-tail\n";
    let stamped_trunc = env.ensure_upload_header(truncated_log, true);
    assert!(stamped_trunc.starts_with("# Irori 1.8.0 (Flatpak)\n"));
}
