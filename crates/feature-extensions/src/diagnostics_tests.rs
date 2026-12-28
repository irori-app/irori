use std::sync::OnceLock;

use gpui_kit::{
    AppContext as _, Bounds, Context, IntoElement, Render, TestAppContext, VisualTestContext,
    Window, WindowBounds, WindowOptions, px, size,
};
use irori_core::Paths;
use irori_packs::{
    ContrastMeasurement, DiagnosticFix, DiagnosticSeverity, DiscoveredSummary, PackDiagnostic,
    ValidationProfile, ValidationReport, validate_pack_dir,
};
use irori_services::Backend;

use super::*;

fn init_test_paths() {
    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
    let _ = ROOT.get_or_init(|| {
        let tmp = tempfile::tempdir().expect("create temp test paths dir");
        let _ = Paths::init(Paths::under(tmp.path()));
        tmp
    });
}

fn diag_contrast_error(field: &str, measured: f64, required: f64) -> PackDiagnostic {
    PackDiagnostic {
        severity: DiagnosticSeverity::Error,
        code: "contrast.too_low".into(),
        field_path: field.into(),
        message: "low contrast".into(),
        contrast: Some(ContrastMeasurement {
            measured,
            required,
            foreground: "#222026".into(),
            background: "#121016".into(),
        }),
        fix: Some(DiagnosticFix::ReplaceColor {
            field_path: field.into(),
            old_value: "#222026".into(),
            new_value: "#d0ced6".into(),
        }),
    }
}

fn diag_warning(field: &str) -> PackDiagnostic {
    PackDiagnostic {
        severity: DiagnosticSeverity::Warning,
        code: "manifest.hint".into(),
        field_path: field.into(),
        message: "recommended field missing".into(),
        contrast: None,
        fix: None,
    }
}

#[test]
fn groups_diagnostics_by_severity_and_counts_fixable_items() {
    let diags = vec![
        diag_warning("description"),
        diag_contrast_error("seed.foreground", 1.35, 4.5),
        PackDiagnostic {
            severity: DiagnosticSeverity::Error,
            code: "svg.invalid".into(),
            field_path: "icons/play.svg".into(),
            message: "forbidden script tag".into(),
            contrast: None,
            fix: None,
        },
        diag_contrast_error("seed.accent", 2.1, 3.0),
    ];

    let grouped = group_diagnostics(&diags);
    assert_eq!(grouped.errors.len(), 3);
    assert_eq!(grouped.warnings.len(), 1);
    assert_eq!(grouped.summary.error_count, 3);
    assert_eq!(grouped.summary.warning_count, 1);
    assert_eq!(grouped.summary.fixable_count, 2);
    assert_eq!(count_auto_fixes(&diags), 2);
}

#[test]
fn summarize_report_matches_grouped_counts() {
    let report = ValidationReport {
        profile: ValidationProfile::HubStrict,
        pack_id: Some("community.test".into()),
        diagnostics: vec![
            diag_contrast_error("seed.foreground", 1.8, 4.5),
            diag_warning("author"),
        ],
        discovered_assets: DiscoveredSummary::default(),
    };
    let summary = summarize_report(&report);
    assert_eq!(
        summary,
        DiagnosticsPanelState {
            error_count: 1,
            warning_count: 1,
            fixable_count: 1,
        }
    );
}

#[test]
fn formats_contrast_ratio_and_extracts_replace_color_preview() {
    assert_eq!(format_contrast_ratio(2.146, 4.5), "2.15:1 / 4.5:1");

    let fixable = diag_contrast_error("seed.foreground", 2.146, 4.5);
    assert!(is_auto_fixable(&fixable));
    assert_eq!(
        replace_color_preview(&fixable),
        Some(("#222026", "#d0ced6"))
    );

    let unfixable = diag_warning("author");
    assert!(!is_auto_fixable(&unfixable));
    assert_eq!(replace_color_preview(&unfixable), None);
}

struct DiagHarness {
    report: ValidationReport,
}

impl Render for DiagHarness {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex().w(px(640.)).p_3().child(render_diagnostics_panel(
            SharedString::new_static("Low Contrast Pack"),
            &self.report,
            false,
            Some(Rc::new(|_, _| {})),
            Some(Rc::new(|_, _| {})),
            cx,
        ))
    }
}

#[gpui_kit::test]
fn diagnostics_panel_renders_fix_cta_and_applies_fixes_off_thread(cx: &mut TestAppContext) {
    init_test_paths();
    // The real backend wakes GPUI from its Tokio I/O workers.
    cx.executor().allow_parking();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend for tests");
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
    });

    // Write a low-contrast pack directory into an isolated tempdir.
    let tmp = tempfile::tempdir().expect("tempdir");
    let pack_dir = tmp.path().join("low-contrast");
    std::fs::create_dir_all(&pack_dir).expect("create pack dir");
    std::fs::write(
        pack_dir.join("manifest.json"),
        r##"{
            "manifest_version": 2,
            "id": "community.low-contrast",
            "name": "Low Contrast Pack",
            "author": "Ada",
            "version": "1.0.0",
            "seed": {
                "background": "#121016",
                "surface": "#1c1824",
                "foreground": "#222026",
                "accent": "#ff6b2c"
            }
        }"##,
    )
    .expect("write manifest");

    let initial_report = validate_pack_dir(&pack_dir, ValidationProfile::LocalDraft);
    assert!(
        !initial_report.is_ok(),
        "low-contrast manifest should fail validation"
    );
    assert!(
        count_auto_fixes(&initial_report.diagnostics) >= 1,
        "expected at least one ReplaceColor fix"
    );

    // Render the diagnostics panel with the live report and confirm both card and Fix CTA draw.
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(720.), px(420.)),
            cx,
        ))),
        ..Default::default()
    });
    let report_for_ui = initial_report.clone();
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |_, cx| {
            cx.new(|_| DiagHarness {
                report: report_for_ui,
            })
        })
        .expect("open diagnostics harness window")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    let card_bounds = vcx
        .debug_bounds("addons-diagnostics-card")
        .expect("diagnostics card rendered");
    assert!(card_bounds.size.width > px(0.) && card_bounds.size.height > px(0.));
    let fix_bounds = vcx
        .debug_bounds("addons-diag-fix")
        .expect("1-click fix CTA rendered");
    assert!(fix_bounds.size.width > px(0.) && fix_bounds.size.height > px(0.));

    // Execute apply_pack_fixes off the UI thread and confirm contrast errors are resolved.
    let fix_task = vcx.update(|_, cx| {
        apply_pack_fixes(
            pack_dir.clone(),
            initial_report.diagnostics.clone(),
            ValidationProfile::LocalDraft,
            cx,
        )
    });
    let outcome = backend
        .runtime()
        .block_on(fix_task)
        .expect("apply_pack_fixes succeeded");
    assert!(outcome.fixed_count >= 1);
    assert!(
        outcome.updated_report.is_ok(),
        "expected updated report to pass after auto-fix: {:?}",
        outcome.updated_report.diagnostics
    );

    // Folder import of a failing pack returns NeedsFixes with can_apply_fixes = true.
    let bad_dir = tmp.path().join("bad-folder");
    std::fs::create_dir_all(&bad_dir).expect("create bad dir");
    std::fs::write(
        bad_dir.join("manifest.json"),
        r##"{
            "manifest_version": 2,
            "id": "community.bad-folder",
            "name": "Bad Folder",
            "author": "Ada",
            "version": "1.0.0",
            "seed": {
                "background": "#121016",
                "surface": "#1c1824",
                "foreground": "#1a1820",
                "accent": "#ff6b2c"
            }
        }"##,
    )
    .expect("write bad manifest");
    let import_task = vcx.update(|_, cx| import_local_pack_folder(bad_dir.clone(), cx));
    let import_res = backend
        .runtime()
        .block_on(import_task)
        .expect("folder import completed");
    match import_res {
        LocalPackImportOutcome::NeedsFixes {
            pack_id,
            can_apply_fixes,
            report,
            ..
        } => {
            assert_eq!(pack_id, "community.bad-folder");
            assert!(can_apply_fixes);
            assert!(!report.is_ok());
        }
        LocalPackImportOutcome::Installed(_) => {
            panic!("low-contrast folder should require fixes before installing")
        }
    }
}
