//! Curated 1-click ReShade shader packs card + `Open Shaders Directory` inside `ReshadePanel`.

use irori_services_media_tuning::MediaTuningServiceExt as _;
use std::sync::Arc;

use gpui_kit::{AnyElement, Context, Window};
use irori_core::cmd_spec::CancellationToken;
use irori_reshade::shader_packs::ShaderPackId;
use irori_ui::backend;
use irori_ui::i18n::t;

use crate::graphics_mods::{ShaderPacksSpec, notify_pack_op, shader_packs_disclosure, spawn_task};

use super::ReshadePanel;

impl ReshadePanel {
    pub(super) fn load_shader_packs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (b, id) = (backend(cx), self.id.clone());
        spawn_task(
            window,
            cx,
            async move { b.reshade_shader_packs(&id).await },
            |this, res, _, cx| {
                if let Ok((dir, packs)) = res {
                    this.shaders_dir = Some(dir);
                    this.installed_packs = packs;
                    cx.notify();
                }
            },
        );
    }

    fn run_pack_op(
        &mut self,
        pack: ShaderPackId,
        install: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.installing_pack.is_some() || self.state.busy.is_some() {
            return;
        }
        self.installing_pack = Some(pack);
        let (b, id, pack_name) = (backend(cx), self.id.clone(), pack.spec().name);
        spawn_task(
            window,
            cx,
            async move {
                if install {
                    b.install_reshade_shader_pack(
                        &id,
                        pack,
                        Arc::new(|_| {}),
                        CancellationToken::new(),
                    )
                    .await
                } else {
                    b.uninstall_reshade_shader_pack(&id, pack).await
                }
            },
            move |this, res, w, cx| {
                this.installing_pack = None;
                if notify_pack_op(install, pack_name, res, w, cx) {
                    this.load_shader_packs(w, cx);
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    pub(super) fn render_shader_packs_disclosure(
        &self,
        install_dir: &std::path::Path,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dir = self
            .shaders_dir
            .clone()
            .unwrap_or_else(|| install_dir.join("reshade-shaders"));
        shader_packs_disclosure(
            ShaderPacksSpec {
                id_prefix: "reshade",
                title: t("settings.postfx.packs.game_title"),
                tip_key: "reshade-packs-tip",
                tip_text: t("settings.postfx.packs.game_help"),
                installed_packs: &self.installed_packs,
                busy_pack: self.installing_pack,
                disabled: self.state.busy.is_some(),
                open: self.packs_open,
                open_shaders_dir: Some(dir),
            },
            |this, cx| {
                this.packs_open = !this.packs_open;
                cx.notify();
            },
            Self::run_pack_op,
            cx,
        )
    }
}
