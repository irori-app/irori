//! Desktop per-game `Texture packs` panel for emulated games (PCSX2, PPSSPP,
//! Dolphin, DuckStation, Azahar) styled with `irori-ui-kit` capsule controls
//! and tonal pills.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, Render, SharedString, Styled as _, Task, Window, div, px,
};
use irori_core::GameId;
use irori_core::process::CancellationToken;
use irori_services_emulation::{
    EmulationServiceExt as _, InstalledTexturePack, RemoteTexturePack, TextureInstallProgress,
    TexturePackStatus, TextureStage,
};
use irori_ui::backend;
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnExt as _, EmptyState, Pill, PillTone, SectionCard,
};
use irori_ui::i18n::{t, t_args};

enum LoadState {
    Idle,
    Loading,
    Ready(Box<TexturePackStatus>),
    Failed(SharedString),
}

fn format_bytes(bytes: u64) -> SharedString {
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * MB;
    if bytes as f64 >= GB {
        format!("{:.2} GB", bytes as f64 / GB).into()
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / MB).into()
    } else if bytes >= 1024 {
        format!("{} KB", bytes / 1024).into()
    } else {
        format!("{bytes} B").into()
    }
}

fn stage_label(stage: TextureStage) -> SharedString {
    t(match stage {
        TextureStage::CheckingSpace => "settings.textures.stage.space",
        TextureStage::Downloading => "settings.textures.stage.downloading",
        TextureStage::Verifying => "settings.textures.stage.verifying",
        TextureStage::Extracting => "settings.textures.stage.extracting",
        TextureStage::EnablingIni => "settings.textures.stage.enabling",
    })
}

const PROGRESS_NOTIFY_STEP_BYTES: u64 = 512 * 1024;

fn stage_code(stage: TextureStage) -> u8 {
    match stage {
        TextureStage::CheckingSpace => 0,
        TextureStage::Downloading => 1,
        TextureStage::Verifying => 2,
        TextureStage::Extracting => 3,
        TextureStage::EnablingIni => 4,
    }
}

pub struct EmuTexturesPanel {
    id: GameId,
    load: LoadState,
    fetching_remote: bool,
    busy_cancel: Option<CancellationToken>,
    progress: Option<TextureInstallProgress>,
    _progress_task: Option<Task<()>>,
    confirm_remove: bool,
    removing: bool,
}

impl EmuTexturesPanel {
    pub fn new(id: GameId) -> Self {
        Self {
            id,
            load: LoadState::Idle,
            fetching_remote: false,
            busy_cancel: None,
            progress: None,
            _progress_task: None,
            confirm_remove: false,
            removing: false,
        }
    }

    pub fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.load, LoadState::Idle) {
            self.reload(true, window, cx);
        }
    }

    fn reload(&mut self, fetch_remote: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_remove = false;
        if fetch_remote {
            self.fetching_remote = true;
        }
        if matches!(self.load, LoadState::Idle | LoadState::Failed(_)) {
            self.load = LoadState::Loading;
        }
        cx.notify();
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move {
            b.list_emu_texture_packs(&id, fetch_remote).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, _, cx| {
                this.fetching_remote = false;
                this.load = match res {
                    Ok(st) => LoadState::Ready(Box::new(st)),
                    Err(e) => LoadState::Failed(format!("{e:#}").into()),
                };
                cx.notify();
            }) {
                tracing::debug!(?err, "emu textures panel released before reload completed");
            }
        })
        .detach();
    }

    fn install_remote(
        &mut self,
        pack: RemoteTexturePack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy_cancel.is_some() {
            return;
        }
        self.confirm_remove = false;
        let cancel = CancellationToken::new();
        self.busy_cancel = Some(cancel.clone());
        let initial = Some(TextureInstallProgress {
            stage: TextureStage::CheckingSpace,
            downloaded: 0,
            total: (pack.size_bytes > 0).then_some(pack.size_bytes),
        });
        self.progress = initial;
        let (tx, mut rx) = tokio::sync::watch::channel(initial);
        let last_stage = AtomicU8::new(stage_code(TextureStage::CheckingSpace));
        let last_bytes = AtomicU64::new(0);
        let on_progress: Arc<dyn Fn(TextureInstallProgress) + Send + Sync> = Arc::new(move |p| {
            let sc = stage_code(p.stage);
            let prev_stage = last_stage.load(Ordering::Relaxed);
            let prev_bytes = last_bytes.load(Ordering::Relaxed);
            let done = p.total.is_some_and(|t| t > 0 && p.downloaded >= t);
            if sc != prev_stage
                || done
                || p.downloaded.saturating_sub(prev_bytes) >= PROGRESS_NOTIFY_STEP_BYTES
            {
                last_stage.store(sc, Ordering::Relaxed);
                last_bytes.store(p.downloaded, Ordering::Relaxed);
                tx.send_modify(|slot| *slot = Some(p));
            }
        });
        self._progress_task = Some(cx.spawn(async move |this, cx| {
            while rx.changed().await.is_ok() {
                let snap = *rx.borrow_and_update();
                if this
                    .update(cx, |this, cx| {
                        this.progress = snap;
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
        cx.notify();
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move {
            b.install_remote_texture_pack(&id, pack, cancel, on_progress)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.busy_cancel = None;
                this._progress_task = None;
                this.progress = None;
                match res {
                    Ok(st) => {
                        this.load = LoadState::Ready(Box::new(st));
                        window.push_notification(
                            Notification::success(t("settings.textures.installed_ok"))
                                .title(t("settings.textures.title")),
                            cx,
                        );
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.textures.title")),
                            cx,
                        );
                    }
                }
                cx.notify();
            }) {
                tracing::debug!(
                    ?err,
                    "emu textures panel released before remote install completed"
                );
            }
        })
        .detach();
    }

    fn install_local(&mut self, files: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy_cancel.is_some() {
            return;
        }
        self.confirm_remove = false;
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files,
            directories: !files,
            multiple: false,
            prompt: Some(t("settings.textures.install_local")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.run_local_install(path, window, cx);
            }) {
                tracing::debug!(
                    ?err,
                    "emu textures panel released before local path pick completed"
                );
            }
        })
        .detach();
    }

    fn run_local_install(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let cancel = CancellationToken::new();
        self.busy_cancel = Some(cancel.clone());
        cx.notify();
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move {
            b.install_local_texture_pack(&id, path, cancel).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.busy_cancel = None;
                match res {
                    Ok(st) => {
                        this.load = LoadState::Ready(Box::new(st));
                        window.push_notification(
                            Notification::success(t("settings.textures.installed_ok"))
                                .title(t("settings.textures.title")),
                            cx,
                        );
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.textures.title")),
                            cx,
                        );
                    }
                }
                cx.notify();
            }) {
                tracing::debug!(
                    ?err,
                    "emu textures panel released before local install completed"
                );
            }
        })
        .detach();
    }

    fn remove_installed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.removing || self.busy_cancel.is_some() {
            return;
        }
        self.confirm_remove = false;
        self.removing = true;
        cx.notify();
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.remove_emu_texture_pack(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.removing = false;
                match res {
                    Ok(st) => {
                        this.load = LoadState::Ready(Box::new(st));
                        window.push_notification(
                            Notification::success(t("settings.textures.removed_ok"))
                                .title(t("settings.textures.title")),
                            cx,
                        );
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.textures.title")),
                            cx,
                        );
                    }
                }
                cx.notify();
            }) {
                tracing::debug!(?err, "emu textures panel released before removal completed");
            }
        })
        .detach();
    }

    fn render_installed_card(
        &self,
        inst: &InstalledTexturePack,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let th = cx.theme();
        let (fg, muted_fg, sec, primary) =
            (th.foreground, th.muted_foreground, th.secondary, th.primary);
        h_flex()
            .w_full()
            .px_3p5()
            .py_3()
            .gap_3()
            .items_center()
            .justify_between()
            .rounded(px(10.))
            .bg(sec.opacity(0.65))
            .border_1()
            .border_color(primary.opacity(0.4))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .flex_wrap()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(fg)
                                    .child(SharedString::from(inst.name.clone())),
                            )
                            .child(Pill::tonal(
                                t("settings.textures.installed_badge"),
                                PillTone::Success,
                            ))
                            .child(Pill::tonal(
                                format_bytes(inst.size_bytes),
                                PillTone::Neutral,
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(SharedString::from(
                                inst.installed_dir.to_string_lossy().into_owned(),
                            )),
                    ),
            )
            .child(if self.confirm_remove && !self.removing {
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        CapsuleBtn::outline("tex-remove-cancel", t("settings.textures.cancel"))
                            .off(busy)
                            .on_press(cx.listener(|this, _, _, cx| {
                                this.confirm_remove = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        CapsuleBtn::danger(
                            "tex-remove-confirm",
                            t("settings.textures.confirm_remove"),
                        )
                        .btn_icon(IconName::Trash)
                        .off(busy)
                        .on_press(cx.listener(|this, _, window, cx| {
                            this.remove_installed(window, cx);
                        })),
                    )
                    .into_any_element()
            } else {
                CapsuleBtn::danger("tex-remove", t("settings.textures.remove"))
                    .btn_icon(IconName::Trash)
                    .busy(self.removing)
                    .off(busy)
                    .on_press(cx.listener(|this, _, _, cx| {
                        this.confirm_remove = true;
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .into_any_element()
    }

    fn render_available_row(
        &self,
        ix: usize,
        pack: &RemoteTexturePack,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let th = cx.theme();
        let (fg, muted_fg, sec, border) =
            (th.foreground, th.muted_foreground, th.secondary, th.border);
        let pack_click = pack.clone();
        let size_lbl = if pack.size_bytes > 0 {
            Some(Pill::tonal(format_bytes(pack.size_bytes), PillTone::Info))
        } else {
            None
        };
        let mut btn = CapsuleBtn::primary("tex-dl", t("settings.textures.download_install"));
        btn.id = ("tex-dl", ix).into();
        h_flex()
            .id(("tex-avail-row", ix))
            .w_full()
            .px_3p5()
            .py_2p5()
            .gap_3()
            .items_center()
            .justify_between()
            .rounded(px(10.))
            .bg(sec.opacity(0.42))
            .border_1()
            .border_color(border.opacity(0.6))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .flex_wrap()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(fg)
                                    .child(SharedString::from(pack.name.clone())),
                            )
                            .children(size_lbl),
                    )
                    .child(div().text_xs().text_color(muted_fg).child(t_args(
                        "settings.textures.source_label",
                        &[("source", pack.source.as_str())],
                    ))),
            )
            .child(
                btn.btn_icon(IconName::Download)
                    .off(busy)
                    .on_press(cx.listener(move |this, _, window, cx| {
                        this.install_remote(pack_click.clone(), window, cx);
                    })),
            )
            .into_any_element()
    }

    fn render_ready(&self, status: &TexturePackStatus, cx: &mut Context<Self>) -> AnyElement {
        let th = cx.theme();
        let (fg, primary) = (th.foreground, th.primary);
        let busy = self.busy_cancel.is_some();

        let header = h_flex()
            .w_full()
            .gap_2()
            .items_center()
            .justify_between()
            .flex_wrap()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(Pill::tonal(
                        SharedString::from(status.engine_id.to_uppercase()),
                        PillTone::Neutral,
                    ))
                    .when_some(status.serial.as_ref(), |d, s| {
                        d.child(Pill::tonal(SharedString::from(s.clone()), PillTone::Info))
                    })
                    .when(status.ini_enabled, |d| {
                        d.child(Pill::tonal(
                            t("settings.textures.ini_active"),
                            PillTone::Success,
                        ))
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(
                        CapsuleBtn::outline(
                            "tex-install-archive",
                            t("settings.textures.install_archive"),
                        )
                        .btn_icon(IconName::FolderOpen)
                        .off(busy)
                        .on_press(cx.listener(|this, _, window, cx| {
                            this.install_local(true, window, cx);
                        })),
                    )
                    .child(
                        CapsuleBtn::outline(
                            "tex-install-folder",
                            t("settings.textures.install_folder"),
                        )
                        .btn_icon(IconName::FolderOpen)
                        .off(busy)
                        .on_press(cx.listener(|this, _, window, cx| {
                            this.install_local(false, window, cx);
                        })),
                    )
                    .child(
                        CapsuleBtn::outline("tex-search", t("settings.textures.refresh"))
                            .btn_icon(IconName::RefreshCw)
                            .busy(self.fetching_remote)
                            .off(busy)
                            .on_press(cx.listener(|this, _, window, cx| {
                                this.reload(true, window, cx);
                            })),
                    ),
            );

        let progress_banner = self.busy_cancel.as_ref().map(|cancel| {
            let cancel_click = cancel.clone();
            let prog = self.progress;
            let msg: SharedString = match prog {
                Some(p) => {
                    let st = stage_label(p.stage);
                    if let Some(total) = p.total.filter(|t| *t > 0) {
                        format!(
                            "{st} · {} / {}",
                            format_bytes(p.downloaded),
                            format_bytes(total)
                        )
                        .into()
                    } else {
                        st
                    }
                }
                None => t("settings.textures.stage.extracting"),
            };
            h_flex()
                .w_full()
                .px_3p5()
                .py_2p5()
                .gap_3()
                .items_center()
                .justify_between()
                .rounded(px(10.))
                .bg(primary.opacity(0.12))
                .border_1()
                .border_color(primary.opacity(0.35))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(Spinner::new())
                        .child(div().text_sm().font_semibold().text_color(fg).child(msg)),
                )
                .child(
                    CapsuleBtn::danger("tex-cancel", t("settings.textures.cancel"))
                        .btn_icon(IconName::X)
                        .on_press(cx.listener(move |_, _, _, cx| {
                            cancel_click.cancel();
                            cx.notify();
                        })),
                )
                .into_any_element()
        });

        let installed_card = status
            .installed
            .as_ref()
            .map(|inst| self.render_installed_card(inst, busy, cx));

        let available_list: Option<AnyElement> = if status.available.is_empty() {
            status.installed.is_none().then(|| {
                EmptyState::new(IconName::Images, t("settings.textures.empty_title"))
                    .description(t("settings.textures.empty_desc"))
                    .into_any_element()
            })
        } else {
            Some(
                v_flex()
                    .w_full()
                    .gap_2()
                    .children(
                        status
                            .available
                            .iter()
                            .enumerate()
                            .map(|(ix, pack)| self.render_available_row(ix, pack, busy, cx)),
                    )
                    .into_any_element(),
            )
        };

        v_flex()
            .w_full()
            .gap_4()
            .child(
                SectionCard::new()
                    .first(true)
                    .padded(true)
                    .title(t("settings.textures.title"))
                    .description(t("settings.textures.desc"))
                    .row(
                        v_flex()
                            .w_full()
                            .gap_3()
                            .child(header)
                            .children(progress_banner)
                            .children(installed_card)
                            .children(available_list)
                            .into_any_element(),
                    ),
            )
            .into_any_element()
    }
}

impl Render for EmuTexturesPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.busy_cancel.is_some();
        match &self.load {
            LoadState::Idle | LoadState::Loading => h_flex()
                .w_full()
                .py_8()
                .justify_center()
                .items_center()
                .gap_2()
                .child(Spinner::new())
                .child(div().text_sm().child(t("settings.textures.loading")))
                .into_any_element(),
            LoadState::Failed(err) => {
                EmptyState::new(IconName::CircleAlert, t("settings.textures.title"))
                    .description(err.clone())
                    .action(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .flex_wrap()
                            .justify_center()
                            .child(
                                CapsuleBtn::primary("tex-retry", t("settings.textures.retry"))
                                    .btn_icon(IconName::RefreshCw)
                                    .off(busy)
                                    .on_press(cx.listener(|this, _, window, cx| {
                                        this.reload(true, window, cx);
                                    })),
                            )
                            .child(
                                CapsuleBtn::outline(
                                    "tex-fail-archive",
                                    t("settings.textures.install_archive"),
                                )
                                .btn_icon(IconName::FolderOpen)
                                .off(busy)
                                .on_press(cx.listener(
                                    |this, _, window, cx| {
                                        this.install_local(true, window, cx);
                                    },
                                )),
                            )
                            .child(
                                CapsuleBtn::outline(
                                    "tex-fail-folder",
                                    t("settings.textures.install_folder"),
                                )
                                .btn_icon(IconName::FolderOpen)
                                .off(busy)
                                .on_press(cx.listener(
                                    |this, _, window, cx| {
                                        this.install_local(false, window, cx);
                                    },
                                )),
                            ),
                    )
                    .into_any_element()
            }
            LoadState::Ready(status) => self.render_ready(status, cx),
        }
    }
}
