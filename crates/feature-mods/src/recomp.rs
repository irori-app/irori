//! Shared PC recompilation mod UI helpers: supported package extension checks,
//! loader format pills, and N64Recomp portable-mode guidance banners.

use std::path::Path;

use gpui_kit::assets::IconName;
use gpui_kit::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    PathPromptOptions, SharedString, Styled as _, div,
};
use irori_services_mods::{RecompLoaderKind, RecompModHint};
use irori_ui::components::{PillTone, pill_div, status_banner};
use irori_ui::i18n::{t, t_args};
use irori_ui::tooltip::info_tip;

/// Whether `path` has a supported mod archive or standalone recompilation
/// package extension listed in [`irori_mods::archive::EXTENSIONS`].
pub(crate) fn is_supported_mod_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            irori_mods::archive::EXTENSIONS
                .iter()
                .any(|allowed| ext.eq_ignore_ascii_case(allowed))
        })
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
            assert!(is_supported_mod_file(Path::new(&lower)));
            assert!(is_supported_mod_file(Path::new(&upper)));
        }
        assert!(!is_supported_mod_file(Path::new("/tmp/readme.txt")));
        assert!(!is_supported_mod_file(Path::new("/tmp/game.exe")));
        assert!(!is_supported_mod_file(Path::new("/tmp/no_extension")));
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
