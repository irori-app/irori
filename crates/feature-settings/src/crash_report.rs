//! Crash report sheet: readable summary, optional home-path redaction, and
//! one-click Copy, Show file, Upload and Report on GitHub actions.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::{ScrollableElement as _, ScrollbarAxis};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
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
use irori_ui::i18n::{t, t_args};
use irori_ui::style::visible_size;
use irori_ui::surface::hairline_color;

use crate::feedback::{self, ReportFacts};
use crate::widgets::{CAPSULE_RADIUS, panel};

/// Format a Unix-seconds timestamp using Irori's localized date format plus
/// local wall-clock time (`HH:MM`).
pub(crate) fn format_crash_timestamp(ts: u64) -> Option<String> {
    if ts == 0 {
        return None;
    }
    let rfc = irori_core::util::rfc3339_from_unix(i64::try_from(ts).ok()?)?;
    let day = irori_ui::dates::localized_day(&rfc);
    let local = irori_services::backup_schedule::local_time(&rfc);
    Some(match local.get(11..16) {
        Some(hhmm) => format!("{day}, {hhmm}"),
        None => day,
    })
}

/// Unique upload title per crash report file so separate crash uploads stay
/// distinct in upload history.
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

/// Translation key for the crash upload confirmation dialog reflecting whether
/// home-directory redaction is active.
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
    let num = rest
        .strip_suffix(irori_core::crash::REPORTED)
        .or_else(|| rest.strip_suffix(".txt"))
        .unwrap_or(rest);
    num.parse().unwrap_or(0)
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

pub struct CrashReportSheet {
    path: PathBuf,
    timestamp: u64,
    state: LoadState,
    raw_text: String,
    redacted_text: String,
    raw_lines: Rc<Vec<SharedString>>,
    redacted_lines: Rc<Vec<SharedString>>,
    raw_longest: Option<usize>,
    redacted_longest: Option<usize>,
    scroll: UniformListScrollHandle,
    raw_summary: CrashSummary,
    redacted_summary: CrashSummary,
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
            raw_text: String::new(),
            redacted_text: String::new(),
            raw_lines: Rc::new(Vec::new()),
            redacted_lines: Rc::new(Vec::new()),
            raw_longest: None,
            redacted_longest: None,
            scroll: UniformListScrollHandle::new(),
            raw_summary: CrashSummary::default(),
            redacted_summary: CrashSummary::default(),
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
        let path = self.path.clone();
        let home = current_home_dir();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let raw = std::fs::read_to_string(&path)?;
                    let redacted = redact_home_paths(&raw, home.as_deref());
                    let raw_summary = parse_summary(&raw);
                    let redacted_summary = parse_summary(&redacted);
                    let raw_lines: Vec<SharedString> = raw
                        .lines()
                        .map(|l| SharedString::from(l.to_string()))
                        .collect();
                    let redacted_lines: Vec<SharedString> = redacted
                        .lines()
                        .map(|l| SharedString::from(l.to_string()))
                        .collect();
                    let raw_longest = raw_lines
                        .iter()
                        .enumerate()
                        .max_by_key(|(_, l)| l.len())
                        .map(|(i, _)| i);
                    let redacted_longest = redacted_lines
                        .iter()
                        .enumerate()
                        .max_by_key(|(_, l)| l.len())
                        .map(|(i, _)| i);
                    Ok::<_, std::io::Error>((
                        raw,
                        redacted,
                        raw_summary,
                        redacted_summary,
                        raw_lines,
                        redacted_lines,
                        raw_longest,
                        redacted_longest,
                    ))
                })
                .await;
            this.update(cx, |this, cx| {
                match result {
                    Ok((
                        raw,
                        redacted,
                        raw_summary,
                        redacted_summary,
                        raw_lines,
                        redacted_lines,
                        raw_longest,
                        redacted_longest,
                    )) => {
                        this.raw_summary = raw_summary;
                        this.redacted_summary = redacted_summary;
                        this.raw_lines = Rc::new(raw_lines);
                        this.redacted_lines = Rc::new(redacted_lines);
                        this.raw_longest = raw_longest;
                        this.redacted_longest = redacted_longest;
                        this.raw_text = raw;
                        this.redacted_text = redacted;
                        this.state = LoadState::Loaded;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        this.state = LoadState::Missing;
                    }
                    Err(e) => {
                        this.state = LoadState::Failed(format!("{e}").into());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn active_text(&self) -> &str {
        if self.redact_home {
            &self.redacted_text
        } else {
            &self.raw_text
        }
    }

    fn active_summary(&self) -> &CrashSummary {
        if self.redact_home {
            &self.redacted_summary
        } else {
            &self.raw_summary
        }
    }

    fn copy_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.active_text().to_string();
        if text.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.copied = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            this.update(cx, |this, cx| {
                this.copied = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn report_on_github(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reporting {
            return;
        }
        let text = self.active_text().to_string();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            window.push_notification(
                Notification::info(t("settings.crash.copied_for_github")),
                cx,
            );
        }
        self.reporting = true;
        cx.notify();
        let summary = self.active_summary().clone();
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
            this.update_in(cx, |this, window, cx| {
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
            })
            .ok();
        })
        .detach();
    }

    fn confirm_upload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let description = t(upload_description_key(self.redact_home));
        window.open_alert_dialog(cx, move |alert, _, _| {
            let weak = weak.clone();
            alert
                .title(t("settings.crash.upload_title"))
                .description(description.clone())
                .show_cancel(true)
                .cancel_text(t("settings.common.cancel"))
                .ok_text(t("settings.logs.upload.confirm"))
                .on_ok(move |_, window, cx| {
                    let weak = weak.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = weak.update(cx, |this, cx| this.upload(window, cx));
                    });
                    true
                })
        });
    }

    fn upload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.uploading {
            return;
        }
        let content = self.active_text().to_string();
        if content.is_empty() {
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
            this.update_in(cx, |this, window, cx| {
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
            })
            .ok();
        })
        .detach();
    }

    fn render_summary(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (muted_fg, bg, border, radius, mono) = (
            theme.muted_foreground,
            theme.secondary,
            hairline_color(cx),
            theme.radius_lg,
            theme.mono_font_family.clone(),
        );
        let summary = self.active_summary();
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

        v_flex()
            .w_full()
            .gap_2()
            .p_3()
            .rounded(radius)
            .bg(bg)
            .border_1()
            .border_color(border)
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(t_args("settings.crash.saved_at", &[("when", &when)])),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(format!("v{version}")),
                    ),
            )
            .child(div().text_sm().font_medium().child(message.to_string()))
            .child(
                div()
                    .text_xs()
                    .font_family(mono)
                    .text_color(muted_fg)
                    .child(t_args("settings.crash.location", &[("location", location)])),
            )
    }

    fn render_actions(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let loaded = matches!(self.state, LoadState::Loaded);
        let entity = cx.entity();
        let path = self.path.clone();
        h_flex()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(
                Button::new("crash-report-github")
                    .primary()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Bug)
                    .label(t("settings.crash.report_github"))
                    .loading(self.reporting)
                    .disabled(self.reporting || !loaded)
                    .on_click(cx.listener(|this, _, window, cx| this.report_on_github(window, cx))),
            )
            .child(
                Button::new("crash-copy")
                    .outline()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(if self.copied {
                        IconName::Check
                    } else {
                        IconName::Copy
                    })
                    .label(if self.copied {
                        t("settings.common.copied")
                    } else {
                        t("settings.crash.copy")
                    })
                    .disabled(!loaded)
                    .on_click(cx.listener(|this, _, window, cx| this.copy_report(window, cx))),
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
                        let (uploading, loaded) = {
                            let sheet = entity.read(cx);
                            (sheet.uploading, matches!(sheet.state, LoadState::Loaded))
                        };
                        let ent_upload = entity.clone();
                        let reveal_path = path.clone();
                        menu.item(
                            PopupMenuItem::new(t("settings.logs.upload.action"))
                                .icon(IconName::Upload)
                                .disabled(uploading || !loaded)
                                .on_click(move |_, window, cx| {
                                    ent_upload
                                        .update(cx, |this, cx| this.confirm_upload(window, cx));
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
                                .on_click(|_, window, cx| {
                                    window.close_sheet(cx);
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
        let theme = cx.theme();
        let (muted_fg, border, radius, mono) = (
            theme.muted_foreground,
            hairline_color(cx),
            theme.radius_lg,
            theme.mono_font_family.clone(),
        );
        let body = match &self.state {
            LoadState::Loading => div()
                .p_4()
                .text_sm()
                .text_color(muted_fg)
                .child(t("settings.common.loading"))
                .into_any_element(),
            LoadState::Missing => div()
                .p_4()
                .text_sm()
                .text_color(muted_fg)
                .child(t_args(
                    "settings.logs.missing",
                    &[("path", &self.path.display().to_string())],
                ))
                .into_any_element(),
            LoadState::Failed(err) => div()
                .p_4()
                .text_sm()
                .text_color(muted_fg)
                .child(t_args("settings.logs.read_failed", &[("error", err)]))
                .into_any_element(),
            LoadState::Loaded => {
                let (lines, longest) = if self.redact_home {
                    (self.redacted_lines.clone(), self.redacted_longest)
                } else {
                    (self.raw_lines.clone(), self.raw_longest)
                };
                let count = lines.len();
                let mut list = uniform_list("crash-report-lines", count, move |range, _, _| {
                    let mono = mono.clone();
                    range
                        .map(|ix| {
                            let line = lines.get(ix).cloned().unwrap_or_default();
                            div()
                                .h(rems(1.25))
                                .px_3()
                                .flex()
                                .items_center()
                                .text_xs()
                                .font_family(mono.clone())
                                .whitespace_nowrap()
                                .child(line)
                                .into_any_element()
                        })
                        .collect()
                })
                .track_scroll(&self.scroll)
                .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
                .size_full();
                if let Some(ix) = longest {
                    list = list.with_width_from_item(Some(ix));
                }
                list.into_any_element()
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
                    .text_color(muted_fg)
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
                                Button::new("crash-upload-copy")
                                    .ghost()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Copy)
                                    .accessibility_label(t("settings.logs.upload.copy_link"))
                                    .tooltip(t("settings.logs.upload.copy_link"))
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            url.clone(),
                                        ))
                                    }),
                            ),
                    ),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(t("settings.crash.redact_home")),
                    )
                    .child(
                        Switch::new("crash-redact-home")
                            .checked(self.redact_home)
                            .accessibility_label(t("settings.crash.redact_home"))
                            .on_change(cx.listener(|this, v: &bool, _, cx| {
                                this.redact_home = *v;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .id("crash-report-body")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .rounded(radius)
                    .border_1()
                    .border_color(border)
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
