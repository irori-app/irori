use super::*;
use gpui_kit::{TestAppContext, VisualTestContext, WindowOptions};
use irori_core::{Paths, Runner};
use irori_services::troubleshoot::{Finding, Fix, LaunchHint, OfferedFix};

fn viewer(cx: &mut TestAppContext) -> (VisualTestContext, Entity<LogViewer>, tempfile::TempDir) {
    cx.executor().allow_parking();
    let root = tempfile::tempdir().unwrap();
    Paths::init(Paths::under(root.path()));
    let b = irori_services::Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let path = root.path().join("history.log");
    let id = GameId::new(Runner::Sideload, "test-diagnosis");
    let (handle, view) = cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        irori_ui::i18n::register(irori_ui::i18n::CATALOGS);
        irori_ui::state::AppState::install(b, cx);
        irori_ui::models::install(cx);
        irori_ui::hooks::install(
            irori_ui::hooks::Hooks {
                play: Some(std::sync::Arc::new(|_, _, _| {})),
                ..Default::default()
            },
            cx,
        );
        gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
            cx.new(|cx| {
                let mut v = LogViewer::new(
                    path,
                    None,
                    LogViewerOptions {
                        game_id: Some(id),
                        ..Default::default()
                    },
                    w,
                    cx,
                );
                v.state = LoadState::Loaded;
                v.lines = Arc::new(vec![
                    game_log::parse_line(0, "Starting"),
                    game_log::parse_line(1, "ERROR Test message"),
                    game_log::parse_line(2, "Exit"),
                ]);
                v.filter = LevelFilter::Warnings;
                v.diagnosis = Some(Diagnosis {
                    findings: vec![Finding {
                        hint: LaunchHint::Wined3d,
                        evidence: vec!["ERROR Test message".into()],
                        evidence_line: Some(1),
                        detail: None,
                        confirmed: true,
                        fixes: vec![Fix::EnableDxvk],
                    }],
                    fixes: vec![OfferedFix {
                        fix: Fix::EnableDxvk,
                        tried: false,
                    }],
                    exit_code: Some(1),
                    ..Default::default()
                });
                v.refilter(cx);
                v
            })
        })
        .unwrap()
    });
    cx.run_until_parked();
    (VisualTestContext::from_window(handle, cx), view, root)
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    draw(cx);
    let bounds = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_click(bounds.center(), Default::default());
    draw(cx);
}

#[gpui_kit::test]
fn diagnostics_review_evidence_reveals_hidden_source(cx: &mut TestAppContext) {
    let (mut vcx, view, _root) = viewer(cx);
    vcx.update(|w, cx| {
        view.read(cx)
            .query
            .clone()
            .update(cx, |q, cx| q.set_value("unmatched", w, cx))
    });
    click(&mut vcx, "diag-show-evidence");
    vcx.read(|cx| {
        let v = view.read(cx);
        let index = v.expanded_row.expect("evidence expanded");
        assert_eq!(v.highlighted_row, Some(index));
        assert_eq!(v.rows[index].entry_idx, 1);
        assert!(v.query.read(cx).value().is_empty());
    });
}

#[gpui_kit::test]
fn diagnostics_review_cancel_before_changing_game(cx: &mut TestAppContext) {
    let (mut vcx, view, _root) = viewer(cx);
    let id = vcx.read(|cx| view.read(cx).options.game_id.clone().unwrap());
    let b = vcx.read(backend);
    let before = b.settings.overrides(&id);
    click(&mut vcx, "lv-fix-primary");
    click(&mut vcx, "diag-fix-cancel");
    assert_eq!(b.settings.overrides(&id).0, before.0);
}

#[gpui_kit::test]
fn diagnostics_review_exits_without_findings(cx: &mut TestAppContext) {
    let (mut vcx, view, _root) = viewer(cx);
    for code in [1, 0] {
        vcx.update(|_, cx| {
            view.update(cx, |v, cx| {
                v.diagnosis = Some(Diagnosis {
                    exit_code: Some(code),
                    ..Default::default()
                });
                cx.notify();
            })
        });
        draw(&mut vcx);
        assert!(
            vcx.debug_bounds("diagnostics-card").is_some(),
            "no verdict for exit {code}"
        );
        assert!(vcx.debug_bounds("lv-fix-primary").is_none());
    }
}

fn suggest(view: &Entity<LogViewer>, cx: &mut VisualTestContext, fix: Fix) {
    cx.update(|_, cx| {
        view.update(cx, |v, cx| {
            let d = v.diagnosis.as_mut().unwrap();
            d.fixes = vec![OfferedFix { fix, tried: false }];
            cx.notify();
        })
    });
}

#[gpui_kit::test]
fn diagnostics_review_permission_warning_and_exact_clipboard_only_on_consent(
    cx: &mut TestAppContext,
) {
    let (mut vcx, view, _root) = viewer(cx);
    // TestPlatform owns an in-memory clipboard. No real command or OS clipboard access.
    for (level, key) in [
        (2, "ui.diagnostics.debug_now"),
        (3, "ui.diagnostics.debug_restart"),
    ] {
        let command = Fix::PtraceScope(level);
        let expected = irori_services::troubleshoot::ptrace_scope_commands(level).join("\n");
        assert_eq!(fix::terminal_command(&command).unwrap(), expected);
        assert_eq!(fix::command_note(&expected), t(key));
        assert_ne!(
            fix::command_note(&expected),
            t("ui.diagnostics.command_note")
        );
        assert_eq!(expected.lines().count(), if level == 2 { 2 } else { 1 });
        suggest(&view, &mut vcx, command);
        vcx.update(|_, cx| {
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("sentinel".into()))
        });
        let clipboard = |vcx: &mut VisualTestContext| {
            vcx.read(|cx| cx.read_from_clipboard().unwrap().text().unwrap())
        };
        click(&mut vcx, "lv-fix-primary");
        assert_eq!(clipboard(&mut vcx), "sentinel");
        click(&mut vcx, "review-cancel");
        assert_eq!(clipboard(&mut vcx), "sentinel");
        click(&mut vcx, "lv-fix-primary");
        click(&mut vcx, "review-accept");
        assert_eq!(clipboard(&mut vcx), expected);
    }
}

fn review_and_undo(
    cx: &mut TestAppContext,
    setting: Fix,
    changes: &[(&str, Option<serde_json::Value>)],
) {
    let (mut vcx, view, _root) = viewer(cx);
    let b = vcx.read(backend);
    let id = vcx.read(|cx| view.read(cx).options.game_id.clone().unwrap());
    b.settings
        .set_game_value(&id, "enableEsync", Some(true.into()));
    b.settings
        .set_game_value(&id, "targetExe", Some("custom.exe".into()));
    let old = b.settings.overrides(&id).0;
    suggest(&view, &mut vcx, setting);
    click(&mut vcx, "lv-fix-primary");
    assert_eq!(b.settings.overrides(&id).0, old);
    click(&mut vcx, "diag-fix-confirm");
    for (key, expected) in changes {
        assert_eq!(b.settings.overrides(&id).0.get(*key), expected.as_ref());
    }
    click(&mut vcx, "diag-undo-link");
    assert_eq!(b.settings.overrides(&id).0, old);
}

#[gpui_kit::test]
fn diagnostics_review_dxvk(cx: &mut TestAppContext) {
    review_and_undo(
        cx,
        Fix::EnableDxvk,
        &[("autoInstallDxvk", Some(true.into()))],
    );
}
#[gpui_kit::test]
fn diagnostics_review_vkd3d(cx: &mut TestAppContext) {
    review_and_undo(
        cx,
        Fix::EnableVkd3d,
        &[("autoInstallVkd3d", Some(true.into()))],
    );
}
#[gpui_kit::test]
fn diagnostics_review_fsync_restores_explicit_and_inherited(cx: &mut TestAppContext) {
    review_and_undo(
        cx,
        Fix::UseFsync,
        &[
            ("enableEsync", Some(false.into())),
            ("enableFsync", Some(true.into())),
        ],
    );
}
#[gpui_kit::test]
fn diagnostics_review_executable(cx: &mut TestAppContext) {
    review_and_undo(cx, Fix::ClearTargetExe, &[("targetExe", None)]);
}
#[gpui_kit::test]
fn diagnostics_review_runtime(cx: &mut TestAppContext) {
    review_and_undo(
        cx,
        Fix::SteamRuntime,
        &[("steamRuntime", Some("umu-scout".into()))],
    );
}
#[gpui_kit::test]
fn diagnostics_review_galaxy(cx: &mut TestAppContext) {
    review_and_undo(
        cx,
        Fix::LaunchViaGogGalaxy,
        &[("iroriGogLaunchMode", Some("galaxy".into()))],
    );
}
#[gpui_kit::test]
fn diagnostics_review_anticheat(cx: &mut TestAppContext) {
    review_and_undo(
        cx,
        Fix::AntiCheatRuntimes,
        &[
            ("eacRuntime", Some(true.into())),
            ("battlEyeRuntime", Some(true.into())),
        ],
    );
}

#[gpui_kit::test]
fn diagnostics_review_cancel_targets_owned_work_only_until_completion(cx: &mut TestAppContext) {
    use irori_core::CancellationToken;
    let (mut vcx, view, _root) = viewer(cx);
    let own = CancellationToken::new();
    let other = CancellationToken::new();
    vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.applying_fix = true;
            v.fix_cancel = Some(own.clone());
            cx.notify();
        })
    });
    click(&mut vcx, "lv-fix-cancel");
    assert!(own.is_cancelled());
    assert!(!other.is_cancelled());
    assert!(vcx.read(|cx| view.read(cx).applying_fix));
    assert!(vcx.debug_bounds("lv-fix-cancel").is_none());
    vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.fix_cancel = None;
            v.cancel_fix(cx);
            assert!(v.applying_fix);
            cx.notify();
        })
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("lv-fix-cancel").is_none());
    assert!(vcx.debug_bounds("lv-fix-primary").is_none());
}

#[gpui_kit::test]
fn diagnostics_review_offline_verification_cannot_start(cx: &mut TestAppContext) {
    let (mut vcx, view, _root) = viewer(cx);
    let b = vcx.read(backend);
    b.set_working_offline(true);
    suggest(&view, &mut vcx, Fix::VerifyFiles);
    click(&mut vcx, "lv-fix-primary");
    assert!(vcx.debug_bounds("diag-fix-confirm").is_none());
    assert!(!vcx.read(|cx| view.read(cx).applying_fix));
}

#[gpui_kit::test]
fn diagnostics_review_misaligned_tail_never_points_at_unrelated_line(cx: &mut TestAppContext) {
    let (mut vcx, view, _root) = viewer(cx);
    vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.diagnosis.as_mut().unwrap().findings[0].evidence_line = Some(0);
            v.refilter(cx);
        })
    });
    click(&mut vcx, "diag-show-evidence");
    vcx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.rows[v.expanded_row.unwrap()].entry_idx, 1);
    });
    vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.lines = Arc::new(vec![game_log::parse_line(0, "unrelated")]);
            v.refilter(cx);
        })
    });
    click(&mut vcx, "diag-show-evidence");
    assert!(vcx.read(|cx| view.read(cx).highlighted_row.is_none()));
    click(&mut vcx, "review-cancel");
}

#[gpui_kit::test]
fn diagnostics_review_other_build_can_be_undone_after_clean_exit(cx: &mut TestAppContext) {
    let (mut vcx, view, _root) = viewer(cx);
    let b = vcx.read(backend);
    let id = vcx.read(|cx| view.read(cx).options.game_id.clone().unwrap());
    let old = b.settings.overrides(&id).0;
    let alt = WineInstallation {
        name: "Version B".into(),
        bin: "/tmp/irori-mock-build".into(),
        ..Default::default()
    };
    vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.alt_wine = Some(alt.clone());
            v.diagnosis.as_mut().unwrap().fixes.clear();
            cx.notify();
        })
    });
    click(&mut vcx, "lv-fix-primary");
    click(&mut vcx, "diag-fix-confirm");
    assert_eq!(
        b.settings.overrides(&id).0["wineVersion"],
        serde_json::json!(alt)
    );
    vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.diagnosis = Some(Diagnosis {
                exit_code: Some(0),
                ..Default::default()
            });
            cx.notify();
        })
    });
    click(&mut vcx, "diag-undo-link");
    assert_eq!(b.settings.overrides(&id).0, old);
}

#[gpui_kit::test]
fn diagnostics_review_long_running_steps_do_not_start_until_confirmed(cx: &mut TestAppContext) {
    let (mut vcx, view, _root) = viewer(cx);
    for fix in [
        Fix::Winetricks(vec!["vcrun2022"]),
        Fix::ApplyGamingProfile,
        Fix::StopWineserver,
        Fix::OpenRedistUrl {
            label: "Example",
            url: "https://example.invalid",
        },
    ] {
        suggest(&view, &mut vcx, fix);
        click(&mut vcx, "lv-fix-primary");
        click(&mut vcx, "diag-fix-cancel");
        assert!(!vcx.read(|cx| view.read(cx).applying_fix));
    }
    vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.diagnosis.as_mut().unwrap().fixes.clear();
            v.pending_bundled = vec!["example.exe".into()];
            cx.notify();
        })
    });
    click(&mut vcx, "lv-fix-primary");
    click(&mut vcx, "diag-fix-cancel");
    assert!(!vcx.read(|cx| view.read(cx).applying_fix));
}
