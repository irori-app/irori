//! Visual Goverlay-style per-game Frame Interpolation panel (`None | LSFG-VK |
//! MAKO | AFMF | NVIDIA Smooth Motion`) with full MAKO / lsfg-vk / afmf-linux
//! controls, Spatial Scaling, full-color project logos, and integrated unified
//! Steam Launch Options bar.

mod afmf_card;
mod logos;
mod mako_card;

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Window, div,
};
use irori_core::{
    AfmfSettings, FrameGenLayer, GameId, LAYER_LSFG_VK, LAYER_MAKO, LsfgSettings, Runner,
};
use irori_runtime::frame_gen_install::{FrameGenTool, install_frame_gen_layer};
use irori_runtime::graphics::{HostGraphics, LsfgBlocker};
use irori_services::steam_launch_compose::SteamLaunchScope;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

pub(crate) use self::logos::drop_cached_logos;
use self::logos::{afmf_logo, logo_img, lsfg_logo, mako_logo, nvidia_logo};
use crate::steam_launch_bar::render_steam_launch_bar;
use crate::widgets::{CAPSULE_RADIUS, group_panel};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Method {
    None,
    LsfgVk,
    Mako,
    Afmf,
    SmoothMotion,
}

pub struct FrameGenPanel {
    id: GameId,
    graphics: Option<Arc<HostGraphics>>,
    probed: bool,
    installing: Option<FrameGenTool>,
    inline_header: bool,
}

impl FrameGenPanel {
    pub fn new(id: GameId) -> Self {
        Self {
            id,
            graphics: None,
            probed: false,
            installing: None,
            inline_header: false,
        }
    }

    pub(crate) fn with_inline_header(mut self, inline: bool) -> Self {
        self.inline_header = inline;
        self
    }

    pub(crate) fn render_method_selector(&self, entity: Entity<Self>, cx: &App) -> AnyElement {
        let method = self.current_method_app(cx);
        let show_afmf = method == Method::Afmf || self.has_amd_gpu();
        let show_smooth = method == Method::SmoothMotion || self.has_nvidia_gpu();
        let (border, secondary_bg) = {
            let th = cx.theme();
            (th.border, th.secondary)
        };
        let method_item =
            |id: &'static str, emblem: AnyElement, label: SharedString, target: Method| {
                let active = method == target;
                let btn = if active {
                    Button::new(id).primary()
                } else {
                    Button::new(id).ghost()
                };
                let entity = entity.clone();
                btn.small()
                    .rounded(CAPSULE_RADIUS)
                    .child(h_flex().items_center().gap_1p5().child(emblem).child(label))
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |this, cx| this.set_method(target, cx));
                    })
            };
        let mut rail = h_flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .p_1()
            .rounded(CAPSULE_RADIUS)
            .border_1()
            .border_color(border)
            .bg(secondary_bg.opacity(0.45))
            .child(method_item(
                "fg-method-none",
                Icon::new(IconName::Close).xsmall().into_any_element(),
                t("settings.framegen.method.none"),
                Method::None,
            ))
            .child(method_item(
                "fg-method-lsfg",
                logo_img(lsfg_logo()).into_any_element(),
                SharedString::new_static("LSFG-VK"),
                Method::LsfgVk,
            ))
            .child(method_item(
                "fg-method-mako",
                logo_img(mako_logo()).into_any_element(),
                SharedString::new_static("MAKO"),
                Method::Mako,
            ));
        if show_afmf {
            rail = rail.child(method_item(
                "fg-method-afmf",
                logo_img(afmf_logo()).into_any_element(),
                SharedString::new_static("AFMF"),
                Method::Afmf,
            ));
        }
        if show_smooth {
            rail = rail.child(method_item(
                "fg-method-smooth",
                logo_img(nvidia_logo()).into_any_element(),
                SharedString::new_static("NVIDIA Smooth Motion"),
                Method::SmoothMotion,
            ));
        }
        rail.into_any_element()
    }

    fn has_amd_gpu(&self) -> bool {
        self.graphics
            .as_deref()
            .is_some_and(|g| g.adapters.iter().any(|a| a.vendor_name() == "AMD"))
    }

    fn has_nvidia_gpu(&self) -> bool {
        self.graphics
            .as_deref()
            .is_some_and(|g| g.adapters.iter().any(|a| a.vendor_name() == "NVIDIA"))
    }

    pub(crate) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.probed {
            return;
        }
        self.probed = true;
        self.probe_graphics(window, cx);
    }

    fn probe_graphics(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let app = b.settings.app();
        let job = b.spawn_blocking(move || HostGraphics::probe(&app));
        let task = irori_ui::run(cx, async move { Ok(job.await?) });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(g) = task.await else { return };
            this.update_in(cx, |this, _, cx| {
                this.graphics = Some(Arc::new(g));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn install_tool(&mut self, tool: FrameGenTool, window: &mut Window, cx: &mut Context<Self>) {
        if self.installing.is_some() {
            return;
        }
        self.installing = Some(tool);
        cx.notify();
        let task = irori_ui::run(cx, async move { install_frame_gen_layer(tool).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.installing = None;
                match res {
                    Ok(tag) => {
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.framegen.installed_ok",
                                &[("name", tool.label()), ("version", tag.as_str())],
                            )),
                            cx,
                        );
                        this.probe_graphics(window, cx);
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}")).title(t_args(
                                "settings.framegen.install_failed",
                                &[("name", tool.label())],
                            )),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn current_method_app(&self, cx: &App) -> Method {
        let g = backend(cx).settings.game(&self.id);
        if g.smooth_motion {
            Method::SmoothMotion
        } else if g.afmf.enabled {
            Method::Afmf
        } else {
            match g.lsfg.active_layer() {
                Some(FrameGenLayer::Mako) => Method::Mako,
                Some(FrameGenLayer::LsfgVk) => Method::LsfgVk,
                None => Method::None,
            }
        }
    }

    fn current_method(&self, cx: &Context<Self>) -> Method {
        self.current_method_app(cx)
    }

    fn set_method(&mut self, method: Method, cx: &mut Context<Self>) {
        let b = backend(cx);
        let current = b.settings.game(&self.id);
        let mut lsfg = current.lsfg;
        let mut afmf = current.afmf;
        let mut smooth = false;
        match method {
            Method::None => {
                lsfg.enabled = false;
                afmf.enabled = false;
            }
            Method::LsfgVk => {
                lsfg.enabled = true;
                lsfg.layer = LAYER_LSFG_VK.into();
                afmf.enabled = false;
            }
            Method::Mako => {
                lsfg.enabled = true;
                lsfg.layer = LAYER_MAKO.into();
                afmf.enabled = false;
            }
            Method::Afmf => {
                lsfg.enabled = false;
                afmf.enabled = true;
            }
            Method::SmoothMotion => {
                lsfg.enabled = false;
                afmf.enabled = false;
                smooth = true;
            }
        }
        b.settings
            .set_game_value(&self.id, "iroriLsfg", serde_json::to_value(&lsfg).ok());
        b.settings
            .set_game_value(&self.id, "iroriAfmf", serde_json::to_value(&afmf).ok());
        b.settings.set_game_value(
            &self.id,
            "iroriSmoothMotion",
            Some(serde_json::Value::Bool(smooth)),
        );
        cx.notify();
    }

    pub(super) fn update_lsfg(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut LsfgSettings),
    ) {
        let b = backend(cx);
        let mut lsfg = b.settings.game(&self.id).lsfg;
        edit(&mut lsfg);
        b.settings
            .set_game_value(&self.id, "iroriLsfg", serde_json::to_value(&lsfg).ok());
        cx.notify();
    }

    pub(super) fn update_afmf(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut AfmfSettings),
    ) {
        let b = backend(cx);
        let mut afmf = b.settings.game(&self.id).afmf;
        edit(&mut afmf);
        b.settings
            .set_game_value(&self.id, "iroriAfmf", serde_json::to_value(&afmf).ok());
        cx.notify();
    }

    pub(super) fn chip_row<T: Copy + PartialEq + 'static>(
        &self,
        id_prefix: &'static str,
        label: SharedString,
        items: &[(SharedString, T)],
        current: T,
        on_pick: impl Fn(&mut Self, T, &mut Context<Self>) + Copy + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        v_flex()
            .w_full()
            .gap_1p5()
            .child(div().text_xs().font_semibold().child(label))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_1p5()
                    .children(items.iter().enumerate().map(|(ix, (text, val))| {
                        let v = *val;
                        let active = current == v;
                        let id = ElementId::Name(format!("fg-{id_prefix}-{ix}").into());
                        let btn = if active {
                            Button::new(id).primary()
                        } else {
                            Button::new(id).outline()
                        };
                        btn.xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .label(text.clone())
                            .on_click(cx.listener(move |this, _, _, cx| on_pick(this, v, cx)))
                    })),
            )
            .into_any_element()
    }

    pub(super) fn toggle_row(
        &self,
        id: &'static str,
        label: SharedString,
        help: SharedString,
        checked: bool,
        on_change: impl Fn(&mut Self, bool, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted_fg = cx.theme().muted_foreground;
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(div().text_xs().font_semibold().child(label))
                    .child(div().text_xs().text_color(muted_fg).child(help)),
            )
            .child(
                Switch::new(id)
                    .checked(checked)
                    .on_change(cx.listener(move |this, on: &bool, _, cx| on_change(this, *on, cx))),
            )
            .into_any_element()
    }
}

impl Render for FrameGenPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !cfg!(target_os = "linux") {
            return div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(t("settings.needs.linux"))
                .into_any_element();
        }
        let method = self.current_method(cx);
        let game = backend(cx).settings.game(&self.id);
        let lsfg = game.lsfg;
        let afmf = game.afmf;
        let muted_fg = cx.theme().muted_foreground;

        let has_mako = self.graphics.as_deref().is_some_and(|g| g.mako.is_some());
        let lsfg_blocker = self.graphics.as_deref().and_then(|g| g.lsfg_blocker());
        let lsfg_can_install = matches!(
            lsfg_blocker,
            Some(LsfgBlocker::NotInstalled | LsfgBlocker::Outdated)
        );
        let has_afmf = self.graphics.as_deref().is_some_and(|g| g.afmf);
        let has_smooth = self
            .graphics
            .as_deref()
            .is_some_and(|g| g.smooth_motion_blocker().is_none());
        let busy = self.installing.is_some();

        let standalone_selector = (!self.inline_header).then(|| {
            h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child(t("settings.framegen.title")),
                )
                .child(self.render_method_selector(cx.entity(), cx))
        });

        // Clean compact strip: only show actionable 1-click install buttons or
        // missing-requirement warnings for the currently selected method.
        let status_strip: Option<AnyElement> = self.graphics.as_ref().and_then(|_| {
            let mut items: Vec<AnyElement> = Vec::new();
            if lsfg_can_install && cfg!(target_arch = "x86_64") {
                items.push(
                    Button::new("fg-install-lsfg")
                        .outline()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Download)
                        .loading(self.installing == Some(FrameGenTool::LsfgVk))
                        .disabled(busy)
                        .label(t("settings.framegen.install_lsfg"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.install_tool(FrameGenTool::LsfgVk, window, cx);
                        }))
                        .into_any_element(),
                );
            } else if method == Method::LsfgVk
                && lsfg_blocker == Some(LsfgBlocker::NoLosslessScaling)
            {
                items.push(
                    Tag::secondary()
                        .xsmall()
                        .outline()
                        .child(t("settings.framegen.status.lsfg_needs_dll"))
                        .into_any_element(),
                );
            }
            if (self.has_amd_gpu() || method == Method::Afmf)
                && !has_afmf
                && cfg!(target_arch = "x86_64")
            {
                items.push(
                    Button::new("fg-install-afmf")
                        .outline()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Download)
                        .loading(self.installing == Some(FrameGenTool::Afmf))
                        .disabled(busy)
                        .label(t("settings.framegen.install_afmf"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.install_tool(FrameGenTool::Afmf, window, cx);
                        }))
                        .into_any_element(),
                );
            }
            if method == Method::Mako && !has_mako {
                items.push(
                    Tag::secondary()
                        .xsmall()
                        .outline()
                        .child(t("settings.framegen.status.mako_missing"))
                        .into_any_element(),
                );
            }
            if method == Method::SmoothMotion && !has_smooth {
                items.push(
                    Tag::secondary()
                        .xsmall()
                        .outline()
                        .child(t("settings.framegen.status.smooth_missing"))
                        .into_any_element(),
                );
            }
            (!items.is_empty()).then(|| {
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .children(items)
                    .into_any_element()
            })
        });

        let body: Option<AnyElement> = match method {
            Method::None => None,
            Method::Mako => Some(self.render_mako_cards(&lsfg, cx)),
            Method::LsfgVk => Some(self.render_lsfg_card(&lsfg, cx)),
            Method::Afmf => Some(self.render_afmf_cards(&afmf, cx)),
            Method::SmoothMotion => Some(
                group_panel(cx)
                    .p_4()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2p5()
                            .child(logo_img(nvidia_logo()))
                            .child(
                                div()
                                    .flex_1()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .child(t("settings.framegen.smooth_motion.desc")),
                            ),
                    )
                    .into_any_element(),
            ),
        };

        let steam_bar = (self.id.runner == Runner::Steam).then(|| {
            render_steam_launch_bar(
                "framegen-steam",
                SteamLaunchScope::PerGame(self.id.clone()),
                &[],
                cx,
            )
        });

        v_flex()
            .id("frame-gen-panel")
            .w_full()
            .min_w_0()
            .gap_2p5()
            .children(standalone_selector)
            .children(status_strip)
            .children(body)
            .children(steam_bar.flatten())
            .into_any_element()
    }
}
