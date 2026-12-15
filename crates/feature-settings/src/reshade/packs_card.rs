//! Curated 1-click ReShade shader packs card (`Standard Effects`, `SweetFX`,
//! `qUINT`, `AstrayFX`, `Prod80`) + `Open Shaders Directory` inside `ReshadePanel`.

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{AnyElement, Context, Window};
use irori_core::process::CancellationToken;
use irori_reshade::shader_packs::ShaderPackId;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use crate::graphics_mods::shader_packs_disclosure;

use super::ReshadePanel;

impl ReshadePanel {
    pub(super) fn load_shader_packs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.reshade_shader_packs(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((dir, packs)) = task.await else {
                return;
            };
            this.update_in(cx, |this, _, cx| {
                this.shaders_dir = Some(dir);
                this.installed_packs = packs;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn install_shader_pack(
        &mut self,
        pack: ShaderPackId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.installing_pack.is_some() || self.busy.is_some() {
            return;
        }
        self.installing_pack = Some(pack);
        let b = backend(cx);
        let id = self.id.clone();
        let progress: irori_core::install::ProgressSink = Arc::new(|_| {});
        let cancel = CancellationToken::new();
        let pack_name = pack.spec().name;
        let task = irori_ui::run(cx, async move {
            b.install_reshade_shader_pack(&id, pack, progress, cancel)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            this.update_in(cx, |this, window, cx| {
                this.installing_pack = None;
                match res {
                    Ok(files) => {
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.postfx.pack.installed_notice",
                                &[("name", pack_name), ("count", &files.to_string())],
                            )),
                            cx,
                        );
                        this.load_shader_packs(window, cx);
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.postfx.pack.install_failed")),
                            cx,
                        );
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn uninstall_shader_pack(
        &mut self,
        pack: ShaderPackId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.installing_pack.is_some() || self.busy.is_some() {
            return;
        }
        self.installing_pack = Some(pack);
        let b = backend(cx);
        let id = self.id.clone();
        let pack_name = pack.spec().name;
        let task = irori_ui::run(cx, async move {
            b.uninstall_reshade_shader_pack(&id, pack).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            this.update_in(cx, |this, window, cx| {
                this.installing_pack = None;
                match res {
                    Ok(files) => {
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.postfx.pack.uninstalled_notice",
                                &[("name", pack_name), ("count", &files.to_string())],
                            )),
                            cx,
                        );
                        this.load_shader_packs(window, cx);
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.postfx.pack.uninstall_failed")),
                            cx,
                        );
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn render_shader_packs_disclosure(
        &self,
        install_dir: &std::path::Path,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shaders_dir: PathBuf = self
            .shaders_dir
            .clone()
            .unwrap_or_else(|| install_dir.join("reshade-shaders"));
        let entity_toggle = cx.entity();
        let entity_install = cx.entity();
        let entity_uninstall = cx.entity();
        shader_packs_disclosure(
            "reshade",
            t("settings.postfx.packs.game_title"),
            "reshade-packs-tip",
            t("settings.postfx.packs.game_help"),
            &self.installed_packs,
            self.installing_pack,
            self.busy.is_some(),
            self.packs_open,
            Some(shaders_dir),
            move |_, cx| {
                entity_toggle.update(cx, |this, cx| {
                    this.packs_open = !this.packs_open;
                    cx.notify();
                });
            },
            move |pack_id, window, cx| {
                entity_install.update(cx, |this, cx| this.install_shader_pack(pack_id, window, cx));
            },
            move |pack_id, window, cx| {
                entity_uninstall.update(cx, |this, cx| {
                    this.uninstall_shader_pack(pack_id, window, cx)
                });
            },
            cx,
        )
    }
}
