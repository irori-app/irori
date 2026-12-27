//! Shared PC recompilation mod UI helpers: supported package extension checks,
//! loader format pills, and N64Recomp portable-mode guidance banners.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    PathPromptOptions, SharedString, Styled as _, div,
};
use irori_services_mods::mod_batch::is_archive_path;
use irori_services_mods::{RecompLoaderKind, RecompModHint};
use irori_ui::components::{PillTone, pill_div, status_banner};
use irori_ui::i18n::{t, t_args};
use irori_ui::tooltip::info_tip;

/// Filter dropped paths to supported mod archives and recompilation packages
/// (checking extension in memory first, then validating `is_file()` off the
/// GPUI UI thread so slow/network mounts never block rendering).
pub(crate) fn filter_dropped_mod_files(
    paths: &[PathBuf],
    cx: &App,
) -> Option<irori_ui::BackendTask<Option<Vec<PathBuf>>>> {
    let candidates: Vec<PathBuf> = paths
        .iter()
        .filter(|p| is_archive_path(p))
        .cloned()
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let b = irori_ui::backend(cx);
    Some(irori_ui::state::run_infallible(cx, async move {
        b.spawn_blocking(move || {
            candidates
                .into_iter()
                .filter(|p| p.is_file())
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default()
    }))
}

/// Comma-separated list of supported mod extensions derived directly from
/// [`irori_mods::archive::EXTENSIONS`] (for file picker prompts).
pub(crate) fn supported_extensions_display() -> String {
    irori_mods::archive::EXTENSIONS
        .iter()
        .map(|ext| format!(".{ext}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Shared multi-file picker options for local mod archives and recomp packages.
pub(crate) fn mod_file_prompt_options(prompt: SharedString) -> PathPromptOptions {
    PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some(prompt),
    }
}

/// Compact label for a recompilation port's native mod loader format.
pub(crate) fn loader_label(loader: RecompLoaderKind) -> SharedString {
    match loader {
        RecompLoaderKind::Nrm => SharedString::new_static("N64Recomp (.nrm)"),
        RecompLoaderKind::OtrO2r => SharedString::new_static("libultraship (.otr / .o2r)"),
        RecompLoaderKind::ModFolder => t("manage.mod_store.recomp.loader_mod_folder"),
    }
}

/// Compact semantic pill indicating a recompilation port's mod loader format.
pub(crate) fn render_recomp_loader_pill(
    selector: &'static str,
    hint: &RecompModHint,
    cx: &App,
) -> Div {
    pill_div(
        loader_label(hint.loader),
        PillTone::Info,
        Some(IconName::Package),
        false,
        cx,
    )
    .debug_selector(move || selector.into())
}

/// Single-line warning banner shown when an N64Recomp install lacks
/// `portable.txt` and may read mods from the system config folder instead.
pub(crate) fn render_recomp_portable_banner(
    id: &'static str,
    hint: &RecompModHint,
    cx: &App,
) -> Option<AnyElement> {
    if !hint.needs_portable_marker {
        return None;
    }
    let msg = t_args(
        "manage.mod_store.recomp.portable_missing",
        &[("mods_dir", hint.mods_dir.as_str())],
    );
    let tip = info_tip(
        id,
        t_args(
            "manage.mod_store.recomp.portable_missing_tip",
            &[("mods_dir", hint.mods_dir.as_str())],
        ),
        cx,
    );
    Some(
        div()
            .w_full()
            .debug_selector(move || id.into())
            .child(status_banner(
                ElementId::Name(id.into()),
                IconName::TriangleAlert,
                PillTone::Warning,
                msg,
                Some(tip),
                cx,
            ))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn supported_extensions_cover_archives_and_recomp_packages() {
        for ext in ["zip", "7z", "rar", "nrm", "otr", "o2r"] {
            assert!(
                irori_mods::archive::EXTENSIONS.contains(&ext),
                "EXTENSIONS must include {ext}"
            );
            let lower = format!("/tmp/mod.{ext}");
            let upper = format!("/tmp/mod.{}", ext.to_ascii_uppercase());
            assert!(is_archive_path(Path::new(&lower)));
            assert!(is_archive_path(Path::new(&upper)));
        }
        assert!(!is_archive_path(Path::new("/tmp/readme.txt")));
        assert!(!is_archive_path(Path::new("/tmp/game.exe")));
        assert!(!is_archive_path(Path::new("/tmp/no_extension")));
    }

    #[test]
    fn supported_extensions_display_matches_archive_extensions() {
        let display = supported_extensions_display();
        for ext in irori_mods::archive::EXTENSIONS {
            assert!(
                display.contains(&format!(".{ext}")),
                "display string {display:?} missing .{ext}"
            );
        }
    }

    #[test]
    fn loader_labels_cover_all_recomp_loader_kinds() {
        assert_eq!(loader_label(RecompLoaderKind::Nrm), "N64Recomp (.nrm)");
        assert_eq!(
            loader_label(RecompLoaderKind::OtrO2r),
            "libultraship (.otr / .o2r)"
        );
        assert!(!loader_label(RecompLoaderKind::ModFolder).is_empty());
    }
}
