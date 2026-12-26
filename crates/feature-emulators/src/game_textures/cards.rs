//! Texture pack status and installation controls.
use super::{EmuTexturesPanel, format_bytes, stage_label};
use crate::game_tools::{card, columns, engine_label};
use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div, px, rems,
};
use irori_services_emulation::{InstalledTexturePack, RemoteTexturePack, TexturePackStatus};
use irori_ui::backend;
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnExt as _, GameCover, HeroStatusCard, Pill, PillTone,
};
use irori_ui::i18n::{t, t_args};
impl EmuTexturesPanel {
    fn render_installed_card(
        &self,
        inst: &InstalledTexturePack,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let th = cx.theme();
        let (fg, muted_fg, sec, primary) =
            (th.foreground, th.muted_foreground, th.secondary, th.primary);
        v_flex()
            .w_full()
            .px_3p5()
            .py_3()
            .gap_3()
            .items_start()
            .rounded(px(10.))
            .bg(sec.opacity(0.65))
            .border_1()
            .border_color(primary.opacity(0.4))
            .child(
                v_flex()
                    .w_full()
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
                    .child(div().text_xs().text_color(muted_fg).child(t_args(
                        "settings.textures.source_label",
                        &[("source", inst.source.as_str())],
                    )))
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
                    .flex_wrap()
                    .items_center()
                    .child(
                        CapsuleBtn::outline("tex-remove-cancel", t("settings.textures.cancel"))
                            .debug("tex-remove-cancel")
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
                        .debug("tex-remove-confirm")
                        .btn_icon(IconName::Trash)
                        .off(busy)
                        .on_press(cx.listener(|this, _, window, cx| {
                            this.remove_installed(window, cx);
                        })),
                    )
                    .into_any_element()
            } else {
                CapsuleBtn::danger("tex-remove", t("settings.textures.remove"))
                    .debug("tex-remove")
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
            .flex_wrap()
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
                    .min_w(rems(9.))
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
                btn.debug(format!("tex-dl-{ix}"))
                    .btn_icon(IconName::Download)
                    .off(busy)
                    .on_press(cx.listener(move |this, _, window, cx| {
                        this.install_remote(pack_click.clone(), window, cx);
                    })),
            )
            .into_any_element()
    }

    fn render_progress(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (fg, primary) = (cx.theme().foreground, cx.theme().primary);
        self.busy_cancel.as_ref().map(|cancel| {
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
                        .debug("tex-cancel")
                        .btn_icon(IconName::X)
                        .on_press(cx.listener(move |_, _, _, cx| {
                            cancel_click.cancel();
                            cx.notify();
                        })),
                )
                .into_any_element()
        })
    }

    pub(super) fn render_ready(
        &self,
        status: &TexturePackStatus,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let busy = self.busy_cancel.is_some() || self.removing || self.fetching_remote;
        let (title, tone, selector) = match (status.installed.is_some(), status.ini_enabled) {
            (false, _) => (
                "settings.textures.not_installed",
                PillTone::Neutral,
                "tex-empty",
            ),
            (true, true) => (
                "settings.textures.ini_active",
                PillTone::Success,
                "tex-active",
            ),
            (true, false) => (
                "settings.textures.inactive",
                PillTone::Warning,
                "tex-inactive",
            ),
        };
        let mut hero = HeroStatusCard::new(IconName::Layers, t(title));
        hero.tone = tone;
        hero.debug_id = Some(selector.into());
        hero.subtitle = Some(engine_label(&status.engine_id, status.serial.as_deref()));
        if let Some(inst) = &status.installed {
            hero.badge = Some(
                Pill::tonal(format_bytes(inst.size_bytes), PillTone::Neutral).into_any_element(),
            );
        }
        hero.actions.push(
            CapsuleBtn::outline("tex-reload", t("settings.cheats.refresh"))
                .btn_icon(IconName::RefreshCw)
                .debug("tex-reload")
                .off(busy)
                .on_press(cx.listener(|this, _, window, cx| this.reload(false, window, cx)))
                .into_any_element(),
        );
        let installed_card = status
            .installed
            .as_ref()
            .map(|inst| self.render_installed_card(inst, busy, cx));

        let here = v_flex()
            .w_full()
            .gap_3()
            .text_sm()
            .when_some(backend(cx).game(&self.id), |d, game| {
                d.child(
                    h_flex()
                        .gap_3()
                        .child(GameCover::new(game.clone()).width(rems(4.5)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font_semibold()
                                .child(game.title.clone()),
                        ),
                )
            })
            .children(installed_card)
            .when(status.installed.is_none(), |d| {
                d.child(div().text_color(muted).child(t("settings.textures.desc")))
                    .when_some(status.target_dir.as_ref(), |d, path| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(path.display().to_string()),
                        )
                    })
            });
        let left = card(IconName::Images, t("settings.textures.here"), here, cx);
        let device = v_flex().w_full().gap_3().children(
            [
                (
                    "tex-install-archive",
                    "settings.textures.install_archive",
                    "settings.art.choose_file",
                    true,
                ),
                (
                    "tex-install-folder",
                    "settings.textures.install_folder",
                    "settings.bp.sound_pack.choose",
                    false,
                ),
            ]
            .into_iter()
            .map(|(id, desc, key, archive)| {
                h_flex()
                    .w_full()
                    .gap_2()
                    .justify_between()
                    .flex_wrap()
                    .child(div().text_sm().child(t(desc)))
                    .child(
                        CapsuleBtn::outline(id, t(key))
                            .btn_icon(IconName::FolderOpen)
                            .debug(id)
                            .off(busy)
                            .on_press(cx.listener(move |this, _, window, cx| {
                                this.install_local(archive, window, cx)
                            })),
                    )
            }),
        );
        let catalog = v_flex()
            .w_full()
            .gap_3()
            .items_start()
            .child(
                CapsuleBtn::outline("tex-search", t("settings.textures.refresh"))
                    .btn_icon(IconName::RefreshCw)
                    .debug("tex-search")
                    .busy(self.fetching_remote)
                    .off(busy)
                    .on_press(cx.listener(|this, _, window, cx| this.reload(true, window, cx))),
            )
            .when(
                status.available.is_empty() && self.searched && !self.fetching_remote,
                |d| {
                    d.child(
                        div()
                            .debug_selector(|| "tex-no-results".into())
                            .text_sm()
                            .font_semibold()
                            .child(t("settings.textures.empty_title")),
                    )
                },
            )
            .when(status.available.is_empty(), |d| {
                d.child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(t("settings.textures.empty_desc")),
                )
            })
            .children(
                status
                    .available
                    .iter()
                    .enumerate()
                    .map(|(ix, pack)| self.render_available_row(ix, pack, busy, cx)),
            );
        let right = v_flex()
            .w_full()
            .gap_3p5()
            .child(card(
                IconName::FolderOpen,
                t("settings.textures.device"),
                device,
                cx,
            ))
            .child(card(
                IconName::Globe,
                t("settings.textures.catalog"),
                catalog,
                cx,
            ));
        v_flex()
            .w_full()
            .gap_4()
            .child(hero)
            .children(self.render_progress(cx))
            .child(columns(window, left, right))
            .into_any_element()
    }
}
