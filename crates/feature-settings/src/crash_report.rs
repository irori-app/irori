//! Crash report sheet: readable summary, optional home-path redaction, and
//! one-click Copy, Show file, Upload and Report on GitHub actions.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::{ScrollableElement as _, ScrollbarAxis};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, App, AppContext as _, ClipboardItem, Context, InteractiveElement as _, IntoElement,
    ListHorizontalSizingBehavior, ParentElement as _, Render, SharedString, Styled as _,
    UniformListScrollHandle, Window, div, rems, uniform_list,
};
use irori_core::crash::{CrashSummary, current_home_dir, parse_summary, redact_home_paths};
use irori_extras::logs::UploadedLog;
use irori_runtime::sysinfo;
use irori_services::app_update::InstallKind;
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnVariant, HeroStatusCard, Pill, PillTone, switch_row,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::visible_size;
use irori_ui::theme::UiColors;

use crate::feedback::{self, ReportFacts};
use crate::launch_programs::CapsuleBtnExt as _;
use crate::widgets::{CAPSULE_RADIUS, ConfirmDialogSpec, open_confirm_dialog, panel};

pub(crate) fn format_crash_timestamp(ts: u64) -> Option<String> {
    if ts == 0 {
        return None;
    }
    let rfc = irori_core::util::rfc3339_from_unix(i64::try_from(ts).ok()?)?;
    let day = irori_ui::dates::localized_day(&rfc);
    let local = irori_services_backups::backup_schedule::local_time(&rfc);
    Some(match local.get(11..16) {
        Some(hhmm) => format!("{day}, {hhmm}"),
        None => day,
    })
}

pub(crate) fn crash_upload_name(path: &std::path::Path) -> String {
    match path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
    {
        Some(stem) => format!("Irori crash report ({stem})"),
        None => "Irori crash report".into(),
    }
}

pub(crate) fn upload_description_key(redact_home: bool) -> &'static str {
    if redact_home {
        "settings.crash.upload_description_redacted"
    } else {
        "settings.crash.upload_description_raw"
    }
}

fn timestamp_from_path(path: &std::path::Path) -> u64 {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return 0;
    };
    let rest = name.strip_prefix(irori_core::crash::PREFIX).unwrap_or(name);
    rest.strip_suffix(irori_core::crash::REPORTED)
        .or_else(|| rest.strip_suffix(".txt"))
        .unwrap_or(rest)
        .parse()
        .unwrap_or(0)
}

/// Open the crash report sheet for `path`.
pub fn open_crash_report_sheet(path: PathBuf, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| CrashReportSheet::new(path, window, cx));
    let rem = window.rem_size();
    let max_w = (visible_size(window).width - rem * 4.0)
        .min(rem * 46.0)
        .max(rem * 24.0);
    window.open_sheet(cx, move |sheet, _, _| {
        sheet
            .title(t("settings.crash.title"))
            .size(max_w)
            .child(view.clone())
    });
}

enum LoadState {
    Loading,
    Missing,
    Failed(SharedString),
    Loaded,
}

#[derive(Default)]
struct CrashBuffer {
    text: String,
    summary: CrashSummary,
    lines: Arc<Vec<SharedString>>,
    longest: Option<usize>,
}

impl CrashBuffer {
    fn from_text(text: String) -> Self {
        let summary = parse_summary(&text);
        let lines: Vec<SharedString> = text
            .lines()
            .map(|l| SharedString::from(l.to_string()))
            .collect();
        let longest = lines
            .iter()
            .enumerate()
            .max_by_key(|(_, l)| l.len())
            .map(|(i, _)| i);
        Self {
            text,
            summary,
            lines: Arc::new(lines),
            longest,
        }
    }
}

pub struct CrashReportSheet {
    path: PathBuf,
    timestamp: u64,
    state: LoadState,
    raw: CrashBuffer,
    redacted: CrashBuffer,
    scroll: UniformListScrollHandle,
    redact_home: bool,
    copied: bool,
    reporting: bool,
    uploading: bool,
    uploaded: Option<UploadedLog>,
}

impl CrashReportSheet {
    fn new(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let timestamp = timestamp_from_path(&path);
        let mut this = Self {
            path,
            timestamp,
            state: LoadState::Loading,
            raw: CrashBuffer::default(),
            redacted: CrashBuffer::default(),
            scroll: UniformListScrollHandle::new(),
            redact_home: true,
            copied: false,
            reporting: false,
            uploading: false,
            uploaded: None,
        };
        this.load(window, cx);
        this
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (path, home) = (self.path.clone(), current_home_dir());
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let raw =
                        match irori_ui::platform::fs_util::read_string_bounded(&path, u64::MAX) {
                            irori_ui::platform::fs_util::BoundedRead::Ok(raw) => raw,
                            irori_ui::platform::fs_util::BoundedRead::NotFound => {
                                return Err(std::io::Error::from(std::io::ErrorKind::NotFound));
                            }
                            irori_ui::platform::fs_util::BoundedRead::TooLarge => {
                                return Err(std::io::Error::other("crash report too large"));
                            }
                            irori_ui::platform::fs_util::BoundedRead::Err(e) => return Err(e),
                        };
                    let redacted = redact_home_paths(&raw, home.as_deref());
                    Ok::<_, std::io::Error>((
                        CrashBuffer::from_text(raw),
                        CrashBuffer::from_text(redacted),
                    ))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok((raw, redacted)) => {
                        (this.raw, this.redacted, this.state) = (raw, redacted, LoadState::Loaded);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        this.state = LoadState::Missing;
                    }
                    Err(e) => this.state = LoadState::Failed(format!("{e}").into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn active(&self) -> &CrashBuffer {
        if self.redact_home {
            &self.redacted
        } else {
            &self.raw
        }
    }

    fn copy_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.active().text.clone();
        if text.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.copied = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| {
                this.copied = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn report_on_github(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reporting {
            return;
        }
        let text = self.active().text.clone();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            window.push_notification(
                Notification::info(t("settings.crash.copied_for_github")),
                cx,
            );
        }
        self.reporting = true;
        cx.notify();
        let summary = self.active().summary.clone();
        let task = irori_ui::run(cx, async move {
            let info = sysinfo::get(false).await;
            let install = irori_core::task::spawn_blocking(InstallKind::detect)
                .await
                .unwrap_or(InstallKind::Manual);
            anyhow::Ok(feedback::crash_report_url(
                &ReportFacts::new(&info, &install),
                &summary,
            ))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.reporting = false;
                match result {
                    Ok(url) => cx.open_url(&url),
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("settings.about.feedback.report_failed")),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn confirm_upload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "crash-upload",
                icon: IconName::Upload,
                title: t("settings.crash.upload_title"),
                description: t(upload_description_key(self.redact_home)),
                confirm_label: t("settings.logs.upload.confirm"),
                danger: false,
            },
            move |w, cx| {
                let _ = weak.update(cx, |this, cx| this.upload(w, cx));
            },
            window,
            cx,
        );
    }

    fn upload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let content = self.active().text.clone();
        if self.uploading || content.is_empty() {
            return;
        }
        let upload_name = crash_upload_name(&self.path);
        self.uploading = true;
        cx.notify();
        let task = irori_ui::run(cx, async move {
            irori_extras::logs::upload_text(&content, &upload_name).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.uploading = false;
                match result {
                    Ok(log) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(log.url.clone()));
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.logs.upload.link_copied",
                                &[("url", &log.url)],
                            ))
                            .title(t("settings.logs.upload.done")),
                            cx,
                        );
                        this.uploaded = Some(log);
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("settings.logs.upload.failed")),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_summary(&self, cx: &mut Context<Self>) -> HeroStatusCard {
        let (c, mono, summary) = (
            UiColors::of(cx),
            cx.theme().mono_font_family.clone(),
            &self.active().summary,
        );
        let when = format_crash_timestamp(self.timestamp).unwrap_or_else(|| {
            self.path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("-")
                .to_string()
        });
        let version = summary
            .version
            .as_deref()
            .unwrap_or(env!("CARGO_PKG_VERSION"));
        let message = summary.message.as_deref().unwrap_or("-");
        let location = summary.location.as_deref().unwrap_or("-");

        HeroStatusCard {
            tone: PillTone::Danger,
            badge: Some(Pill::neutral(format!("v{version}").into()).into_any_element()),
            subtitle: Some(t_args("settings.crash.saved_at", &[("when", &when)])),
            footer: Some(
                div()
                    .px_4()
                    .py_2()
                    .text_xs()
                    .font_family(mono)
                    .text_color(c.muted)
                    .child(t_args("settings.crash.location", &[("location", location)]))
                    .into_any_element(),
            ),
            ..HeroStatusCard::new(IconName::Bug, message.to_string().into())
        }
    }

    fn render_actions(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let loaded = matches!(self.state, LoadState::Loaded);
        let (entity, path) = (cx.entity(), self.path.clone());
        let (copy_icon, copy_key) = if self.copied {
            (IconName::Check, "settings.common.copied")
        } else {
            (IconName::Copy, "settings.crash.copy")
        };
        h_flex()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(
                CapsuleBtn::primary("crash-report-github", t("settings.crash.report_github"))
                    .btn_icon(IconName::Bug)
                    .busy(self.reporting)
                    .off(!loaded)
                    .on_press(cx.listener(|this, _, w, cx| this.report_on_github(w, cx))),
            )
            .child(
                CapsuleBtn::outline("crash-copy", t(copy_key))
                    .btn_icon(copy_icon)
                    .off(!loaded)
                    .on_press(cx.listener(|this, _, w, cx| this.copy_report(w, cx))),
            )
            .child(
                Button::new("crash-more")
                    .outline()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Ellipsis)
                    .accessibility_label(t("settings.logs.more_actions"))
                    .tooltip(t("settings.logs.more_actions"))
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                        let sheet = entity.read(cx);
                        let (uploading, loaded) =
                            (sheet.uploading, matches!(sheet.state, LoadState::Loaded));
                        let (ent_upload, reveal_path) = (entity.clone(), path.clone());
                        menu.item(
                            PopupMenuItem::new(t("settings.logs.upload.action"))
                                .icon(IconName::Upload)
                                .disabled(uploading || !loaded)
                                .on_click(move |_, w, cx| {
                                    ent_upload.update(cx, |this, cx| this.confirm_upload(w, cx));
                                }),
                        )
                        .item(
                            PopupMenuItem::new(t("settings.logs.show_file"))
                                .icon(IconName::FolderOpen)
                                .on_click(move |_, _, cx| {
                                    if reveal_path.exists() {
                                        cx.reveal_path(&reveal_path);
                                    } else if let Some(dir) = reveal_path.parent() {
                                        cx.open_with_system(dir);
                                    }
                                }),
                        )
                        .separator()
                        .item(
                            PopupMenuItem::new(t("settings.crash.open_logs"))
                                .icon(IconName::ScrollText)
                                .on_click(|_, w, cx| {
                                    w.close_sheet(cx);
                                    irori_ui::navigate(
                                        irori_ui::Route::Settings("logs".into()),
                                        cx,
                                    );
                                }),
                        )
                    }),
            )
    }
}

impl Render for CrashReportSheet {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (c, mono) = (UiColors::of(cx), cx.theme().mono_font_family.clone());
        let placeholder = |msg: SharedString| {
            div()
                .p_4()
                .text_sm()
                .text_color(c.muted)
                .child(msg)
                .into_any_element()
        };
        let body = match &self.state {
            LoadState::Loading => placeholder(t("settings.common.loading")),
            LoadState::Missing => placeholder(t_args(
                "settings.logs.missing",
                &[("path", &self.path.display().to_string())],
            )),
            LoadState::Failed(err) => {
                placeholder(t_args("settings.logs.read_failed", &[("error", err)]))
            }
            LoadState::Loaded => {
                let buf = self.active();
                let (lines, longest) = (buf.lines.clone(), buf.longest);
                uniform_list("crash-report-lines", lines.len(), move |range, _, _| {
                    let mono = mono.clone();
                    range
                        .map(|ix| {
                            div()
                                .h(rems(1.25))
                                .px_3()
                                .flex()
                                .items_center()
                                .text_xs()
                                .font_family(mono.clone())
                                .whitespace_nowrap()
                                .child(lines.get(ix).cloned().unwrap_or_default())
                                .into_any_element()
                        })
                        .collect()
                })
                .track_scroll(&self.scroll)
                .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
                .with_width_from_item(longest)
                .size_full()
                .into_any_element()
            }
        };

        v_flex()
            .size_full()
            .min_h_0()
            .gap_3()
            .child(self.render_summary(cx))
            .child(
                div()
                    .text_xs()
                    .text_color(c.muted)
                    .child(t("settings.crash.privacy_note")),
            )
            .child(self.render_actions(cx))
            .when_some(self.uploaded.as_ref(), |v, u| {
                let url = u.url.clone();
                v.child(
                    panel(cx).child(
                        h_flex()
                            .gap_2()
                            .px_3()
                            .py_1()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .child(url.clone()),
                            )
                            .child(
                                CapsuleBtn::new(
                                    "crash-upload-copy".into(),
                                    CapsuleBtnVariant::Ghost,
                                )
                                .xs()
                                .btn_icon(IconName::Copy)
                                .tip_a11y(t("settings.logs.upload.copy_link"))
                                .on_press(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(url.clone()))
                                }),
                            ),
                    ),
                )
            })
            .child(switch_row(
                "crash-redact-home",
                t("settings.crash.redact_home"),
                None,
                self.redact_home,
                false,
                Box::new(cx.listener(|this, v: &bool, _, cx| {
                    this.redact_home = *v;
                    cx.notify();
                })),
            ))
            .child(
                div()
                    .id("crash-report-body")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .rounded(cx.theme().radius_lg)
                    .border_1()
                    .border_color(c.hairline)
                    .overflow_hidden()
                    .child(body)
                    .when(matches!(self.state, LoadState::Loaded), |d| {
                        d.scrollbar(&self.scroll, ScrollbarAxis::Both)
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_crash_timestamp_in_local_time() {
        crate::i18n::register();
        assert_eq!(format_crash_timestamp(0), None);
        let formatted = format_crash_timestamp(1_765_559_700).expect("valid unix timestamp");
        assert!(
            !formatted.contains("UTC"),
            "crash timestamp must use local time, got {formatted}"
        );
        assert!(
            formatted.contains(':'),
            "expected HH:MM in local crash timestamp, got {formatted}"
        );
    }

    #[test]
    fn generates_unique_upload_names_per_crash_file() {
        let a = crash_upload_name(std::path::Path::new("/tmp/crash-1700000001.txt"));
        let b = crash_upload_name(std::path::Path::new("/tmp/crash-1700000002.txt"));
        assert_ne!(a, b);
        assert!(a.contains("crash-1700000001"));
        assert!(b.contains("crash-1700000002"));
    }

    #[test]
    fn upload_description_reflects_home_redaction() {
        assert_eq!(
            upload_description_key(true),
            "settings.crash.upload_description_redacted"
        );
        assert_eq!(
            upload_description_key(false),
            "settings.crash.upload_description_raw"
        );
    }
}
