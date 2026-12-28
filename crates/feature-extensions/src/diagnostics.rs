//! Pack `ValidationReport` diagnostics display, local pack import validation,
//! and 1-click `--fix` auto-repair actions.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ElementId, Hsla, IntoElement as _, ParentElement as _, Rgba, SharedString,
    Styled as _, Window, div, rems,
};
use irori_packs::{
    ContrastMeasurement, DiagnosticSeverity, PackDiagnostic, ValidationProfile, ValidationReport,
    build_pack_archive, parse_hex_rgba, validate_pack_dir, validate_pack_zip,
};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnExt as _, Pill, PillTone, SectionCard, heading_xs, status_banner,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_strong;

use crate::ops::packs_service;
use crate::state::manager_state::needs_fixes_outcome;
pub use crate::state::manager_state::{
    DiagnosticsPanelState, GroupedDiagnostics, LocalPackImportOutcome, PackFixOutcome,
    count_auto_fixes, format_contrast_ratio, group_diagnostics, is_auto_fixable,
    replace_color_preview, summarize_report,
};

/// Callback invoked when a diagnostics or pack-import action button is pressed.
pub type DiagnosticsActionFn = Rc<dyn Fn(&mut Window, &mut App)>;

static IMPORT_SEQ: AtomicU64 = AtomicU64::new(1);

/// Localized contrast ratio badge text for a [`ContrastMeasurement`].
pub fn contrast_badge_label(c: &ContrastMeasurement) -> SharedString {
    let measured = format!("{:.2}", c.measured);
    let required = format!("{:.1}", c.required);
    t_args(
        "settings.addons.diagnostics.contrast_badge",
        &[("measured", &measured), ("required", &required)],
    )
}

/// Run [`irori_packs::apply_fixes_to_pack_dir`] and re-validate `pack_dir` off
/// the GPUI UI thread via [`irori_ui::run`].
pub fn apply_pack_fixes(
    pack_dir: PathBuf,
    diagnostics: Vec<PackDiagnostic>,
    profile: ValidationProfile,
    cx: &App,
) -> irori_ui::BackendTask<Result<PackFixOutcome>> {
    let backend = irori_ui::backend(cx);
    irori_ui::run(cx, async move {
        backend
            .spawn_blocking(move || {
                let fixed_count = irori_packs::apply_fixes_to_pack_dir(&pack_dir, &diagnostics)?;
                let updated_report = validate_pack_dir(&pack_dir, profile);
                Ok(PackFixOutcome {
                    fixed_count,
                    updated_report,
                })
            })
            .await
            .map_err(|e| anyhow::anyhow!("pack auto-fix task failed: {e}"))?
    })
}

/// Validate an installed or local pack directory off the UI thread.
pub fn validate_installed_pack(
    pack_dir: PathBuf,
    profile: ValidationProfile,
    cx: &App,
) -> irori_ui::BackendTask<Option<ValidationReport>> {
    let backend = irori_ui::backend(cx);
    irori_ui::state::run_infallible(cx, async move {
        match backend
            .spawn_blocking(move || validate_pack_dir(&pack_dir, profile))
            .await
        {
            Ok(report) => report,
            Err(e) => {
                tracing::warn!("pack validation task failed: {e}");
                ValidationReport {
                    profile,
                    pack_id: None,
                    diagnostics: Vec::new(),
                    discovered_assets: Default::default(),
                }
            }
        }
    })
}

/// Import a local `.irori-pack.zip` archive off the UI thread.
pub fn import_local_pack_zip(
    archive_path: PathBuf,
    cx: &App,
) -> irori_ui::BackendTask<Result<LocalPackImportOutcome>> {
    let backend = irori_ui::backend(cx);
    irori_ui::run(cx, async move {
        backend
            .spawn_blocking(move || {
                let svc = packs_service();
                match svc.install_zip(&archive_path) {
                    Ok(installed) => Ok(LocalPackImportOutcome::Installed(Box::new(installed))),
                    Err(install_err) => {
                        if let Ok(report) =
                            validate_pack_zip(&archive_path, ValidationProfile::HubStrict)
                            && !report.is_ok()
                        {
                            return Ok(needs_fixes_outcome(archive_path, false, report));
                        }
                        Err(install_err)
                    }
                }
            })
            .await
            .map_err(|e| anyhow::anyhow!("pack zip import task failed: {e}"))?
    })
}

/// Import an unpacked local pack directory off the UI thread, validating it
/// against `HubStrict` before archiving and installing into `<data>/packs`.
pub fn import_local_pack_folder(
    folder_path: PathBuf,
    cx: &App,
) -> irori_ui::BackendTask<Result<LocalPackImportOutcome>> {
    let backend = irori_ui::backend(cx);
    irori_ui::run(cx, async move {
        backend
            .spawn_blocking(move || import_local_pack_folder_blocking(folder_path))
            .await
            .map_err(|e| anyhow::anyhow!("pack folder import task failed: {e}"))?
    })
}

fn import_local_pack_folder_blocking(folder_path: PathBuf) -> Result<LocalPackImportOutcome> {
    let report = validate_pack_dir(&folder_path, ValidationProfile::HubStrict);
    if !report.is_ok() {
        return Ok(needs_fixes_outcome(folder_path, true, report));
    }
    let paths = irori_core::Paths::get();
    let seq = IMPORT_SEQ.fetch_add(1, Ordering::Relaxed);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let staging_dir = paths
        .cache
        .join("pack-imports")
        .join(format!("local-{stamp}-{seq}"));
    let zip_path = staging_dir.join("pack.irori-pack.zip");
    let install_res = build_pack_archive(&folder_path, &zip_path)
        .and_then(|_| packs_service().install_zip(&zip_path));
    if let Err(clean_err) = irori_core::fs_guard::remove_dir_all(&staging_dir) {
        tracing::debug!(
            path = %staging_dir.display(),
            "cleanup local pack import staging failed: {clean_err}"
        );
    }
    Ok(LocalPackImportOutcome::Installed(Box::new(install_res?)))
}

fn hex_to_hsla(raw: &str) -> Option<Hsla> {
    let (r, g, b, a) = parse_hex_rgba(raw).ok()?;
    Some(
        Rgba {
            r: f32::from(r) / 255.0,
            g: f32::from(g) / 255.0,
            b: f32::from(b) / 255.0,
            a: f32::from(a) / 255.0,
        }
        .into(),
    )
}

fn color_chip(hex: &str, cx: &App) -> AnyElement {
    let fill = hex_to_hsla(hex).unwrap_or(cx.theme().muted);
    let border = hairline_strong(cx);
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .px_1p5()
        .py_0p5()
        .rounded_full()
        .bg(cx.theme().secondary.opacity(0.6))
        .border_1()
        .border_color(border)
        .child(
            div()
                .size(rems(0.75))
                .rounded_full()
                .border_1()
                .border_color(border)
                .bg(fill)
                .flex_shrink_0(),
        )
        .child(
            div()
                .text_xs()
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(cx.theme().muted_foreground)
                .child(SharedString::from(hex.to_string())),
        )
        .into_any_element()
}

fn render_diagnostic_row(diag: &PackDiagnostic, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (icon, accent) = match diag.severity {
        DiagnosticSeverity::Error => (IconName::CircleX, theme.danger),
        DiagnosticSeverity::Warning => (IconName::TriangleAlert, theme.warning),
    };

    let mut header = h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(Icon::new(icon).small().flex_shrink_0().text_color(accent))
        .child(Pill::neutral(SharedString::from(diag.field_path.clone())).mono());

    if let Some(contrast) = &diag.contrast {
        header =
            header.child(Pill::tonal(contrast_badge_label(contrast), PillTone::Warning).mono());
    }
    if let Some((old_hex, new_hex)) = replace_color_preview(diag) {
        header = header.child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .child(color_chip(old_hex, cx))
                .child(
                    Icon::new(IconName::ArrowRight)
                        .xsmall()
                        .flex_shrink_0()
                        .text_color(theme.muted_foreground),
                )
                .child(color_chip(new_hex, cx)),
        );
    }

    v_flex()
        .w_full()
        .gap_1p5()
        .px_4()
        .py_2p5()
        .child(header)
        .child(
            div()
                .w_full()
                .min_w_0()
                .text_xs()
                .text_color(theme.muted_foreground)
                .whitespace_normal()
                .child(SharedString::from(diag.message.clone())),
        )
        .into_any_element()
}

fn render_group_rows(
    title: SharedString,
    tone: PillTone,
    items: &[&PackDiagnostic],
    cx: &App,
) -> Vec<AnyElement> {
    if items.is_empty() {
        return Vec::new();
    }
    let count = items.len().to_string();
    let mut rows = Vec::with_capacity(items.len() + 1);
    rows.push(
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .px_4()
            .py_2()
            .bg(cx.theme().secondary.opacity(0.35))
            .child(heading_xs(title, cx))
            .child(Pill::tonal(SharedString::from(count), tone))
            .into_any_element(),
    );
    for diag in items {
        rows.push(render_diagnostic_row(diag, cx));
    }
    rows
}

fn summary_pills(summary: &DiagnosticsPanelState) -> Vec<AnyElement> {
    let mut pills = Vec::new();
    if summary.error_count > 0 {
        let count = summary.error_count.to_string();
        let label = if summary.error_count == 1 {
            t_args(
                "settings.addons.diagnostics.errors_one",
                &[("count", &count)],
            )
        } else {
            t_args(
                "settings.addons.diagnostics.errors_other",
                &[("count", &count)],
            )
        };
        pills.push(Pill::tonal(label, PillTone::Danger).into_any_element());
    }
    if summary.warning_count > 0 {
        let count = summary.warning_count.to_string();
        let label = if summary.warning_count == 1 {
            t_args(
                "settings.addons.diagnostics.warnings_one",
                &[("count", &count)],
            )
        } else {
            t_args(
                "settings.addons.diagnostics.warnings_other",
                &[("count", &count)],
            )
        };
        pills.push(Pill::tonal(label, PillTone::Warning).into_any_element());
    }
    if summary.error_count == 0 && summary.warning_count == 0 {
        pills.push(
            Pill::tonal(t("settings.addons.diagnostics.passed"), PillTone::Success)
                .icon(IconName::CircleCheck)
                .into_any_element(),
        );
    }
    pills
}

/// Render a structured [`ValidationReport`] grouped by severity (`Error` /
/// `Warning`) with `field_path`, measured-vs-required WCAG contrast ratio
/// badges, before/after swatch chips, and a 1-click `Fix` CTA whenever
/// `ReplaceColor` fixes exist.
pub fn render_diagnostics_panel(
    pack_name: SharedString,
    report: &ValidationReport,
    fixing: bool,
    on_fix: Option<DiagnosticsActionFn>,
    on_close: Option<DiagnosticsActionFn>,
    cx: &App,
) -> AnyElement {
    let grouped = group_diagnostics(&report.diagnostics);
    let summary = &grouped.summary;

    let mut header_trailing = h_flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .children(summary_pills(summary))
        .child(crate::help::button(
            report
                .diagnostics
                .first()
                .map_or(crate::help::Topic::Build, |item| {
                    crate::help::diagnostic(&item.code)
                }),
        ));

    if summary.fixable_count > 0
        && let Some(fix_cb) = on_fix
    {
        let count = summary.fixable_count.to_string();
        let fix_label = if summary.fixable_count == 1 {
            t("settings.addons.diagnostics.fix_one")
        } else {
            t_args(
                "settings.addons.diagnostics.fix_other",
                &[("count", &count)],
            )
        };
        header_trailing = header_trailing.child(
            CapsuleBtn::primary("addons-diag-fix", fix_label)
                .btn_icon(IconName::WandSparkles)
                .debug("addons-diag-fix")
                .busy(fixing)
                .on_press(move |_, window, cx| fix_cb(window, cx)),
        );
    }

    if let Some(close_cb) = on_close {
        header_trailing = header_trailing.child(
            CapsuleBtn::icon_only(
                "addons-diag-close",
                IconName::Close,
                t("settings.addons.diagnostics.dismiss"),
            )
            .on_press(move |_, window, cx| close_cb(window, cx)),
        );
    }

    let mut rows = Vec::new();
    if grouped.errors.is_empty() && grouped.warnings.is_empty() {
        rows.push(
            div()
                .w_full()
                .p_3()
                .child(status_banner(
                    ElementId::Name(SharedString::new_static("addons-diag-ok")),
                    IconName::CircleCheck,
                    PillTone::Success,
                    t("settings.addons.diagnostics.all_passed"),
                    None,
                    cx,
                ))
                .into_any_element(),
        );
    } else {
        rows.extend(render_group_rows(
            t("settings.addons.diagnostics.group_errors"),
            PillTone::Danger,
            &grouped.errors,
            cx,
        ));
        rows.extend(render_group_rows(
            t("settings.addons.diagnostics.group_warnings"),
            PillTone::Warning,
            &grouped.warnings,
            cx,
        ));
    }

    SectionCard::new()
        .id(ElementId::Name(SharedString::new_static(
            "addons-diagnostics-card",
        )))
        .debug_selector(SharedString::new_static("addons-diagnostics-card"))
        .title(t_args(
            "settings.addons.diagnostics.title",
            &[("name", pack_name.as_ref())],
        ))
        .header_trailing(header_trailing.into_any_element())
        .rows(rows)
        .into_any_element()
}

pub(crate) fn render_pack_import_buttons(
    on_zip: DiagnosticsActionFn,
    on_folder: DiagnosticsActionFn,
) -> AnyElement {
    let zip_btn = CapsuleBtn::outline(
        "addons-packs-import-zip",
        t("settings.addons.packs.import_zip"),
    )
    .btn_icon(IconName::FileArchive)
    .debug("addons-packs-import-zip")
    .on_press(move |_, w, cx| on_zip(w, cx));
    let dir_btn = CapsuleBtn::outline(
        "addons-packs-import-folder",
        t("settings.addons.packs.import_folder"),
    )
    .btn_icon(IconName::FolderOpen)
    .debug("addons-packs-import-folder")
    .on_press(move |_, w, cx| on_folder(w, cx));
    h_flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(zip_btn)
        .child(dir_btn)
        .into_any_element()
}

#[cfg(test)]
#[path = "diagnostics_tests.rs"]
mod tests;
