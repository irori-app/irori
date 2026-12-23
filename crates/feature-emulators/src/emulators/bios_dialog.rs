//! Focused BIOS folders dialog: lets the user save a dedicated BIOS folder
//! or import individual BIOS files per console, apply auto-detected BIOS
//! folders in one click, or point at one optional shared BIOS folder.

mod render;

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::{
    App, AppContext as _, Context, ElementId, IntoElement as _, ParentElement as _, Styled as _,
    Subscription, Window,
};
use irori_engines::bios::{DetectedBiosFolder, SystemBios};
use irori_services::EngineStatus;
use irori_ui::components::PillTone;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::ops::engine_ops;
use super::ui::{TitledDialog, choice_installed, close_btn, open_titled_dialog, prompt_paths};
use crate::common::{muted_xs, notify_error};

pub(super) fn eid(prefix: &str, id: &str) -> ElementId {
    ElementId::Name(format!("{prefix}-{id}").into())
}

/// Open the BIOS folders manager modal.
pub(crate) fn open_bios_dialog(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let dialog = cx.new(|cx| BiosDialog::new(window, cx));
    open_titled_dialog(
        TitledDialog {
            width_rem: 44.,
            icon: IconName::Cpu,
            tone: PillTone::Warning,
            title: t("manage.emulators.bios.dialog_title"),
            tip: Some(("bios-dialog-tip", t("manage.emulators.bios.description"))),
        },
        Rc::new(move |_, _| dialog.clone().into_any_element()),
        Some(Rc::new(|_, cx| {
            DialogFooter::new()
                .child(muted_xs(t("manage.emulators.bios.drop_hint"), cx).flex_1())
                .child(close_btn("bios-dialog-close", t("manage.emulators.close")))
                .into_any_element()
        })),
        window,
        cx,
    );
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
        let (b, path) = (backend(cx), detected.path);
        if detected.systems.len() == 1
            && let Some(sys_id) = detected.systems.into_iter().next()
        {
            self.run_bios_op(sys_id.clone(), window, cx, async move {
                b.set_system_bios_folder(sys_id, path).await.map(|_| ())
            });
        } else {
            self.run_bios_op("shared".into(), window, cx, async move {
                b.set_bios_folder(path).await.map(|_| ())
            });
        }
    }

    pub(super) fn pick_shared_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        prompt_paths(
            false,
            true,
            false,
            t("manage.emulators.bios.choose"),
            window,
            cx,
            |this, paths, window, cx| {
                let Some(path) = paths.into_iter().next() else {
                    return;
                };
                let b = backend(cx);
                this.run_bios_op("shared".into(), window, cx, async move {
                    b.set_bios_folder(path).await.map(|_| ())
                });
            },
        );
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
        prompt_paths(
            false,
            true,
            false,
            t_args(
                "manage.emulators.bios.choose_for_system",
                &[("system", &system_name)],
            ),
            window,
            cx,
            move |this, paths, window, cx| {
                let Some(path) = paths.into_iter().next() else {
                    return;
                };
                let (b, key) = (backend(cx), system_id.clone());
                this.run_bios_op(key, window, cx, async move {
                    b.set_system_bios_folder(system_id, path).await.map(|_| ())
                });
            },
        );
    }

    pub(super) fn pick_system_files(
        &mut self,
        system_id: String,
        system_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        prompt_paths(
            true,
            false,
            true,
            t_args(
                "manage.emulators.bios.choose_file_for_system",
                &[("system", &system_name)],
            ),
            window,
            cx,
            move |this, paths, window, cx| {
                let (b, key) = (backend(cx), system_id.clone());
                this.run_bios_op(key, window, cx, async move {
                    b.import_system_bios_files(system_id, paths)
                        .await
                        .map(|_| ())
                });
            },
        );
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
        let (b, key, paths) = (backend(cx), system_id.clone(), dropped.to_vec());
        // Inspect filesystem metadata off the GPUI UI thread so slow/FUSE drops never stall rendering.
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
        self.run_bios_op(system_id.clone(), window, cx, async move {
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
                .any(|c| choice_installed(c, statuses))
    }
}
