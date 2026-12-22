//! Settings -> Saves & backup -> Restore: the paths a chosen backup needs, as
//! found on this computer.

use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, PathPromptOptions, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, rems,
};
use irori_services::Remap;
use irori_services_backups::{PathCheck, PathKind};
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::max_h_scroll;
use irori_ui::theme::UiColors;

use crate::backup::BackupPanel;
use crate::launch_programs::CapsuleBtnExt as _;
use crate::widgets::muted;

fn compact_path(path: &str) -> String {
    let parts: Vec<&str> = path
        .trim_end_matches(['/', '\\'])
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

fn outline_action(
    id: SharedString,
    icon: IconName,
    label: SharedString,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    CapsuleBtn {
        label: Some(label),
        ..CapsuleBtn::new(ElementId::Name(id.clone()), CapsuleBtnVariant::Outline)
            .debug(id)
            .btn_icon(icon)
            .off(disabled)
            .on_press(on_click)
    }
}

#[derive(Default)]
pub(crate) struct RestorePaths {
    pub remaps: Vec<Remap>,
    pub checks: Option<Vec<PathCheck>>,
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
        let moved: Vec<AnyElement> = self
            .automatic
            .iter()
            .map(|r| (r, None))
            .chain(self.remaps.iter().enumerate().map(|(ix, r)| (r, Some(ix))))
            .enumerate()
            .map(|(row_ix, (remap, user))| {
                moved_row(row_ix, remap, user, panel.clone(), disabled, cx)
            })
            .collect();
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
                            .child(max_h_scroll(
                                "restore-moved-paths-scroll",
                                rems(6.),
                                v_flex().w_full().gap_1().pr_2().children(moved),
                            )),
                    )
                })
                .when(!rows.is_empty(), |this| {
                    this.child(max_h_scroll(
                        "restore-missing-paths-scroll",
                        rems(13.),
                        v_flex().w_full().gap_2().pr_2().children(rows),
                    ))
                })
                .into_any_element(),
        )
    }
}

fn moved_row(
    row_ix: usize,
    remap: &Remap,
    user: Option<usize>,
    panel: Entity<BackupPanel>,
    disabled: bool,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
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
                .text_color(c.muted)
                .tooltip(move |w, cx| irori_ui::tooltip::plain(full.clone(), w, cx))
                .child(short),
        )
        .when_some(user, |this, ix| {
            let panel = panel.clone();
            this.child(
                CapsuleBtn::new(
                    ElementId::Name(format!("restore-forget-{ix}").into()),
                    CapsuleBtnVariant::Ghost,
                )
                .xs()
                .btn_icon(IconName::X)
                .tip_a11y(t("settings.backup.forget_folder"))
                .off(disabled)
                .on_press(move |_, _, cx| {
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

fn missing_row(
    ix: usize,
    check: &PathCheck,
    panel: Entity<BackupPanel>,
    disabled: bool,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let (short, full) = (
        compact_path(&check.path),
        SharedString::from(check.path.clone()),
    );
    let action = match check.kind {
        PathKind::Install | PathKind::Prefix => {
            let (original, weak) = (check.original.clone(), panel.downgrade());
            outline_action(
                format!("restore-locate-{ix}").into(),
                IconName::FolderSearch,
                t("settings.backup.locate"),
                disabled,
                move |_, w, cx| {
                    let (original, weak) = (original.clone(), weak.clone());
                    let rx = cx.prompt_for_paths(PathPromptOptions {
                        files: false,
                        directories: true,
                        multiple: false,
                        prompt: Some(t("settings.backup.locate_prompt")),
                    });
                    w.spawn(cx, async move |cx| {
                        if let Ok(Ok(Some(paths))) = rx.await
                            && let Some(found) = paths.into_iter().next()
                        {
                            let _ = weak.update(cx, |this, cx| {
                                let remap = irori_services_backups::remap_from_located(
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
                },
            )
        }
        PathKind::WineBuild => outline_action(
            format!("restore-wine-{ix}").into(),
            IconName::Wine,
            t("settings.backup.open_wine_manager"),
            disabled,
            move |_, w, cx| {
                panel.update(cx, |this, cx| this.close_restore_dialog(w, cx));
                irori_ui::navigate(irori_ui::nav::Route::WineManager, cx);
            },
        ),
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
                .tooltip(move |w, cx| irori_ui::tooltip::plain(full.clone(), w, cx))
                .child(div().text_sm().truncate().child(path_label(check)))
                .child(div().text_xs().truncate().text_color(c.muted).child(short)),
        )
        .child(div().flex_shrink_0().child(action))
        .into_any_element()
}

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

pub(crate) fn restored_details(
    summary: &irori_services_backups::RestoreSummary,
) -> Option<SharedString> {
    let mut parts = Vec::new();
    let count = |n: usize, one: &str, other: &str| {
        t_args(
            if n == 1 { one } else { other },
            &[("count", &n.to_string())],
        )
    };
    if summary.installs_attached > 0 {
        parts.push(count(
            summary.installs_attached,
            "settings.backup.restored_installs_one",
            "settings.backup.restored_installs_other",
        ));
    }
    if summary.prefixes_restored > 0 {
        parts.push(if summary.prefixes_restored == 1 {
            t("settings.backup.restored_prefixes_one")
        } else {
            t_args(
                "settings.backup.restored_prefixes_other",
                &[("count", &summary.prefixes_restored.to_string())],
            )
        });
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
