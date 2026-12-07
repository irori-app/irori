//! `+ Add download` modal (`42rem`) for direct HTTP/HTTPS links, `.torrent`
//! files, and `magnet:` links.
//!
//! Single smart input box with integrated kind pill, opt-in BitTorrent
//! consent and copyable `aria2c` readiness card, torrent/magnet file picker,
//! destination folder row with free-space bar, and 3 direct post-download switches.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _,
    Subscription, Task, Window, div, relative,
};
use irori_core::process::CancellationToken;
use irori_core::util::format_bytes;
use irori_services::web_downloads::torrent_meta::classify_source;
use irori_services::{Aria2Status, DownloadSource, TorrentPreview, WebDownloadRequest};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::common::{backend_op, notify_success};

/// Whether clipboard or typed text looks like a direct link or magnet URI.
pub(crate) fn is_download_link_text(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.contains(['\n', '\r']) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("magnet:")
}

/// Open the shared `+ Add download` dialog, optionally pre-filled with a link,
/// magnet URI, or local `.torrent` path.
pub fn open_add_download_dialog(initial_input: Option<String>, window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let prefill = initial_input.or_else(|| {
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .map(|text| text.trim().to_string())
            .filter(|text| is_download_link_text(text))
    });
    let dialog = cx.new(|cx| AddDownloadDialog::new(prefill, window, cx));
    let footer = cx.new(|cx| AddDownloadFooter::new(dialog.clone(), cx));
    let width = (window.rem_size() * 42.)
        .min((window.viewport_size().width - window.rem_size() * 2.).max(gpui_kit::px(0.)));
    let focus = Cell::new(true);
    window.open_dialog(cx, move |d, window, cx| {
        if focus.replace(false) {
            let input = dialog.read(cx).input.clone();
            input.focus_handle(cx).focus(window, cx);
        }
        let on_close = dialog.clone();
        d.title(t("manage.downloads.add.title"))
            .width(width)
            .p_6()
            .child(dialog.clone())
            .footer(footer.clone())
            .on_close(move |_, _, cx| on_close.update(cx, |d, cx| d.cleanup(cx)))
    });
}

pub(super) enum PreviewState {
    Idle,
    Loading {
        source: String,
        is_magnet: bool,
    },
    Ready {
        source: String,
        preview: TorrentPreview,
        selected: BTreeSet<usize>,
    },
    Error {
        source: String,
        message: String,
    },
}

pub(super) struct AddDownloadDialog {
    pub(super) input: Entity<InputState>,
    pub(super) detected: Option<DownloadSource>,
    pub(super) aria2_status: Option<Aria2Status>,
    pub(super) checking_aria2: bool,
    aria2_check_task: Option<Task<()>>,
    pub(super) installing_aria2: bool,
    pub(super) aria2_copied: bool,
    aria2_copy_reset: Option<Task<()>>,
    install_cancel: Option<CancellationToken>,
    pub(super) preview: PreviewState,
    preview_task: Option<Task<()>>,
    destination: PathBuf,
    free_space: Option<u64>,
    total_space: Option<u64>,
    free_space_task: Option<Task<()>>,
    pub(super) auto_extract: bool,
    pub(super) delete_archive_after_extract: bool,
    pub(super) auto_add_to_library: bool,
    last_bt_enabled: bool,
    last_aria2_path: String,
    submitting: bool,
    pub(super) error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl AddDownloadDialog {
    fn new(prefill: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let app = models(cx).settings.read(cx).app.clone();
        let prefs = &app.web_downloads;
        let destination = app.web_download_folder();
        let input = cx.new(|cx| {
            let mut state =
                InputState::new(window, cx).placeholder(t("manage.downloads.add.placeholder"));
            if let Some(text) = &prefill {
                state.set_value(text.clone(), window, cx);
            }
            state
        });
        let settings = models(cx).settings.clone();
        let subscriptions =
            vec![
                cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::Change => this.on_input_changed(false, window, cx),
                        InputEvent::PressEnter { .. } if this.can_submit(cx) => {
                            this.submit(window, cx);
                        }
                        _ => {}
                    }
                }),
                cx.observe_in(&settings, window, |this, _, window, cx| {
                    this.on_settings_changed(window, cx);
                }),
            ];
        let mut dialog = Self {
            input,
            detected: None,
            aria2_status: None,
            checking_aria2: false,
            aria2_check_task: None,
            installing_aria2: false,
            aria2_copied: false,
            aria2_copy_reset: None,
            install_cancel: None,
            preview: PreviewState::Idle,
            preview_task: None,
            destination,
            free_space: None,
            total_space: None,
            free_space_task: None,
            auto_extract: prefs.auto_extract,
            delete_archive_after_extract: prefs.delete_archive_after_extract,
            auto_add_to_library: prefs.auto_add_to_library,
            last_bt_enabled: prefs.bittorrent,
            last_aria2_path: prefs.aria2_path.clone(),
            submitting: false,
            error: None,
            _subscriptions: subscriptions,
        };
        dialog.refresh_free_space(cx);
        if prefill.is_some() {
            dialog.on_input_changed(true, window, cx);
        }
        dialog
    }

    fn cleanup(&mut self, cx: &mut Context<Self>) {
        self.preview_task = None;
        self.free_space_task = None;
        self.aria2_check_task = None;
        self.aria2_copy_reset = None;
        if let Some(cancel) = self.install_cancel.take() {
            cancel.cancel();
        }
        backend(cx).cancel_torrent_preview();
    }

    pub(super) fn copy_aria2_command(
        &mut self,
        command: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(command.to_string()));
        self.aria2_copied = true;
        cx.notify();
        self.aria2_copy_reset = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| {
                this.aria2_copied = false;
                this.aria2_copy_reset = None;
                cx.notify();
            });
        }));
    }

    pub(super) fn open_aria2_in_terminal(
        &mut self,
        command: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            tokio::task::spawn_blocking(move || b.open_aria2_install_in_terminal(&command)).await?
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Err(err) = task.await {
                let _ = this.update_in(cx, |this, _, cx| {
                    this.error = Some(format!("{err:#}").into());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn bittorrent_enabled(&self, cx: &App) -> bool {
        models(cx).settings.read(cx).app.web_downloads.bittorrent
    }

    pub(super) fn is_bt_source(&self) -> bool {
        matches!(
            self.detected,
            Some(
                DownloadSource::LocalTorrent(_)
                    | DownloadSource::RemoteTorrentUrl(_)
                    | DownloadSource::Magnet { .. }
            )
        )
    }

    fn aria2_ready(&self) -> bool {
        matches!(self.aria2_status, Some(Aria2Status::Ready { .. }))
    }

    fn can_submit(&self, cx: &App) -> bool {
        if self.submitting || self.detected.is_none() {
            return false;
        }
        if self.is_bt_source() && (!self.bittorrent_enabled(cx) || !self.aria2_ready()) {
            return false;
        }
        if let PreviewState::Ready { selected, .. } = &self.preview
            && selected.is_empty()
        {
            return false;
        }
        true
    }

    fn on_settings_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prefs = &models(cx).settings.read(cx).app.web_downloads;
        let bt_enabled = prefs.bittorrent;
        let aria2_path = prefs.aria2_path.clone();
        let bt_changed = bt_enabled != self.last_bt_enabled;
        let bt_just_enabled = !self.last_bt_enabled && bt_enabled;
        let aria2_path_changed = aria2_path != self.last_aria2_path;
        self.last_bt_enabled = bt_enabled;
        self.last_aria2_path = aria2_path;
        if !bt_changed && !aria2_path_changed {
            return;
        }
        if aria2_path_changed {
            self.aria2_status = None;
        }
        if self.is_bt_source() && bt_enabled {
            if aria2_path_changed || (self.aria2_status.is_none() && !self.checking_aria2) {
                self.check_aria2_status(window, cx);
            } else if bt_just_enabled && self.aria2_ready() {
                self.maybe_start_preview(true, window, cx);
            }
        }
        cx.notify();
    }

    fn on_input_changed(&mut self, immediate: bool, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.input.read(cx).value().trim().to_string();
        self.error = None;
        self.detected = if raw.is_empty() {
            None
        } else {
            classify_source(&raw).ok()
        };

        let same_preview = match &self.preview {
            PreviewState::Loading { source, .. }
            | PreviewState::Ready { source, .. }
            | PreviewState::Error { source, .. } => source == &raw,
            PreviewState::Idle => false,
        };
        if !same_preview {
            self.preview_task = None;
            backend(cx).cancel_torrent_preview();
            self.preview = PreviewState::Idle;
        }

        if self.is_bt_source() {
            if self.aria2_status.is_none() && !self.checking_aria2 {
                self.check_aria2_status(window, cx);
            }
            self.maybe_start_preview(immediate, window, cx);
        }
        cx.notify();
    }

    pub(super) fn check_aria2_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.checking_aria2 = true;
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move { b.aria2_status().await });
        self.aria2_check_task = Some(cx.spawn_in(window, async move |this, cx| {
            let status = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.checking_aria2 = false;
                this.aria2_check_task = None;
                this.aria2_status = status;
                if this.aria2_ready() {
                    this.maybe_start_preview(true, window, cx);
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn enable_bittorrent(&mut self, cx: &mut Context<Self>) {
        backend_op(cx, |b| {
            b.settings.update_app(|s| s.web_downloads.bittorrent = true);
        });
    }

    pub(super) fn install_aria2(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.installing_aria2 {
            return;
        }
        self.installing_aria2 = true;
        self.error = None;
        let cancel = CancellationToken::new();
        self.install_cancel = Some(cancel.clone());
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.install_aria2(cancel).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.installing_aria2 = false;
                this.install_cancel = None;
                match result {
                    Ok(_) => this.check_aria2_status(window, cx),
                    Err(err) => {
                        this.error = Some(format!("{err:#}").into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn maybe_start_preview(
        &mut self,
        immediate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = self.input.read(cx).value().trim().to_string();
        let Some(detected) = &self.detected else {
            return;
        };
        let is_magnet = match detected {
            DownloadSource::LocalTorrent(_) | DownloadSource::RemoteTorrentUrl(_) => false,
            DownloadSource::Magnet { .. } => {
                if !self.bittorrent_enabled(cx) || !self.aria2_ready() {
                    return;
                }
                true
            }
            DownloadSource::DirectUrl(_) => return,
        };
        if matches!(
            &self.preview,
            PreviewState::Loading { source: s, .. } | PreviewState::Ready { source: s, .. }
                if s == &source
        ) {
            return;
        }
        self.preview = PreviewState::Loading {
            source: source.clone(),
            is_magnet,
        };
        let b = backend(cx);
        let delay = if immediate {
            Duration::ZERO
        } else {
            Duration::from_millis(250)
        };
        self.preview_task = Some(cx.spawn_in(window, async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let src = source.clone();
            let worker = b.clone();
            let req = b.spawn(async move { Box::pin(worker.preview_torrent_source(&src)).await });
            let result = match req.await {
                Ok(res) => res,
                Err(err) => Err(anyhow::anyhow!("preview failed: {err}")),
            };
            let _ = this.update_in(cx, |this, _, cx| {
                if this.input.read(cx).value().trim() != source {
                    return;
                }
                match result {
                    Ok(preview) => {
                        let selected = preview.files.iter().map(|f| f.index).collect();
                        this.preview = PreviewState::Ready {
                            source,
                            preview,
                            selected,
                        };
                    }
                    Err(err) => {
                        this.preview = PreviewState::Error {
                            source,
                            message: format!("{err:#}"),
                        };
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn cancel_preview(&mut self, cx: &mut Context<Self>) {
        self.preview_task = None;
        backend(cx).cancel_torrent_preview();
        self.preview = PreviewState::Idle;
        cx.notify();
    }

    fn pick_torrent_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("manage.downloads.add.pick_torrent")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.input.update(cx, |state, cx| {
                    state.set_value(path.display().to_string(), window, cx);
                });
                this.on_input_changed(true, window, cx);
            });
        })
        .detach();
    }

    fn pick_destination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("manage.downloads.add.choose_folder")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, _, cx| {
                this.destination = path;
                this.free_space = None;
                this.total_space = None;
                this.refresh_free_space(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_free_space(&mut self, cx: &mut Context<Self>) {
        let dest = self.destination.clone();
        let expected = dest.clone();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            Ok(tokio::task::spawn_blocking(move || b.space_at(&dest)).await?)
        });
        self.free_space_task = Some(cx.spawn(async move |this, cx| {
            if let Ok(space) = task.await {
                let _ = this.update(cx, |this, cx| {
                    if this.destination == expected {
                        this.free_space = space.map(|(free, _)| free);
                        this.total_space =
                            space.and_then(|(_, total)| (total > 0).then_some(total));
                        this.free_space_task = None;
                        cx.notify();
                    }
                });
            }
        }));
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_submit(cx) {
            return;
        }
        let source = self.input.read(cx).value().trim().to_string();
        let (title, selected_files, torrent_bytes, total_bytes) = match &self.preview {
            PreviewState::Ready {
                preview, selected, ..
            } => {
                let total: u64 = preview
                    .files
                    .iter()
                    .filter(|f| selected.contains(&f.index))
                    .map(|f| f.length)
                    .fold(0u64, u64::saturating_add);
                let indices = if selected.len() < preview.files.len() {
                    selected.iter().copied().collect()
                } else {
                    Vec::new()
                };
                (
                    Some(preview.name.clone()),
                    indices,
                    preview.torrent_bytes.clone(),
                    total,
                )
            }
            _ => (None, Vec::new(), None, 0),
        };
        let req = WebDownloadRequest {
            source,
            title,
            destination: Some(self.destination.clone()),
            selected_files,
            torrent_bytes,
            auto_extract: Some(self.auto_extract),
            delete_archive_after_extract: Some(
                self.auto_extract && self.delete_archive_after_extract,
            ),
            auto_add_to_library: Some(self.auto_add_to_library),
            total_bytes,
        };
        if matches!(self.preview, PreviewState::Loading { .. }) {
            self.preview_task = None;
            backend(cx).cancel_torrent_preview();
            self.preview = PreviewState::Idle;
        }
        self.submitting = true;
        self.error = None;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            tokio::task::spawn_blocking(move || b.enqueue_web_download(req)).await?
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.submitting = false;
                match result {
                    Ok(_) => {
                        this.cleanup(cx);
                        window.close_dialog(cx);
                        notify_success(t("manage.downloads.add.started"), window, cx);
                    }
                    Err(err) => {
                        this.error = Some(format!("{err:#}").into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn detected_kind_label(&self) -> Option<SharedString> {
        match &self.detected {
            Some(DownloadSource::DirectUrl(url)) => {
                Some(if url.scheme().eq_ignore_ascii_case("https") {
                    SharedString::new_static("HTTPS")
                } else {
                    SharedString::new_static("HTTP")
                })
            }
            Some(DownloadSource::LocalTorrent(_) | DownloadSource::RemoteTorrentUrl(_)) => {
                Some(t("manage.downloads.add.torrent_button"))
            }
            Some(DownloadSource::Magnet { .. }) => Some(t("manage.downloads.add.kind.magnet")),
            None => None,
        }
    }

    fn used_space_fraction(&self) -> Option<f32> {
        let free = self.free_space?;
        let total = self.total_space.filter(|&t| t > 0)?;
        let used = total.saturating_sub(free) as f64 / total as f64;
        Some(used.clamp(0.0, 1.0) as f32)
    }
}

impl Render for AddDownloadDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kind_pill = self.detected_kind_label();
        let bt_notice = self.render_bt_notice(cx);
        let preview = self.render_preview(cx);
        let after_download = self.render_after_download(cx);
        let free_text = self.free_space.map(|free| {
            t_args(
                "manage.downloads.space.idle_free",
                &[("free", &format_bytes(free))],
            )
        });
        let used_fraction = self.used_space_fraction();
        let selected_bytes = match &self.preview {
            PreviewState::Ready {
                preview, selected, ..
            } => preview
                .files
                .iter()
                .filter(|f| selected.contains(&f.index))
                .map(|f| f.length)
                .fold(0u64, u64::saturating_add),
            _ => 0,
        };
        let low_space = used_fraction.is_some_and(|used| used > 0.9)
            || (selected_bytes > 0 && self.free_space.is_some_and(|free| free < selected_bytes));
        let theme = cx.theme();
        let radius_lg = theme.radius_lg;
        let group_box = theme.group_box;
        let border = theme.border;
        let muted_fg = theme.muted_foreground;
        let primary = theme.primary;
        let danger = theme.danger;
        let mono = theme.mono_font_family.clone();

        let source_input =
            Input::new(&self.input)
                .large()
                .cleanable(true)
                .when_some(kind_pill, |inp, pill| {
                    inp.prefix(
                        div()
                            .flex_shrink_0()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(primary.opacity(0.15))
                            .text_xs()
                            .font_medium()
                            .text_color(primary)
                            .child(pill),
                    )
                });

        v_flex()
            .id("add-download-form")
            .debug_selector(|| "add-download-form".into())
            .gap_5()
            .pt_1()
            .pb_2()
            .child(
                div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(t("manage.downloads.add.subtitle")),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .child(t("manage.downloads.add.source_label")),
                            )
                            .child(
                                Button::new("add-pick-torrent")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::FolderOpen)
                                    .label(t("manage.downloads.add.browse_torrent"))
                                    .tooltip(t("manage.downloads.add.pick_torrent"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.pick_torrent_file(window, cx)
                                    })),
                            ),
                    )
                    .child(div().w_full().min_w_0().child(source_input)),
            )
            .children(bt_notice)
            .children(preview)
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(muted_fg)
                            .child(t("manage.downloads.add.save_to")),
                    )
                    .child(
                        v_flex()
                            .id("add-save-to-card")
                            .debug_selector(|| "add-save-to-card".into())
                            .w_full()
                            .px_3p5()
                            .py_2p5()
                            .gap_2()
                            .rounded(radius_lg)
                            .bg(group_box)
                            .border_1()
                            .border_color(border)
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_xs()
                                            .font_family(mono)
                                            .child(self.destination.display().to_string()),
                                    )
                                    .child(
                                        h_flex()
                                            .flex_shrink_0()
                                            .items_center()
                                            .gap_2p5()
                                            .when_some(free_text, |row, free| {
                                                row.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(if low_space {
                                                            danger
                                                        } else {
                                                            muted_fg
                                                        })
                                                        .when(low_space, |d| d.font_medium())
                                                        .child(free),
                                                )
                                            })
                                            .child(
                                                Button::new("add-change-folder")
                                                    .debug_selector(|| "add-change-folder".into())
                                                    .outline()
                                                    .small()
                                                    .label(t("manage.downloads.add.change_folder"))
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.pick_destination(window, cx)
                                                        },
                                                    )),
                                            ),
                                    ),
                            )
                            .when_some(used_fraction, |card, used| {
                                card.child(
                                    div()
                                        .id("add-download-disk-bar")
                                        .debug_selector(|| "add-download-disk-bar".into())
                                        .w_full()
                                        .h_1p5()
                                        .rounded_full()
                                        .bg(border)
                                        .overflow_hidden()
                                        .when(used > 0.0, |bar| {
                                            bar.child(
                                                div()
                                                    .h_full()
                                                    .w(relative(used))
                                                    .rounded_full()
                                                    .bg(if low_space { danger } else { primary }),
                                            )
                                        }),
                                )
                            }),
                    ),
            )
            .child(after_download)
    }
}

struct AddDownloadFooter {
    dialog: Entity<AddDownloadDialog>,
    _observe: Subscription,
}

impl AddDownloadFooter {
    fn new(dialog: Entity<AddDownloadDialog>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&dialog, |_, _, cx| cx.notify());
        Self {
            dialog,
            _observe: observe,
        }
    }
}

impl Render for AddDownloadFooter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.dialog.read(cx);
        let ready = state.can_submit(cx);
        let submitting = state.submitting;
        let error = state.error.clone();
        let dialog = self.dialog.clone();
        v_flex()
            .id("add-download-footer")
            .w_full()
            .gap_3()
            .when_some(error, |box_el, msg| {
                box_el.child(Alert::error("add-download-error", msg))
            })
            .child(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("add-download-cancel")
                            .outline()
                            .label(t("manage.downloads.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("add-download-submit")
                            .primary()
                            .label(t("manage.downloads.add.submit"))
                            .loading(submitting)
                            .disabled(!ready)
                            .on_click(move |_, window, cx| {
                                dialog.update(cx, |d, cx| d.submit(window, cx));
                            }),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{
        Bounds, TestAppContext, VisualTestContext, WindowBounds, WindowOptions, px, size,
    };

    #[test]
    fn recognizes_http_https_and_magnet_links() {
        assert!(is_download_link_text("https://example.com/game.zip"));
        assert!(is_download_link_text(
            "  HTTP://files.example.org/demo.7z  "
        ));
        assert!(is_download_link_text(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"
        ));
        assert!(!is_download_link_text(""));
        assert!(!is_download_link_text("file:///etc/passwd"));
        assert!(!is_download_link_text("just some notes"));
        assert!(!is_download_link_text("https://a.test\nhttps://b.test"));
    }

    #[gpui_kit::test]
    fn renders_direct_after_download_switches_and_copyable_aria2_command(cx: &mut TestAppContext) {
        crate::ui_tests::setup(cx);
        cx.update(|cx| {
            let settings = models(cx).settings.clone();
            settings.update(cx, |m, cx| {
                std::sync::Arc::make_mut(&mut m.app)
                    .web_downloads
                    .bittorrent = true;
                cx.notify();
            });
        });

        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1200.), px(900.)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, dialog) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| {
                    AddDownloadDialog::new(
                        Some(
                            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Demo"
                                .into(),
                        ),
                        window,
                        cx,
                    )
                })
            })
            .expect("window opens")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.run_until_parked();

        // Inject a missing aria2c state with copyable command + terminal launcher.
        // Cancel background probes so async completions cannot shift layout before clicks.
        vcx.update(|window, cx| {
            dialog.update(cx, |d, cx| {
                d.aria2_check_task = None;
                d.free_space_task = None;
                d.checking_aria2 = false;
                d.aria2_status = Some(Aria2Status::Missing {
                    can_auto_install: false,
                    install_command: Some("sudo pacman -S aria2".into()),
                    install_hint: "Install aria2c using your system package manager, then check again:".into(),
                    can_open_terminal: true,
                });
                cx.notify();
            });
            window.refresh();
            let _ = window.draw(cx);
        });

        // All 3 After download switches are directly visible in 3 side-by-side columns without More options.
        let extract_card = vcx
            .debug_bounds("add-opt-extract-card")
            .expect("extract card bounds");
        let trash_card = vcx
            .debug_bounds("add-opt-trash-card")
            .expect("trash card bounds");
        let lib_card = vcx
            .debug_bounds("add-opt-add-library-card")
            .expect("library card bounds");
        assert!(
            extract_card.right() <= trash_card.left() && trash_card.right() <= lib_card.left(),
            "3 option cards must sit side-by-side without overlap: {extract_card:?} {trash_card:?} {lib_card:?}"
        );
        assert!(vcx.debug_bounds("add-aria2-cmd-box").is_some());
        assert!(vcx.debug_bounds("add-aria2-copy").is_some());
        assert!(vcx.debug_bounds("add-aria2-open-terminal").is_some());

        // Clicking either the Switch or the surrounding card toggles cleanly ONCE (no double-toggle).
        let before_extract = vcx.read(|cx| dialog.read(cx).auto_extract);
        let switch_bounds = vcx
            .debug_bounds("add-opt-extract")
            .expect("extract switch bounds");
        vcx.simulate_click(switch_bounds.center(), gpui_kit::Modifiers::default());
        vcx.run_until_parked();
        assert_eq!(
            vcx.read(|cx| dialog.read(cx).auto_extract),
            !before_extract,
            "clicking switch directly must toggle once"
        );
        vcx.simulate_click(
            gpui_kit::point(extract_card.left() + px(12.), extract_card.center().y),
            gpui_kit::Modifiers::default(),
        );
        vcx.run_until_parked();
        assert_eq!(
            vcx.read(|cx| dialog.read(cx).auto_extract),
            before_extract,
            "clicking card label must also toggle once"
        );

        // Clicking Copy writes ONLY the raw shell command to the clipboard and flips copied feedback.
        let copy_bounds = vcx
            .debug_bounds("add-aria2-copy")
            .expect("copy button bounds");
        vcx.simulate_click(copy_bounds.center(), gpui_kit::Modifiers::default());
        vcx.run_until_parked();
        let copied_text = vcx.read(|cx| cx.read_from_clipboard().and_then(|c| c.text()));
        assert_eq!(copied_text.as_deref(), Some("sudo pacman -S aria2"));
        assert!(vcx.read(|cx| dialog.read(cx).aria2_copied));

        // Inside Flatpak (`can_open_terminal: false`), Open in terminal is hidden.
        vcx.update(|window, cx| {
            dialog.update(cx, |d, cx| {
                d.aria2_status = Some(Aria2Status::Missing {
                    can_auto_install: false,
                    install_command: Some("brew install aria2".into()),
                    install_hint: "Install aria2 with Homebrew.".into(),
                    can_open_terminal: false,
                });
                cx.notify();
            });
            window.refresh();
            let _ = window.draw(cx);
        });
        assert!(vcx.debug_bounds("add-aria2-cmd-box").is_some());
        assert!(vcx.debug_bounds("add-aria2-open-terminal").is_none());
    }

    #[gpui_kit::test]
    fn disk_bar_spans_full_width_of_save_to_card(cx: &mut TestAppContext) {
        crate::ui_tests::setup(cx);
        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1200.), px(900.)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, dialog) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| AddDownloadDialog::new(None, window, cx))
            })
            .expect("window opens")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.run_until_parked();

        vcx.update(|window, cx| {
            dialog.update(cx, |d, cx| {
                d.free_space_task = None;
                d.free_space = Some(1_200_000_000_000);
                d.total_space = Some(2_000_000_000_000);
                cx.notify();
            });
            window.refresh();
            let _ = window.draw(cx);
        });

        let card = vcx
            .debug_bounds("add-save-to-card")
            .expect("save-to card bounds");
        let bar = vcx
            .debug_bounds("add-download-disk-bar")
            .expect("disk bar bounds");
        let change_btn = vcx
            .debug_bounds("add-change-folder")
            .expect("change folder button bounds");

        assert!(
            bar.size.width > card.size.width * 0.85,
            "disk bar should span the save-to card width: bar={bar:?} card={card:?}"
        );
        assert!(
            (bar.right() - change_btn.right()).abs() <= px(2.),
            "disk bar right edge should align with Change button: bar={bar:?} button={change_btn:?}"
        );
    }
}
