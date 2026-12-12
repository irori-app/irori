//! Focused BIOS folders dialog: lets the user save a dedicated BIOS folder
//! or import individual BIOS files per console (starting with consoles whose
//! emulators are already installed), apply auto-detected BIOS folders in one
//! click, or point at one optional shared BIOS folder for everything.

mod render;

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _};
use gpui_kit::{
    App, AppContext as _, Context, ElementId, ParentElement as _, PathPromptOptions, Styled as _,
    Subscription, Window,
};
use irori_engines::bios::{DetectedBiosFolder, SystemBios};
use irori_services::EngineStatus;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::ops::engine_ops;
use super::ui::{dialog_title, dialog_width, muted_xs};
use crate::common::{PILL, notify_error};

pub(super) fn eid(prefix: &str, id: &str) -> ElementId {
    ElementId::Name(format!("{prefix}-{id}").into())
}

/// Open the BIOS folders manager modal.
pub(crate) fn open_bios_dialog(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let dialog = cx.new(|cx| BiosDialog::new(window, cx));
    let width = dialog_width(44., window);
    window.open_dialog(cx, move |d, _, cx| {
        let title = dialog_title(
            IconName::Cpu,
            cx.theme().warning,
            t("manage.emulators.bios.dialog_title"),
            Some(("bios-dialog-tip", t("manage.emulators.bios.description"))),
            cx,
        );
        let hint = muted_xs(t("manage.emulators.bios.drop_hint"), cx).flex_1();
        let close = Button::new("bios-dialog-close")
            .outline()
            .rounded(PILL)
            .label(t("manage.emulators.close"))
            .on_click(|_, window, cx| window.close_dialog(cx));
        d.title(title)
            .width(width)
            .child(dialog.clone())
            .footer(DialogFooter::new().child(hint).child(close))
    });
}

pub(super) struct BiosDialog {
    pub(super) statuses: Option<Vec<EngineStatus>>,
    pub(super) bios: HashMap<String, SystemBios>,
    pub(super) detected: Vec<DetectedBiosFolder>,
    pub(super) busy: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl BiosDialog {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ops = engine_ops(cx);
        let settings = models(cx).settings.clone();
        let subscriptions = vec![
            cx.observe_in(&ops, window, |this, _, window, cx| this.load(window, cx)),
            cx.observe_in(&settings, window, |this, _, window, cx| {
                this.load(window, cx)
            }),
        ];
        let mut this = Self {
            statuses: None,
            bios: HashMap::new(),
            detected: Vec::new(),
            busy: None,
            _subscriptions: subscriptions,
        };
        this.load(window, cx);
        this
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let (statuses, bios, detected) = futures::join!(
                b.engine_statuses(),
                b.bios_statuses(),
                b.detected_bios_folders(),
            );
            Ok((statuses, bios, detected))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((statuses, bios, detected)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.statuses = Some(statuses);
                this.bios = bios.into_iter().map(|b| (b.system.clone(), b)).collect();
                this.detected = detected;
                cx.notify();
            });
        })
        .detach();
    }

    fn run_bios_op(
        &mut self,
        busy_key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl std::future::Future<Output = anyhow::Result<()>> + Send + 'static,
    ) {
        self.busy = Some(busy_key);
        cx.notify();
        let task = irori_ui::run(cx, work);
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match res {
                    Ok(()) => this.load(window, cx),
                    Err(e) => {
                        notify_error(t("manage.emulators.folders.scan_failed"), &e, window, cx)
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn apply_detected(
        &mut self,
        detected: DetectedBiosFolder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let path = detected.path;
        if detected.systems.len() == 1
            && let Some(sys_id) = detected.systems.into_iter().next()
        {
            let key = sys_id.clone();
            self.run_bios_op(key, window, cx, async move {
                b.set_system_bios_folder(sys_id, path).await.map(|_| ())
            });
        } else {
            self.run_bios_op("shared".into(), window, cx, async move {
                b.set_bios_folder(path).await.map(|_| ())
            });
        }
    }

    pub(super) fn pick_shared_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("manage.emulators.bios.choose")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let b = backend(cx);
                this.run_bios_op("shared".into(), window, cx, async move {
                    b.set_bios_folder(path).await.map(|_| ())
                });
            });
        })
        .detach();
    }

    pub(super) fn clear_shared_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        self.run_bios_op("shared".into(), window, cx, async move {
            b.clear_bios_folder().await.map(|_| ())
        });
    }

    pub(super) fn pick_system_folder(
        &mut self,
        system_id: String,
        system_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t_args(
                "manage.emulators.bios.choose_for_system",
                &[("system", &system_name)],
            )),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let b = backend(cx);
                let key = system_id.clone();
                let id = system_id.clone();
                this.run_bios_op(key, window, cx, async move {
                    b.set_system_bios_folder(id, path).await.map(|_| ())
                });
            });
        })
        .detach();
    }

    pub(super) fn pick_system_files(
        &mut self,
        system_id: String,
        system_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t_args(
                "manage.emulators.bios.choose_file_for_system",
                &[("system", &system_name)],
            )),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            if paths.is_empty() {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                let b = backend(cx);
                let key = system_id.clone();
                let id = system_id.clone();
                this.run_bios_op(key, window, cx, async move {
                    b.import_system_bios_files(id, paths).await.map(|_| ())
                });
            });
        })
        .detach();
    }

    pub(super) fn handle_system_drop(
        &mut self,
        system_id: String,
        dropped: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if dropped.is_empty() || self.busy.is_some() {
            return;
        }
        let b = backend(cx);
        let key = system_id.clone();
        let paths = dropped.to_vec();
        // Inspect filesystem metadata off the GPUI UI thread so slow/FUSE drops
        // never stall rendering.
        self.run_bios_op(key, window, cx, async move {
            let single_dir = (paths.len() == 1)
                .then(|| paths.first().cloned())
                .flatten()
                .filter(|p| p.is_dir());
            if let Some(dir) = single_dir {
                b.set_system_bios_folder(system_id, dir).await.map(|_| ())
            } else {
                let files: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
                if files.is_empty() {
                    return Ok(());
                }
                b.import_system_bios_files(system_id, files)
                    .await
                    .map(|_| ())
            }
        });
    }

    pub(super) fn clear_system_folder(
        &mut self,
        system_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let key = system_id.clone();
        self.run_bios_op(key, window, cx, async move {
            b.clear_system_bios_folder(&system_id).await.map(|_| ())
        });
    }

    pub(super) fn system_installed(sys_id: &str, statuses: &[EngineStatus], cx: &App) -> bool {
        let chosen = backend(cx).system_engine(sys_id, statuses);
        let custom_installed = statuses.iter().any(|st| {
            st.manifest.custom
                && st.is_installed()
                && st.manifest.systems.iter().any(|s| s == sys_id)
        });
        custom_installed
            || irori_engines::choices_for(sys_id)
                .iter()
                .chain(chosen.iter())
                .any(|c| {
                    statuses.iter().any(|st| {
                        st.manifest.id == c.engine
                            && st.is_installed()
                            && c.core.as_deref().is_none_or(|core| st.has_core(core))
                    })
                })
    }
}
