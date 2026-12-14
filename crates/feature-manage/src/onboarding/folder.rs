//! Step 3 of first-run onboarding: choose the default install folder with
//! auto-detected writable drives and free space read off the UI thread.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, relative, rems,
};
use irori_core::settings::same_folder;
use irori_core::util::format_bytes;
use irori_services::InstallDriveProbe;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, legible};

use super::OnboardingView;
use crate::common::{PILL, backend_op};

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
pub(super) fn update_onboarding_install_path(s: &mut irori_core::AppSettings, next: String) {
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
        let theme = cx.theme();
        let border = irori_ui::surface::hairline_color(cx);
        let (primary, primary_fg, muted, secondary, radius, mono) = (
            theme.primary,
            theme.primary_foreground,
            theme.muted_foreground,
            theme.secondary,
            theme.radius,
            theme.mono_font_family.clone(),
        );
        let inset_bg = theme
            .muted
            .opacity(if theme.mode.is_dark() { 0.45 } else { 0.60 });
        let accent_text = legible(primary, &[secondary], TEXT_CONTRAST, cx);
        let accent_icon = legible(primary, &[secondary], ICON_CONTRAST, cx);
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
                primary.opacity(0.55)
            } else {
                border
            })
            .bg(if selected {
                primary.opacity(0.08)
            } else {
                inset_bg
            })
            .on_click(cx.listener(move |this, _, _, cx| this.select_drive(path.clone(), cx)))
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        div()
                            .size(rems(2.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(if selected {
                                primary.opacity(0.14)
                            } else {
                                theme.muted
                            })
                            .border_1()
                            .border_color(if selected {
                                primary.opacity(0.32)
                            } else {
                                border
                            })
                            .child(
                                Icon::new(IconName::HardDrive)
                                    .small()
                                    .text_color(if selected { accent_icon } else { muted }),
                            ),
                    )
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
                                        d.child(
                                            div()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(primary.opacity(0.15))
                                                .border_1()
                                                .border_color(primary.opacity(0.35))
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(accent_text)
                                                .child(t("manage.onboarding.folder.recommended")),
                                        )
                                    })
                                    .when(drive.is_default, |d| {
                                        d.child(
                                            div()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(theme.muted)
                                                .border_1()
                                                .border_color(border)
                                                .text_xs()
                                                .font_medium()
                                                .text_color(muted)
                                                .child(t("manage.onboarding.folder.default_tag")),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .font_family(mono)
                                    .text_xs()
                                    .text_color(muted)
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
                                div()
                                    .w_4()
                                    .h_4()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .border_1()
                                    .border_color(if selected { primary } else { border })
                                    .when(selected, |c| {
                                        c.bg(primary).child(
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
                        .bg(theme.muted)
                        .when(fraction > 0.0, |bar| {
                            bar.child(div().h_full().w(relative(fraction)).bg(if selected {
                                primary
                            } else {
                                muted.opacity(0.45)
                            }))
                        }),
                )
            })
            .into_any_element()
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
        let theme = cx.theme();
        let hairline = irori_ui::surface::hairline_color(cx);
        let inset_bg = theme
            .muted
            .opacity(if theme.mode.is_dark() { 0.45 } else { 0.60 });
        let custom_selected = !matches_drive || self.drives.is_empty();
        let custom_icon = if custom_selected {
            legible(theme.primary, &[theme.secondary], ICON_CONTRAST, cx)
        } else {
            theme.muted_foreground
        };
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
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(if custom_selected {
                        theme.primary.opacity(0.55)
                    } else {
                        hairline
                    })
                    .bg(if custom_selected {
                        theme.primary.opacity(0.08)
                    } else {
                        inset_bg
                    })
                    .child(
                        div()
                            .size(rems(2.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(if custom_selected {
                                theme.primary.opacity(0.14)
                            } else {
                                theme.muted
                            })
                            .border_1()
                            .border_color(if custom_selected {
                                theme.primary.opacity(0.32)
                            } else {
                                hairline
                            })
                            .child(
                                Icon::new(IconName::FolderOpen)
                                    .small()
                                    .text_color(custom_icon),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .when(custom_selected, |d| {
                                d.font_family(theme.mono_font_family.clone()).font_medium()
                            })
                            .text_color(if custom_selected {
                                theme.foreground
                            } else {
                                theme.muted_foreground
                            })
                            .truncate()
                            .child(if custom_selected {
                                SharedString::from(self.install_path.clone())
                            } else {
                                t("manage.onboarding.folder.choose")
                            }),
                    )
                    .child(
                        Button::new("choose-folder")
                            .small()
                            .outline()
                            .rounded(PILL)
                            .label(t("manage.onboarding.folder.browse"))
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
        let mut app = irori_core::AppSettings {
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
