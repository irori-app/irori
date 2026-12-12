//! Settings -> Saves & backup -> Restore: the paths a chosen backup needs, as
//! found on this computer. A backup made on another computer, user, or system
//! names its install folders, prefixes, and Wine builds there; Irori moves its
//! own folders and the home folder by itself, and here the user finds the rest
//! ("Locate…" turns one found folder into a move of everything beside it).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_services::{PathCheck, PathKind, Remap};
use irori_ui::i18n::{t, t_args};

use crate::backup::BackupPanel;
use crate::widgets::{CAPSULE_RADIUS, muted, plain_tooltip};

/// Compact path tail for inline display while the full path lives in a tooltip.
fn compact_path(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    let parts: Vec<&str> = trimmed
        .split(['/', '\\'])
        .filter(|p| !p.is_empty())
        .collect();
    match parts.as_slice() {
        [] => path.to_string(),
        [only] => (*only).to_string(),
        [a, b] if path.len() <= 36 => format!("{a}/{b}"),
        [.., parent, leaf] => format!("…/{parent}/{leaf}"),
    }
}

/// What the restore panel knows about the chosen backup's paths.
#[derive(Default)]
pub(crate) struct RestorePaths {
    /// Folders the user found, from "Locate…".
    pub remaps: Vec<Remap>,
    /// The paths checked; `None` until the check is done.
    pub checks: Option<Vec<PathCheck>>,
    /// Folders Irori moves by itself (Irori's own and the home folder).
    pub automatic: Vec<Remap>,
}

impl RestorePaths {
    pub fn render(
        &self,
        panel: Entity<BackupPanel>,
        disabled: bool,
        cx: &App,
    ) -> Option<AnyElement> {
        let Some(checks) = &self.checks else {
            return Some(muted(t("settings.backup.paths_checking"), cx).into_any_element());
        };
        if checks.is_empty() && self.automatic.is_empty() {
            return None;
        }
        let found = checks.iter().filter(|c| c.found).count();
        let missing: Vec<&PathCheck> = checks.iter().filter(|c| !c.found).collect();
        let summary = if missing.is_empty() {
            t("settings.backup.paths_all_found")
        } else {
            t_args(
                "settings.backup.paths_found",
                &[
                    ("found", &found.to_string()),
                    ("total", &checks.len().to_string()),
                ],
            )
        };
        let mut moved: Vec<AnyElement> = Vec::new();
        for (ix, remap) in self.automatic.iter().enumerate() {
            moved.push(moved_row(ix, remap, None, panel.clone(), disabled, cx));
        }
        let auto_len = self.automatic.len();
        for (ix, remap) in self.remaps.iter().enumerate() {
            moved.push(moved_row(
                auto_len + ix,
                remap,
                Some(ix),
                panel.clone(),
                disabled,
                cx,
            ));
        }
        let rows: Vec<AnyElement> = missing
            .iter()
            .enumerate()
            .map(|(ix, check)| missing_row(ix, check, panel.clone(), disabled, cx))
            .collect();
        Some(
            v_flex()
                .w_full()
                .gap_2()
                .child(div().text_sm().font_medium().child(summary))
                .when(!moved.is_empty(), |this| {
                    this.child(
                        v_flex()
                            .w_full()
                            .gap_1()
                            .child(muted(t("settings.backup.paths_moved"), cx))
                            .child(
                                div()
                                    .id("restore-moved-paths-scroll")
                                    .w_full()
                                    .max_h(rems(6.))
                                    .overflow_y_scrollbar()
                                    .child(v_flex().w_full().gap_1().pr_2().children(moved)),
                            ),
                    )
                })
                .when(!rows.is_empty(), |this| {
                    this.child(
                        div()
                            .id("restore-missing-paths-scroll")
                            .w_full()
                            .max_h(rems(13.))
                            .overflow_y_scrollbar()
                            .child(v_flex().w_full().gap_2().pr_2().children(rows)),
                    )
                })
                .into_any_element(),
        )
    }
}

/// One remapped folder: compact "old -> new" inline, full paths in tooltip,
/// with a forget button for user-located folders.
fn moved_row(
    row_ix: usize,
    remap: &Remap,
    user: Option<usize>,
    panel: Entity<BackupPanel>,
    disabled: bool,
    cx: &App,
) -> AnyElement {
    let short = format!(
        "{} → {}",
        compact_path(&remap.from),
        compact_path(&remap.to)
    );
    let full: SharedString = format!("{} → {}", remap.from, remap.to).into();
    h_flex()
        .gap_2()
        .min_w_0()
        .items_center()
        .child(
            div()
                .id(("restore-moved-path", row_ix))
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .tooltip(move |window, cx| plain_tooltip(full.clone(), window, cx))
                .child(short),
        )
        .when_some(user, |this, ix| {
            let panel = panel.clone();
            this.child(
                Button::new(SharedString::from(format!("restore-forget-{ix}")))
                    .ghost()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::X)
                    .accessibility_label(t("settings.backup.forget_folder"))
                    .tooltip(t("settings.backup.forget_folder"))
                    .disabled(disabled)
                    .on_click(move |_, _, cx| {
                        panel.update(cx, |this, cx| {
                            if ix < this.paths.remaps.len() {
                                this.paths.remaps.remove(ix);
                                this.plan_paths(cx);
                            }
                        });
                    }),
            )
        })
        .into_any_element()
}

/// A path that isn't here, with compact tail inline, full path in tooltip, and
/// what fixes it: "Locate…" for a folder, the Wine manager for a build.
fn missing_row(
    ix: usize,
    check: &PathCheck,
    panel: Entity<BackupPanel>,
    disabled: bool,
    cx: &App,
) -> AnyElement {
    let label = path_label(check);
    let short = compact_path(&check.path);
    let full: SharedString = check.path.clone().into();
    let action = match check.kind {
        PathKind::Install | PathKind::Prefix => {
            let original = check.original.clone();
            let weak = panel.downgrade();
            Button::new(SharedString::from(format!("restore-locate-{ix}")))
                .debug_selector(move || format!("restore-locate-{ix}"))
                .outline()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::FolderSearch)
                .label(t("settings.backup.locate"))
                .disabled(disabled)
                .on_click(move |_, window, cx| {
                    let original = original.clone();
                    let weak = weak.clone();
                    let rx = cx.prompt_for_paths(PathPromptOptions {
                        files: false,
                        directories: true,
                        multiple: false,
                        prompt: Some(t("settings.backup.locate_prompt")),
                    });
                    window
                        .spawn(cx, async move |cx| {
                            if let Ok(Ok(Some(paths))) = rx.await
                                && let Some(found) = paths.into_iter().next()
                            {
                                let _ = weak.update(cx, |this, cx| {
                                    let remap = irori_services::remap_from_located(
                                        &original,
                                        &found.to_string_lossy(),
                                    );
                                    if !this.paths.remaps.contains(&remap) {
                                        this.paths.remaps.push(remap);
                                    }
                                    this.plan_paths(cx);
                                });
                            }
                        })
                        .detach();
                })
        }
        PathKind::WineBuild => {
            let panel = panel.clone();
            Button::new(SharedString::from(format!("restore-wine-{ix}")))
                .debug_selector(move || format!("restore-wine-{ix}"))
                .outline()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::Wine)
                .label(t("settings.backup.open_wine_manager"))
                .disabled(disabled)
                .on_click(move |_, window, cx| {
                    panel.update(cx, |this, cx| this.close_restore_dialog(window, cx));
                    irori_ui::navigate(irori_ui::nav::Route::WineManager, cx);
                })
        }
    };
    h_flex()
        .gap_3()
        .min_w_0()
        .items_center()
        .child(
            v_flex()
                .id(("restore-missing-path", ix))
                .flex_1()
                .min_w_0()
                .tooltip(move |window, cx| plain_tooltip(full.clone(), window, cx))
                .child(div().text_sm().truncate().child(label))
                .child(
                    div()
                        .text_xs()
                        .truncate()
                        .text_color(cx.theme().muted_foreground)
                        .child(short),
                ),
        )
        .child(div().flex_shrink_0().child(action))
        .into_any_element()
}

/// What a missing path is for: "Install folder of Hades".
fn path_label(check: &PathCheck) -> SharedString {
    let key = match (check.kind, check.game.is_some()) {
        (PathKind::Install, _) => "settings.backup.path_install",
        (PathKind::Prefix, true) => "settings.backup.path_prefix",
        (PathKind::Prefix, false) => "settings.backup.path_prefix_default",
        (PathKind::WineBuild, true) => "settings.backup.path_wine",
        (PathKind::WineBuild, false) => "settings.backup.path_wine_default",
    };
    t_args(key, &[("title", &check.title)])
}

/// What a restore brought back and what is still missing, below "Backup
/// restored"; `None` when there is nothing to add.
pub(crate) fn restored_details(summary: &irori_services::RestoreSummary) -> Option<SharedString> {
    let count = |n: usize, one: &str, other: &str| {
        t_args(
            if n == 1 { one } else { other },
            &[("count", &n.to_string())],
        )
    };
    let mut parts = Vec::new();
    if summary.installs_attached > 0 {
        parts.push(count(
            summary.installs_attached,
            "settings.backup.restored_installs_one",
            "settings.backup.restored_installs_other",
        ));
    }
    if !summary.missing.is_empty() {
        parts.push(count(
            summary.missing.len(),
            "settings.backup.restored_missing_one",
            "settings.backup.restored_missing_other",
        ));
    }
    (!parts.is_empty()).then(|| parts.join("\n").into())
}

#[cfg(test)]
mod tests {
    use super::compact_path;

    #[test]
    fn compact_path_keeps_tail_for_unix_and_windows() {
        assert_eq!(compact_path("/home/edward/Games/Hades"), "…/Games/Hades");
        assert_eq!(
            compact_path("C:\\Users\\Alice\\Games\\Hades\\"),
            "…/Games/Hades"
        );
        assert_eq!(compact_path("Hades"), "Hades");
        assert_eq!(compact_path("/Hades"), "Hades");
        assert_eq!(compact_path("/games/Hades"), "games/Hades");
        assert_eq!(compact_path(""), "");
    }
}
