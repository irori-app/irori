//! Desktop per-game `Texture packs` panel for emulated games (PCSX2, PPSSPP,
//! Dolphin, DuckStation, Azahar) styled with `irori-ui-kit` capsule controls
//! and tonal pills.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, IntoElement, ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _,
    Task, Window, div,
};
use irori_core::GameId;
use irori_core::process::CancellationToken;
use irori_services_emulation::{
    EmulationServiceExt as _, RemoteTexturePack, TextureInstallProgress, TexturePackStatus,
    TextureStage,
};
use irori_ui::backend;
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnExt as _, EmptyState, ModalShellSpec, PillTone, open_modal_shell,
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
    searched: bool,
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
            searched: false,
            busy_cancel: None,
            progress: None,
            _progress_task: None,
            confirm_remove: false,
            removing: false,
        }
    }

    pub fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.load, LoadState::Idle) {
            self.reload(false, window, cx);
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
                this.searched = fetch_remote;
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
                this.review_install(path, window, cx);
            }) {
                tracing::debug!(
                    ?err,
                    "emu textures panel released before local path pick completed"
                );
            }
        })
        .detach();
    }

    fn review_install(&self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        let name = path.display().to_string();
        let mut spec = ModalShellSpec::new(t("settings.textures.install_local"), 32.);
        spec.icon = Some((IconName::Layers, PillTone::Primary));
        let current = match &self.load {
            LoadState::Ready(st) => st.installed.as_ref().map(|pack| pack.name.clone()),
            _ => None,
        };
        open_modal_shell(
            spec,
            Rc::new(move |_, cx| {
                v_flex()
                    .w_full()
                    .gap_2()
                    .text_sm()
                    .child(name.clone())
                    .when_some(current.as_ref(), |d, n| {
                        d.child(
                            div().text_color(cx.theme().danger).child(t_args(
                                "settings.textures.replace",
                                &[("name", n.as_str())],
                            )),
                        )
                    })
                    .into_any_element()
            }),
            Some(Rc::new(move |_, _| {
                let action = view.clone();
                let source = path.clone();
                h_flex()
                    .w_full()
                    .justify_end()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        CapsuleBtn::outline("tex-cancel-local", t("settings.textures.cancel"))
                            .debug("tex-cancel-local")
                            .on_press(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        CapsuleBtn::primary("tex-confirm-local", t("settings.common.install"))
                            .debug("tex-confirm-local")
                            .on_press(move |_, window, cx| {
                                window.close_dialog(cx);
                                action.update(cx, |this, cx| {
                                    this.run_local_install(source.clone(), window, cx)
                                })
                            }),
                    )
                    .into_any_element()
            })),
            window,
            cx,
        );
    }

    fn run_local_install(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy_cancel.is_some() || self.removing || self.fetching_remote {
            return;
        }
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
}

mod cards;

#[cfg(test)]
mod tests;

impl Render for EmuTexturesPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                                    .debug("tex-retry")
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
            LoadState::Ready(status) => self.render_ready(status, window, cx),
        }
    }
}
