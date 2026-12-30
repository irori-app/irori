//! Step 3 of first-run onboarding: choose the default install folder with
//! auto-detected writable drives and free space read off the UI thread.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    relative, rems,
};
use irori_core::util::format_bytes;
use irori_services::InstallDriveProbe;
use irori_settings_schema::settings::same_folder;
use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::theme::UiColors;

use super::{OnboardingView, icon_badge, inset_bg, outline_pill};
use crate::common::backend_op;

/// One clickable drive option in the Install Folder step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DriveChoice {
    pub label: SharedString,
    pub path: String,
    pub free: Option<u64>,
    pub total: Option<u64>,
    pub is_default: bool,
}

/// Build the selectable drive list (default folder first, then extra writable
/// drives) from a single off-thread [`InstallDriveProbe`].
pub(crate) fn build_drive_choices(
    default_path: &str,
    probe: InstallDriveProbe,
) -> Vec<DriveChoice> {
    let default_label = probe
        .configured_labels
        .into_iter()
        .next()
        .flatten()
        .unwrap_or_else(|| default_path.to_string());
    let (free, total) = probe
        .configured_space
        .into_iter()
        .next()
        .flatten()
        .map_or((None, None), |(f, t)| (Some(f), Some(t)));
    let mut choices = vec![DriveChoice {
        label: default_label.into(),
        path: default_path.to_string(),
        free,
        total,
        is_default: true,
    }];
    for drive in probe.extras {
        if choices
            .iter()
            .any(|c| same_folder(&c.path, &drive.suggested_base))
        {
            continue;
        }
        choices.push(DriveChoice {
            label: drive.disk_label.into(),
            path: drive.suggested_base,
            free: Some(drive.free),
            total: Some(drive.total),
            is_default: false,
        });
    }
    choices
}

/// Probe the default install path and auto-detected drives off the UI thread.
pub(crate) fn probe_drives(default_path: String) -> Vec<DriveChoice> {
    let expanded = irori_core::paths::expand_home(default_path.trim());
    let probe = irori_services::probe_install_drives(&[expanded]);
    build_drive_choices(&default_path, probe)
}

fn used_fraction(free: Option<u64>, total: Option<u64>) -> Option<f32> {
    let total = total.filter(|&t| t > 0)?;
    let free = free?;
    let used = total.saturating_sub(free) as f64 / total as f64;
    Some(used.clamp(0.0, 1.0) as f32)
}

/// Update `default_install_path` during onboarding, keeping
/// `default_wine_prefix_dir` aligned at `<install>/Prefixes` when it still
/// points to the previous install folder's `Prefixes` subfolder.
pub(super) fn update_onboarding_install_path(
    s: &mut irori_settings_schema::AppSettings,
    next: String,
) {
    let prev_default_prefix = irori_core::paths::expand_home(s.default_install_path.trim())
        .join("Prefixes")
        .to_string_lossy()
        .into_owned();
    let keep_synced = s.default_wine_prefix_dir.trim().is_empty()
        || same_folder(&s.default_wine_prefix_dir, &prev_default_prefix);
    s.default_install_path = next.clone();
    if keep_synced && !next.trim().is_empty() {
        let next_prefix = std::path::Path::new(next.trim()).join("Prefixes");
        s.default_wine_prefix_dir = next_prefix.to_string_lossy().into_owned();
    }
}

impl OnboardingView {
    fn select_drive(&mut self, path: String, cx: &mut Context<Self>) {
        self.install_path = path.clone();
        cx.notify();
        backend_op(cx, move |b| {
            b.settings
                .update_app(|s| update_onboarding_install_path(s, path))
        });
    }

    fn render_drive_card(
        &self,
        ix: usize,
        drive: &DriveChoice,
        recommended: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let t_ref = cx.theme();
        let (primary_fg, radius, mono) = (
            t_ref.primary_foreground,
            t_ref.radius,
            t_ref.mono_font_family.clone(),
        );
        let selected = same_folder(&self.install_path, &drive.path);
        let path = drive.path.clone();
        let free_text = match (drive.free, drive.total) {
            (Some(free), Some(total)) if total > 0 => Some(t_args(
                "manage.onboarding.folder.free_of",
                &[
                    ("free", &format_bytes(free)),
                    ("total", &format_bytes(total)),
                ],
            )),
            (Some(free), _) => Some(t_args(
                "manage.onboarding.folder.free_space",
                &[("free", &format_bytes(free))],
            )),
            _ => None,
        };
        let used = used_fraction(drive.free, drive.total);
        v_flex()
            .id(("onboarding-drive", ix))
            .debug_selector(move || format!("onboarding-drive-{ix}"))
            .keyboard_focusable(cx)
            .cursor_pointer()
            .gap_2p5()
            .p_3p5()
            .rounded(radius)
            .border_1()
            .border_color(if selected {
                c.primary.opacity(0.55)
            } else {
                c.hairline
            })
            .bg(if selected {
                c.primary.opacity(0.08)
            } else {
                inset_bg(cx)
            })
            .on_click(cx.listener(move |this, _, _, cx| this.select_drive(path.clone(), cx)))
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(icon_badge(
                        Icon::new(IconName::HardDrive).small(),
                        rems(2.0),
                        selected.then_some(c.primary),
                        c.secondary,
                        cx,
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .gap_1p5()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .truncate()
                                            .child(drive.label.clone()),
                                    )
                                    .when(recommended, |d| {
                                        d.child(Pill::tonal(
                                            t("manage.onboarding.folder.recommended"),
                                            PillTone::Primary,
                                        ))
                                    })
                                    .when(drive.is_default, |d| {
                                        d.child(Pill::neutral(t(
                                            "manage.onboarding.folder.default_tag",
                                        )))
                                    }),
                            )
                            .child(
                                div()
                                    .font_family(mono)
                                    .text_xs()
                                    .text_color(c.muted)
                                    .truncate()
                                    .child(drive.path.clone()),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_2p5()
                            .when_some(free_text, |d, text| {
                                d.child(div().text_xs().font_semibold().child(text))
                            })
                            .child(
                                h_flex()
                                    .w_4()
                                    .h_4()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .border_1()
                                    .border_color(if selected { c.primary } else { c.hairline })
                                    .when(selected, |el| {
                                        el.bg(c.primary).child(
                                            Icon::new(IconName::Check)
                                                .xsmall()
                                                .text_color(primary_fg),
                                        )
                                    }),
                            ),
                    ),
            )
            .when_some(used, |d, fraction| {
                d.child(
                    div()
                        .w_full()
                        .h_1p5()
                        .rounded_full()
                        .overflow_hidden()
                        .bg(c.muted_bg)
                        .when(fraction > 0.0, |bar| {
                            bar.child(div().h_full().w(relative(fraction)).bg(if selected {
                                c.primary
                            } else {
                                c.muted.opacity(0.45)
                            }))
                        }),
                )
            })
            .into_any_element()
    }

    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("manage.onboarding.folder.prompt")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let path = path.to_string_lossy().into_owned();
            let _ = this.update_in(cx, |this, _, cx| {
                this.install_path = path.clone();
                cx.notify();
                backend_op(cx, move |b| {
                    b.settings
                        .update_app(|s| update_onboarding_install_path(s, path))
                });
            });
        })
        .detach();
    }

    pub(super) fn render_folder(&self, cx: &mut Context<Self>) -> AnyElement {
        let recommended_ix = (self.drives.len() >= 2)
            .then(|| {
                self.drives
                    .iter()
                    .enumerate()
                    .filter_map(|(ix, d)| d.free.map(|free| (ix, free)))
                    .max_by_key(|(_, free)| *free)
                    .map(|(ix, _)| ix)
            })
            .flatten();
        let matches_drive = self
            .drives
            .iter()
            .any(|d| same_folder(&self.install_path, &d.path));
        let drives: Vec<AnyElement> = self
            .drives
            .iter()
            .enumerate()
            .map(|(ix, d)| self.render_drive_card(ix, d, recommended_ix == Some(ix), cx))
            .collect();
        let c = UiColors::of(cx);
        let custom_selected = !matches_drive || self.drives.is_empty();
        v_flex()
            .gap_3()
            .child(
                div()
                    .text_lg()
                    .font_bold()
                    .child(t("manage.onboarding.folder.title")),
            )
            .when(!drives.is_empty(), |this| {
                this.child(v_flex().gap_2p5().children(drives))
            })
            .child(
                h_flex()
                    .gap_3()
                    .px_3p5()
                    .py_2p5()
                    .items_center()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(if custom_selected {
                        c.primary.opacity(0.55)
                    } else {
                        c.hairline
                    })
                    .bg(if custom_selected {
                        c.primary.opacity(0.08)
                    } else {
                        inset_bg(cx)
                    })
                    .child(icon_badge(
                        Icon::new(IconName::FolderOpen).small(),
                        rems(2.0),
                        custom_selected.then_some(c.primary),
                        c.secondary,
                        cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .when(custom_selected, |d| {
                                d.font_family(cx.theme().mono_font_family.clone())
                                    .font_medium()
                            })
                            .text_color(if custom_selected { c.fg } else { c.muted })
                            .truncate()
                            .child(if custom_selected {
                                SharedString::from(self.install_path.clone())
                            } else {
                                t("manage.onboarding.folder.choose")
                            }),
                    )
                    .child(
                        outline_pill("choose-folder", t("manage.onboarding.folder.browse"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.choose_folder(window, cx)),
                            ),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use irori_services::DetectedDrive;

    #[test]
    fn builds_default_and_extra_drive_choices_without_duplicates() {
        let probe = InstallDriveProbe {
            configured_labels: vec![Some("/ · NVMe".into())],
            configured_space: vec![Some((100, 500))],
            extras: vec![
                DetectedDrive {
                    label: "/mnt/Games".into(),
                    disk_label: "/mnt/Games".into(),
                    suggested_base: "/mnt/Games/Games/Irori".into(),
                    total: 1000,
                    free: 600,
                    mount: PathBuf::from("/mnt/Games"),
                },
                DetectedDrive {
                    label: "Duplicate".into(),
                    disk_label: "Duplicate".into(),
                    suggested_base: "/home/me/Games/Irori".into(),
                    total: 500,
                    free: 100,
                    mount: PathBuf::from("/"),
                },
            ],
        };
        let choices = build_drive_choices("/home/me/Games/Irori", probe);
        assert_eq!(choices.len(), 2);
        assert!(choices[0].is_default);
        assert_eq!(choices[0].free, Some(100));
        assert_eq!(choices[1].path, "/mnt/Games/Games/Irori");
        assert!(!choices[1].is_default);
    }

    #[test]
    fn onboarding_install_path_keeps_default_prefix_dir_synced_and_preserves_custom() {
        let mut app = irori_settings_schema::AppSettings {
            default_install_path: "/home/me/Games/Irori".into(),
            default_wine_prefix_dir: std::path::Path::new("/home/me/Games/Irori")
                .join("Prefixes")
                .to_string_lossy()
                .into_owned(),
            ..Default::default()
        };
        update_onboarding_install_path(&mut app, "/mnt/usb/Games".into());
        assert_eq!(app.default_install_path, "/mnt/usb/Games");
        assert_eq!(
            app.default_wine_prefix_dir,
            std::path::Path::new("/mnt/usb/Games")
                .join("Prefixes")
                .to_string_lossy()
                .as_ref()
        );

        app.default_wine_prefix_dir = "/nvme/custom-prefixes".into();
        update_onboarding_install_path(&mut app, "/mnt/sd/Games".into());
        assert_eq!(app.default_install_path, "/mnt/sd/Games");
        assert_eq!(app.default_wine_prefix_dir, "/nvme/custom-prefixes");
    }
}
