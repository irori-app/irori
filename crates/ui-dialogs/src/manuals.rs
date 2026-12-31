//! Game manuals modal and smart 1-click manual opener:
//! - PDFs and rich documents open natively via the OS viewer off-thread.
//! - Plain text / Markdown / DOS `.nfo`/`.diz` (`<= 2 MiB`) open in the
//!   built-in monospace viewer modal.
//! - Scanned image manuals open in the built-in image page-flipper modal.
//!
//! All filesystem probing, validation, and process spawning live in
//! `irori_services::manuals` / `MetadataService` (zero `std::fs` here).

mod viewer;

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    Disableable as _, Icon, Sizable as _, Size, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Subscription, Window, div, rems,
};
use irori_core::util::format_bytes;
use irori_core::{GameId, Runner};
use irori_services::manuals::{
    MAX_INAPP_TEXT_BYTES, ManualDiscovery, ManualEntry, ManualKind, ManualSource,
};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnVariant, ModalShellSpec, close_modal_button, muted_xs, open_modal_shell,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::visible_size;
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

/// Open a discovered manual with the best viewer for its format:
/// text (`<= 2 MiB`) and images open in-app; PDFs and other documents open in
/// the host OS viewer off the UI thread.
pub fn open_manual_entry(entry: ManualEntry, window: &mut Window, cx: &mut App) {
    match entry.kind {
        ManualKind::Text if entry.size_bytes <= MAX_INAPP_TEXT_BYTES => {
            viewer::open_text_viewer(entry.path, entry.display_name, window, cx);
        }
        ManualKind::Image => {
            viewer::open_image_viewer(entry.path, entry.display_name, window, cx);
        }
        ManualKind::Pdf | ManualKind::Text | ManualKind::Document => {
            open_externally(entry.path, window, cx);
        }
    }
}

/// Validate a local manual file off-thread and open it (used for completed GOG
/// extra files in the Extras tab).
pub fn open_manual_path(path: PathBuf, window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    let task = irori_ui::run(
        cx,
        async move { b.metadata.validate_custom_manual(path).await },
    );
    window
        .spawn(cx, async move |cx| {
            let res = task.await;
            if let Err(err) = cx.update(|window, cx| match res {
                Ok(entry) => open_manual_entry(entry, window, cx),
                Err(e) => window.push_notification(
                    Notification::error(format!("{e:#}")).title(t("game.manuals.open_failed")),
                    cx,
                ),
            }) {
                tracing::debug!("open_manual_path window gone: {err:#}");
            }
        })
        .detach();
}

/// Re-validate `path` and open it with the OS default viewer off-thread.
pub(super) fn open_externally(path: PathBuf, window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    let task = irori_ui::run(cx, async move {
        let canonical = b.metadata.validate_manual_for_open(path).await?;
        let target = canonical.clone();
        b.spawn_blocking(move || open::that_detached(&target))
            .await
            .map_err(anyhow::Error::from)?
            .map_err(|e| anyhow::anyhow!("opening {}: {e}", canonical.display()))
    });
    window
        .spawn(cx, async move |cx| {
            if let Err(e) = task.await
                && let Err(err) = cx.update(|window, cx| {
                    window.push_notification(
                        Notification::error(format!("{e:#}")).title(t("game.manuals.open_failed")),
                        cx,
                    );
                })
            {
                tracing::debug!("open_externally window gone: {err:#}");
            }
        })
        .detach();
}

/// Open the Manuals modal for `id` (lists discovered manuals, manages custom
/// manual attachment, and offers on-demand ScreenScraper manual download).
pub fn open_manuals_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    open_manuals_dialog_with(id, None, None, window, cx);
}

/// Open the Manuals modal pre-seeded with already-discovered results when
/// called from `GamePage`.
pub fn open_manuals_dialog_with(
    id: GameId,
    initial: Option<ManualDiscovery>,
    extra_manual: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let title = backend(cx)
        .game(&id)
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string());
    let view = cx.new(|cx| ManualsDialog::new(id, initial, extra_manual, window, cx));
    open_modal_shell(
        ModalShellSpec::new(
            t_args("game.manuals.dialog_title", &[("title", &title)]),
            36.0,
        ),
        Rc::new(move |_, _| view.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

fn source_label(source: ManualSource) -> SharedString {
    match source {
        ManualSource::Custom => t("game.manuals.source_custom"),
        ManualSource::Exo => SharedString::new_static("eXo"),
        ManualSource::ScreenScraper => SharedString::new_static("ScreenScraper"),
        ManualSource::GogExtras => SharedString::new_static("GOG"),
        ManualSource::RomSidecar => t("game.manuals.source_rom"),
        ManualSource::GameFolder => t("game.manuals.source_folder"),
    }
}

fn kind_icon(kind: ManualKind) -> IconName {
    match kind {
        ManualKind::Pdf => IconName::BookOpen,
        ManualKind::Text | ManualKind::Document => IconName::FileText,
        ManualKind::Image => IconName::Image,
    }
}

struct ManualsDialog {
    id: GameId,
    extra_manual: Option<String>,
    discovery: ManualDiscovery,
    loading: bool,
    fetching_ss: bool,
    ss_ready: bool,
    _sub: Subscription,
}

impl ManualsDialog {
    fn new(
        id: GameId,
        initial: Option<ManualDiscovery>,
        extra_manual: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let lib = models(cx).library.clone();
        let sub = cx.observe_in(&lib, window, |this, _, window, cx| {
            this.reload(window, cx);
        });
        let loading = initial.is_none();
        let mut this = Self {
            id,
            extra_manual,
            discovery: initial.unwrap_or_default(),
            loading,
            fetching_ss: false,
            ss_ready: false,
            _sub: sub,
        };
        if loading {
            this.reload(window, cx);
        }
        this.check_screenscraper_ready(window, cx);
        this
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let id = self.id.clone();
        let extra = self.extra_manual.clone();
        let task = irori_ui::state::run_infallible(cx, async move {
            b.metadata.discover_manuals(&id, extra).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(found) = task.await else {
                return;
            };
            if let Err(err) = this.update(cx, |this, cx| {
                this.discovery = found;
                this.loading = false;
                cx.notify();
            }) {
                tracing::debug!("manuals dialog closed before reload finished: {err:#}");
            }
        })
        .detach();
    }

    fn check_screenscraper_ready(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.id.runner != Runner::Emulation || irori_ui::models::viewer_mode(cx) {
            return;
        }
        let enabled = models(cx).settings.read(cx).app.screenscraper.enabled;
        let online = models(cx).accounts.read(cx).online;
        if !enabled || !online {
            return;
        }
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            let st = b.metadata.screenscraper_status().await;
            st.configured && st.username.is_some()
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Some(ready) = task.await
                && let Err(err) = this.update(cx, |this, cx| {
                    this.ss_ready = ready;
                    cx.notify();
                })
            {
                tracing::debug!("manuals dialog closed before screenscraper status: {err:#}");
            }
        })
        .detach();
    }

    fn attach_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if irori_ui::models::viewer_mode(cx) {
            return;
        }
        let start = backend(cx)
            .game(&self.id)
            .and_then(|g| g.install_path())
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let pick = irori_ui::file_picker::pick_file_in_dir(start, t("game.manuals.pick_title"), cx);
        let id = self.id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let Some(chosen) = pick.await else {
                return;
            };
            let validate_task = cx.update(|_, cx| {
                let b = backend(cx);
                let p = chosen.clone();
                irori_ui::run(
                    cx,
                    async move { b.metadata.validate_custom_manual(p).await },
                )
            });
            let Ok(task) = validate_task else {
                return;
            };
            match task.await {
                Ok(entry) => {
                    let path_str = entry.path.to_string_lossy().into_owned();
                    let save_task = cx.update(|_, cx| {
                        let b = backend(cx);
                        let gid = id.clone();
                        irori_ui::run(cx, async move {
                            let svc = b.clone();
                            b.spawn_blocking(move || {
                                svc.userdata.set_manual_path(&gid, Some(path_str))
                            })
                            .await
                            .map_err(anyhow::Error::from)
                        })
                    });
                    if let Ok(t_save) = save_task
                        && let Err(e) = t_save.await
                    {
                        if let Err(err) = cx.update(|window, cx| {
                            window.push_notification(
                                Notification::error(format!("{e:#}"))
                                    .title(t("game.manuals.save_failed")),
                                cx,
                            );
                        }) {
                            tracing::debug!("manuals dialog gone before save error: {err:#}");
                        }
                    } else if let Err(err) =
                        this.update_in(cx, |this, window, cx| this.reload(window, cx))
                    {
                        tracing::debug!("manuals dialog gone before reload: {err:#}");
                    }
                }
                Err(e) => {
                    if let Err(err) = cx.update(|window, cx| {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("game.manuals.invalid_file")),
                            cx,
                        );
                    }) {
                        tracing::debug!("manuals dialog gone before invalid file error: {err:#}");
                    }
                }
            }
        })
        .detach();
    }

    fn clear_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if irori_ui::models::viewer_mode(cx) {
            return;
        }
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move {
            let svc = b.clone();
            b.spawn_blocking(move || svc.userdata.set_manual_path(&id, None))
                .await
                .map_err(anyhow::Error::from)
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Err(e) = task.await {
                if let Err(err) = cx.update(|window, cx| {
                    window.push_notification(
                        Notification::error(format!("{e:#}")).title(t("game.manuals.save_failed")),
                        cx,
                    );
                }) {
                    tracing::debug!("manuals dialog gone before clear error: {err:#}");
                }
            } else if let Err(err) = this.update_in(cx, |this, window, cx| this.reload(window, cx))
            {
                tracing::debug!("manuals dialog gone before clear reload: {err:#}");
            }
        })
        .detach();
    }

    fn fetch_screenscraper(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.fetching_ss || irori_ui::models::viewer_mode(cx) {
            return;
        }
        self.fetching_ss = true;
        cx.notify();
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move {
            b.metadata.fetch_screenscraper_manual(&id).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.fetching_ss = false;
                match res {
                    Ok(Some(_)) => {
                        window.push_notification(
                            Notification::success(t("game.manuals.ss_downloaded")),
                            cx,
                        );
                        this.reload(window, cx);
                    }
                    Ok(None) => {
                        window.push_notification(
                            Notification::info(t("game.manuals.ss_not_found")),
                            cx,
                        );
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("game.manuals.ss_failed")),
                            cx,
                        );
                    }
                }
                cx.notify();
            }) {
                tracing::debug!("manuals dialog gone before screenscraper result: {err:#}");
            }
        })
        .detach();
    }

    fn render_row(
        &self,
        ix: usize,
        entry: &ManualEntry,
        viewer: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let meta = format!(
            "{} · {} · {}",
            source_label(entry.source),
            entry.kind.format_badge(&entry.path),
            format_bytes(entry.size_bytes),
        );
        let open_entry = entry.clone();
        let reveal_path = entry.path.clone();
        let is_custom = entry.source == ManualSource::Custom;
        let remove_tip = t("game.manuals.remove_custom");
        surface_box(cx)
            .flex()
            .w_full()
            .items_center()
            .gap_2p5()
            .px_3()
            .py_2()
            .child(Icon::new(kind_icon(entry.kind)).small().flex_shrink_0())
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .truncate()
                            .child(entry.display_name.clone()),
                    )
                    .child(muted_xs(meta, cx).truncate()),
            )
            .child(
                Button::new(("manual-open", ix))
                    .outline()
                    .xsmall()
                    .rounded_full()
                    .label(t("game.manuals.open"))
                    .on_click(move |_, window, cx| {
                        open_manual_entry(open_entry.clone(), window, cx)
                    }),
            )
            .child(
                Button::new(("manual-reveal", ix))
                    .ghost()
                    .xsmall()
                    .icon(IconName::FolderOpen)
                    .tooltip(t("game.extras.show"))
                    .accessibility_label(t("game.extras.show"))
                    .on_click(move |_, _, cx| cx.reveal_path(&reveal_path)),
            )
            .when(is_custom && !viewer, |row| {
                row.child(CapsuleBtn {
                    icon: Some(IconName::Trash),
                    size: Size::XSmall,
                    compact: true,
                    tooltip: Some(remove_tip.clone()),
                    a11y_label: Some(remove_tip),
                    on_click: Some(Box::new(
                        cx.listener(|this, _, window, cx| this.clear_custom(window, cx)),
                    )),
                    ..CapsuleBtn::new(("manual-remove", ix).into(), CapsuleBtnVariant::Ghost)
                })
            })
    }
}

impl Render for ManualsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = UiColors::of(cx);
        let viewer = irori_ui::models::viewer_mode(cx);
        let has_ss = self
            .discovery
            .entries
            .iter()
            .any(|e| e.source == ManualSource::ScreenScraper);
        let show_ss_btn = self.ss_ready && !has_ss && !viewer;
        let rem = window.rem_size();
        let max_list_h = (visible_size(window).height - rem * 18.0).max(rems(10.0).to_pixels(rem));

        let missing_banner = self.discovery.missing_custom.as_ref().map(|missing| {
            let name = missing
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| missing.display().to_string());
            surface_box(cx)
                .flex()
                .w_full()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(colors.warning)
                        .truncate()
                        .child(t_args("game.manuals.missing_custom", &[("name", &name)])),
                )
                .when(!viewer, |row| {
                    row.child(
                        Button::new("manual-missing-replace")
                            .outline()
                            .xsmall()
                            .label(t("game.manuals.replace"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.attach_custom(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("manual-missing-clear")
                            .ghost()
                            .xsmall()
                            .label(t("game.left_off.clear"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.clear_custom(window, cx)),
                            ),
                    )
                })
        });

        let list_body = if self.loading {
            h_flex()
                .py_6()
                .justify_center()
                .child(Spinner::new())
                .into_any_element()
        } else if self.discovery.entries.is_empty() {
            muted_xs(t("game.manuals.empty"), cx).into_any_element()
        } else {
            v_flex()
                .id("manuals-list")
                .w_full()
                .max_h(max_list_h)
                .overflow_y_scrollbar()
                .gap_2()
                .children(
                    self.discovery
                        .entries
                        .iter()
                        .enumerate()
                        .map(|(ix, entry)| self.render_row(ix, entry, viewer, cx)),
                )
                .into_any_element()
        };

        let left_footer = (!viewer).then(|| {
            h_flex()
                .gap_1p5()
                .flex_wrap()
                .child(
                    Button::new("manual-attach")
                        .outline()
                        .small()
                        .icon(IconName::Plus)
                        .label(t("game.manuals.attach"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.attach_custom(window, cx)),
                        ),
                )
                .when(show_ss_btn, |row| {
                    row.child(
                        Button::new("manual-fetch-ss")
                            .ghost()
                            .small()
                            .icon(IconName::Download)
                            .loading(self.fetching_ss)
                            .disabled(self.fetching_ss)
                            .label(t("game.manuals.fetch_screenscraper"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.fetch_screenscraper(window, cx)
                            })),
                    )
                })
                .into_any_element()
        });

        v_flex()
            .w_full()
            .gap_3()
            .children(missing_banner)
            .child(list_body)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .flex_wrap()
                    .pt_2()
                    .border_t_1()
                    .border_color(colors.hairline)
                    .child(left_footer.unwrap_or_else(|| div().into_any_element()))
                    .child(close_modal_button("manuals-done", t("game.details.done"))),
            )
    }
}
