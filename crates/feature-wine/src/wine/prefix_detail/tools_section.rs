//! Tools section of [`super::PrefixDetailView`]: Winetricks, Winetricks profile,
//! Wine configuration (`winecfg`), Registry Editor (`regedit`), Open folder, Stop Wine.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div,
};
use irori_core::cmd_spec::CancellationToken;
use irori_services_prefixes::{PrefixDetail, PrefixServiceExt as _};
use irori_settings_schema::prefix_profiles::PROFILE_GAMING_ID;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;

use super::PrefixDetailView;
use crate::common::{notify_error, notify_success};
use crate::wine::ui::pill_btn;

impl PrefixDetailView {
    fn run_tool(
        &mut self,
        label: SharedString,
        task: irori_ui::BackendTask<anyhow::Result<()>>,
        ok_msg: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tool_busy = Some(label);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.tool_busy = None;
                match res {
                    Ok(()) => {
                        if let Some(msg) = ok_msg {
                            notify_success(msg, window, cx);
                        }
                    }
                    Err(e) => {
                        notify_error(t("manage.wine.prefixes.detail.tool_failed"), &e, window, cx)
                    }
                }
                this.reload(window, cx);
            }) {
                tracing::debug!("prefix detail closed before tool completed: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn render_tools_section(
        &self,
        detail: &PrefixDetail,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let busy = self.tool_busy.is_some();
        let path_open = detail.path.clone();

        surface_box(cx)
            .w_full()
            .p_4()
            .child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("manage.wine.prefixes.detail.tools_title")),
                    )
                    .when_some(self.tool_busy.clone(), |col, status| {
                        col.child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .text_xs()
                                .text_color(c.muted)
                                .child(Spinner::new().small())
                                .child(status),
                        )
                    })
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .when(!cfg!(windows), |row| {
                                row.child(
                                    pill_btn(
                                        "pfx-tool-winetricks",
                                        t("manage.wine.prefixes.tool.winetricks"),
                                    )
                                    .outline()
                                    .disabled(busy)
                                    .icon(IconName::Wrench)
                                    .on_click(cx.listener(
                                        |this, _, w, cx| {
                                            let (b, p) = (backend(cx), this.path.clone());
                                            let task = irori_ui::run(cx, async move {
                                                b.run_prefix_winetricks(
                                                    &p,
                                                    Vec::new(),
                                                    CancellationToken::new(),
                                                )
                                                .await
                                                .map(|_| ())
                                            });
                                            this.run_tool(
                                                t("manage.wine.prefixes.tool.winetricks"),
                                                task,
                                                None,
                                                w,
                                                cx,
                                            );
                                        },
                                    )),
                                )
                                .child(
                                    pill_btn(
                                        "pfx-tool-gaming",
                                        t("manage.wine.prefixes.detail.apply_gaming_profile"),
                                    )
                                    .outline()
                                    .disabled(busy)
                                    .icon(IconName::Sparkles)
                                    .on_click(cx.listener(
                                        |this, _, w, cx| {
                                            let (b, p) = (backend(cx), this.path.clone());
                                            let task = irori_ui::run(cx, async move {
                                                b.apply_prefix_profile_to_dir(
                                                    &p,
                                                    PROFILE_GAMING_ID,
                                                    CancellationToken::new(),
                                                )
                                                .await
                                                .map(|_| ())
                                            });
                                            this.run_tool(
                                            t("manage.wine.prefixes.detail.apply_gaming_profile"),
                                            task,
                                            Some(t_args(
                                                "manage.wine.prefixes.detail.profile_applied",
                                                &[("profile", "Gaming")],
                                            )),
                                            w,
                                            cx,
                                        );
                                        },
                                    )),
                                )
                                .child(
                                    pill_btn(
                                        "pfx-tool-winecfg",
                                        t("manage.wine.prefixes.tool.winecfg"),
                                    )
                                    .outline()
                                    .disabled(busy)
                                    .icon(IconName::SlidersHorizontal)
                                    .on_click(cx.listener(
                                        |this, _, w, cx| {
                                            let (b, p) = (backend(cx), this.path.clone());
                                            let task = irori_ui::run(cx, async move {
                                                b.run_prefix_winecfg(&p).await.map(|_| ())
                                            });
                                            this.run_tool(
                                                t("manage.wine.prefixes.tool.winecfg"),
                                                task,
                                                None,
                                                w,
                                                cx,
                                            );
                                        },
                                    )),
                                )
                                .child(
                                    pill_btn(
                                        "pfx-tool-regedit",
                                        t("manage.wine.prefixes.tool.regedit"),
                                    )
                                    .outline()
                                    .disabled(busy)
                                    .icon(IconName::FileBraces)
                                    .on_click(cx.listener(
                                        |this, _, w, cx| {
                                            let (b, p) = (backend(cx), this.path.clone());
                                            let task = irori_ui::run(cx, async move {
                                                b.run_prefix_regedit(&p).await.map(|_| ())
                                            });
                                            this.run_tool(
                                                t("manage.wine.prefixes.tool.regedit"),
                                                task,
                                                None,
                                                w,
                                                cx,
                                            );
                                        },
                                    )),
                                )
                                .child(
                                    pill_btn(
                                        "pfx-tool-stop",
                                        t("manage.wine.prefixes.tool.stop_wine"),
                                    )
                                    .ghost()
                                    .disabled(busy)
                                    .icon(IconName::Square)
                                    .on_click(cx.listener(
                                        |this, _, w, cx| {
                                            let (b, p) = (backend(cx), this.path.clone());
                                            let task = irori_ui::run(cx, async move {
                                                b.stop_prefix_wine(&p).await
                                            });
                                            this.run_tool(
                                                t("manage.wine.prefixes.tool.stop_wine"),
                                                task,
                                                Some(t("manage.wine.prefixes.detail.wine_stopped")),
                                                w,
                                                cx,
                                            );
                                        },
                                    )),
                                )
                            })
                            .child(
                                pill_btn("pfx-tool-open", t("manage.wine.prefixes.open_folder"))
                                    .ghost()
                                    .icon(IconName::FolderOpen)
                                    .on_click(move |_, _, cx| cx.open_with_system(&path_open)),
                            ),
                    ),
            )
            .into_any_element()
    }
}
