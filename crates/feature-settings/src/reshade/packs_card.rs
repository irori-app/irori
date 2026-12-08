//! Curated 1-click ReShade shader packs card (`Standard Effects`, `SweetFX`,
//! `qUINT`, `AstrayFX`, `Prod80`) + `Open Shaders Directory` inside `ReshadePanel`.

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement as _, ParentElement as _, Styled as _, Window, div,
    rems,
};
use irori_core::process::CancellationToken;
use irori_reshade::shader_packs::{SHADER_PACKS, ShaderPackId};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use crate::widgets::{CAPSULE_RADIUS, group_panel};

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

    pub(super) fn render_shader_packs_card(
        &self,
        install_dir: &std::path::Path,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (muted_fg, primary, border, secondary_bg, radius) = {
            let th = cx.theme();
            (
                th.muted_foreground,
                th.primary,
                th.border,
                th.secondary,
                th.radius,
            )
        };
        let shaders_dir: PathBuf = self
            .shaders_dir
            .clone()
            .unwrap_or_else(|| install_dir.join("reshade-shaders"));
        let busy_pack = self.installing_pack;

        group_panel(cx)
            .p_4()
            .child(
                v_flex()
                    .w_full()
                    .gap_2p5()
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Icon::new(IconName::Sparkles).small().text_color(primary),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .child(t("settings.postfx.packs.title")),
                                    ),
                            )
                            .child(
                                Button::new("reshade-open-shaders-dir")
                                    .outline()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::FolderOpen)
                                    .label(t("settings.postfx.open_shaders"))
                                    .on_click(move |_, _, cx| cx.open_with_system(&shaders_dir)),
                            ),
                    )
                    .children(SHADER_PACKS.iter().map(|spec| {
                        let installed = self.installed_packs.contains(&spec.id);
                        let pack_id = spec.id;
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .rounded(radius)
                            .border_1()
                            .border_color(border)
                            .bg(secondary_bg.opacity(0.3))
                            .px_3()
                            .py_2()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w(rems(12.))
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(div().text_xs().font_semibold().child(spec.name))
                                            .child(if installed {
                                                Tag::primary()
                                                    .xsmall()
                                                    .child(t("settings.postfx.pack.installed"))
                                            } else {
                                                Tag::secondary()
                                                    .xsmall()
                                                    .outline()
                                                    .child(t("settings.postfx.pack.not_installed"))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted_fg)
                                            .child(t(spec.description_key)),
                                    ),
                            )
                            .child(
                                Button::new(ElementId::Name(
                                    format!("reshade-pack-{}", spec.slug).into(),
                                ))
                                .outline()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .label(if installed {
                                    t("settings.postfx.pack.reinstall")
                                } else {
                                    t("settings.postfx.pack.install")
                                })
                                .loading(busy_pack == Some(pack_id))
                                .disabled(busy_pack.is_some() || self.busy.is_some())
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.install_shader_pack(pack_id, window, cx)
                                    },
                                )),
                            )
                    })),
            )
            .into_any_element()
    }
}
