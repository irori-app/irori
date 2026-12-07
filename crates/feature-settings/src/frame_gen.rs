//! Visual Goverlay-style per-game Frame Interpolation panel (`None | LSFG-VK |
//! MAKO | NVIDIA Smooth Motion`) with full MAKO / lsfg-vk sliders, Spatial
//! Scaling controls, and integrated unified Steam Launch Options bar.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Window, div, rems,
};
use irori_core::{FrameGenLayer, GameId, LAYER_LSFG_VK, LAYER_MAKO, LsfgSettings, Runner};
use irori_runtime::graphics::HostGraphics;
use irori_services::steam_launch_compose::SteamLaunchScope;
use irori_ui::backend;
use irori_ui::i18n::t;

use crate::steam_launch_bar::render_steam_launch_bar;
use crate::widgets::{CAPSULE_RADIUS, SegmentedOption, capsule_choice, group_panel};

/// Monochrome 24x24 vector emblems for each Frame Generation method so buttons
/// stay crisp and legible across every light and dark theme.
const SVG_LSFG_DUCK: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M14.5 4.2c-2.2 0-3.9 1.6-4.1 3.7-.1.9.1 1.7.5 2.4-.7.6-1.9 1.1-3.4 1.1-1.6 0-2.8-.6-3.7-1.4-.4-.4-1.1-.1-1.1.5 0 4.6 3.5 8.5 8.8 8.5 4.9 0 8.2-3 8.2-6.8 0-1.9-.9-3.6-2.3-4.6l2.3-.9c.5-.2.5-.9 0-1.1l-2-.8c-.7-.4-1.9-.6-3.2-.6zm.9 2.6a.9.9 0 1 1 0 1.8.9.9 0 0 1 0-1.8z"/></svg>"#;
const SVG_MAKO_FIN: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M3 17.5c3.5-.6 6.2-2.7 8.4-6.4C13.2 8 15.6 5.6 19.2 4c-1.4 3.4-1.6 6.6-.4 9.7.9 2.2 2.1 3.4 3.2 4.3H3v-.5zm1.5-5.3c2-.5 3.6-1.5 4.9-3.1-1.9.4-3.7 1.3-5.2 2.7l.3.4z"/></svg>"#;
const SVG_SMOOTH_MOTION: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 4.5C6.8 4.5 2.5 7.9 1.2 12c1.3 4.1 5.6 7.5 10.8 7.5 5.2 0 9.5-3.4 10.8-7.5-1.3-4.1-5.6-7.5-10.8-7.5zm0 12.2c-2.9 0-5.2-2.1-5.2-4.7S9.1 7.3 12 7.3s5.2 2.1 5.2 4.7-2.3 4.7-5.2 4.7zm0-7.4c-1.5 0-2.7 1.2-2.7 2.7s1.2 2.7 2.7 2.7 2.7-1.2 2.7-2.7-1.2-2.7-2.7-2.7z"/></svg>"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Method {
    None,
    LsfgVk,
    Mako,
    SmoothMotion,
}

pub struct FrameGenPanel {
    id: GameId,
    graphics: Option<Arc<HostGraphics>>,
    probed: bool,
}

impl FrameGenPanel {
    pub fn new(id: GameId) -> Self {
        Self {
            id,
            graphics: None,
            probed: false,
        }
    }

    pub(crate) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.probed {
            return;
        }
        self.probed = true;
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

    fn current_method(&self, cx: &Context<Self>) -> Method {
        let g = backend(cx).settings.game(&self.id);
        if g.smooth_motion {
            Method::SmoothMotion
        } else {
            match g.lsfg.active_layer() {
                Some(FrameGenLayer::Mako) => Method::Mako,
                Some(FrameGenLayer::LsfgVk) => Method::LsfgVk,
                None => Method::None,
            }
        }
    }

    fn set_method(&mut self, method: Method, cx: &mut Context<Self>) {
        let b = backend(cx);
        let mut lsfg = b.settings.game(&self.id).lsfg;
        let mut smooth = false;
        match method {
            Method::None => {
                lsfg.enabled = false;
            }
            Method::LsfgVk => {
                lsfg.enabled = true;
                lsfg.layer = LAYER_LSFG_VK.into();
            }
            Method::Mako => {
                lsfg.enabled = true;
                lsfg.layer = LAYER_MAKO.into();
            }
            Method::SmoothMotion => {
                lsfg.enabled = false;
                smooth = true;
            }
        }
        b.settings
            .set_game_value(&self.id, "iroriLsfg", serde_json::to_value(&lsfg).ok());
        b.settings.set_game_value(
            &self.id,
            "iroriSmoothMotion",
            Some(serde_json::Value::Bool(smooth)),
        );
        cx.notify();
    }

    fn update_lsfg(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut LsfgSettings)) {
        let b = backend(cx);
        let mut lsfg = b.settings.game(&self.id).lsfg;
        edit(&mut lsfg);
        b.settings
            .set_game_value(&self.id, "iroriLsfg", serde_json::to_value(&lsfg).ok());
        cx.notify();
    }

    fn chip_row<T: Copy + PartialEq + 'static>(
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

    fn toggle_row(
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

    fn render_mako_cards(&self, lsfg: &LsfgSettings, cx: &mut Context<Self>) -> AnyElement {
        let (border, primary, muted_fg) = {
            let th = cx.theme();
            (th.border, th.primary, th.muted_foreground)
        };
        let off_label = t("settings.framegen.method.none");

        let mode_switch = capsule_choice(
            [
                SegmentedOption {
                    id: ElementId::Name(SharedString::new_static("fg-mako-fixed")),
                    debug_id: "fg-mako-fixed".into(),
                    label: t("settings.framegen.mako.mode_fixed"),
                    tooltip: None,
                    selected: !lsfg.adaptive_mode,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.update_lsfg(cx, |s| s.adaptive_mode = false);
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name(SharedString::new_static("fg-mako-adaptive")),
                    debug_id: "fg-mako-adaptive".into(),
                    label: t("settings.framegen.mako.mode_adaptive"),
                    tooltip: None,
                    selected: lsfg.adaptive_mode,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.update_lsfg(cx, |s| s.adaptive_mode = true);
                    })),
                },
            ],
            false,
            cx,
        );

        let fg_card = group_panel(cx).p_4().child(
            v_flex()
                .w_full()
                .gap_3()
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
                                .child(Icon::new(IconName::Sparkles).small().text_color(primary))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .child(t("settings.framegen.card.generation")),
                                ),
                        )
                        .child(mode_switch),
                )
                .when(!lsfg.adaptive_mode, |col| {
                    col.child(self.chip_row(
                        "mako-mult",
                        t("settings.framegen.multiplier"),
                        &[
                            ("2×".into(), 2u8),
                            ("3×".into(), 3),
                            ("4×".into(), 4),
                            ("5×".into(), 5),
                        ],
                        lsfg.multiplier.clamp(2, 5),
                        |this, v, cx| this.update_lsfg(cx, |s| s.multiplier = v),
                        cx,
                    ))
                })
                .when(lsfg.adaptive_mode, |col| {
                    col.child(self.chip_row(
                        "mako-target-fps",
                        t("settings.framegen.mako.target_fps"),
                        &[
                            ("60 FPS".into(), 60u16),
                            ("90 FPS".into(), 90),
                            ("120 FPS".into(), 120),
                            ("144 FPS".into(), 144),
                            ("165 FPS".into(), 165),
                            ("240 FPS".into(), 240),
                        ],
                        lsfg.target_fps,
                        |this, v, cx| this.update_lsfg(cx, |s| s.target_fps = v),
                        cx,
                    ))
                })
                .child(self.chip_row(
                    "mako-flow",
                    t("settings.framegen.flow_scale"),
                    &[
                        ("25%".into(), 25u8),
                        ("50%".into(), 50),
                        ("75%".into(), 75),
                        ("85%".into(), 85),
                        ("100%".into(), 100),
                    ],
                    lsfg.flow_scale,
                    |this, v, cx| this.update_lsfg(cx, |s| s.flow_scale = v),
                    cx,
                ))
                .child(self.chip_row(
                    "mako-headroom",
                    t("settings.framegen.mako.gpu_headroom"),
                    &[
                        (off_label.clone(), 0u8),
                        ("5%".into(), 5),
                        ("10%".into(), 10),
                        ("15%".into(), 15),
                        ("20%".into(), 20),
                    ],
                    lsfg.gpu_headroom_percent,
                    |this, v, cx| this.update_lsfg(cx, |s| s.gpu_headroom_percent = v),
                    cx,
                ))
                .child(self.chip_row(
                    "mako-base-cap",
                    t("settings.framegen.mako.base_fps_cap"),
                    &[
                        (off_label.clone(), 0u16),
                        ("30".into(), 30),
                        ("40".into(), 40),
                        ("45".into(), 45),
                        ("60".into(), 60),
                        ("72".into(), 72),
                        ("90".into(), 90),
                    ],
                    lsfg.base_fps_cap,
                    |this, v, cx| this.update_lsfg(cx, |s| s.base_fps_cap = v),
                    cx,
                ))
                .child(self.chip_row(
                    "mako-refresh",
                    t("settings.framegen.mako.refresh_threshold"),
                    &[
                        (off_label.clone(), 0u16),
                        ("60 Hz".into(), 60),
                        ("90 Hz".into(), 90),
                        ("120 Hz".into(), 120),
                        ("144 Hz".into(), 144),
                    ],
                    lsfg.refresh_threshold,
                    |this, v, cx| this.update_lsfg(cx, |s| s.refresh_threshold = v),
                    cx,
                ))
                .child(
                    v_flex()
                        .w_full()
                        .pt_2p5()
                        .border_t_1()
                        .border_color(border)
                        .gap_2p5()
                        .child(self.toggle_row(
                            "fg-mako-perf",
                            t("settings.framegen.performance_mode"),
                            t("settings.framegen.performance_mode_help"),
                            lsfg.performance_mode,
                            |this, on, cx| this.update_lsfg(cx, |s| s.performance_mode = on),
                            cx,
                        ))
                        .child(self.toggle_row(
                            "fg-mako-ultra",
                            t("settings.framegen.mako.ultra_perf"),
                            t("settings.framegen.mako.ultra_perf_help"),
                            lsfg.ultra_performance,
                            |this, on, cx| this.update_lsfg(cx, |s| s.ultra_performance = on),
                            cx,
                        ))
                        .child(self.toggle_row(
                            "fg-mako-fp16",
                            t("settings.framegen.mako.fp16"),
                            t("settings.framegen.mako.fp16_help"),
                            lsfg.fp16_acceleration,
                            |this, on, cx| this.update_lsfg(cx, |s| s.fp16_acceleration = on),
                            cx,
                        ))
                        .child(self.toggle_row(
                            "fg-mako-live",
                            t("settings.framegen.mako.live_switch"),
                            t("settings.framegen.mako.live_switch_help"),
                            lsfg.live_fg_switch,
                            |this, on, cx| this.update_lsfg(cx, |s| s.live_fg_switch = on),
                            cx,
                        )),
                ),
        );

        let scaling_method = lsfg.scaling_method.as_str();
        let scaling_methods: Vec<(SharedString, &'static str)> = vec![
            (off_label, ""),
            ("NIS".into(), "nis"),
            ("FSR".into(), "fsr"),
            ("SGSM".into(), "sgsm"),
            ("Bicubic".into(), "bicubic"),
            ("Catmull-Rom".into(), "catmull_rom"),
            ("Bilinear".into(), "bilinear"),
        ];
        let scaling_active = !scaling_method.is_empty();
        let scaling_card = group_panel(cx).p_4().child(
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    v_flex()
                        .gap_0p5()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(Icon::new(IconName::Scaling).small().text_color(primary))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .child(t("settings.framegen.mako.spatial_scaling")),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted_fg)
                                .child(t("settings.framegen.mako.spatial_scaling_help")),
                        ),
                )
                .child(
                    h_flex().w_full().flex_wrap().gap_1p5().children(
                        scaling_methods
                            .into_iter()
                            .enumerate()
                            .map(|(ix, (label, val))| {
                                let active = scaling_method.eq_ignore_ascii_case(val);
                                let id = ElementId::Name(format!("fg-mako-scale-{ix}").into());
                                let btn = if active {
                                    Button::new(id).primary()
                                } else {
                                    Button::new(id).outline()
                                };
                                let val_str = val.to_string();
                                btn.xsmall().rounded(CAPSULE_RADIUS).label(label).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        let v = val_str.clone();
                                        this.update_lsfg(cx, |s| s.scaling_method = v);
                                    }),
                                )
                            }),
                    ),
                )
                .when(scaling_active, |col| {
                    col.child(self.chip_row(
                        "mako-scale-factor",
                        t("settings.framegen.mako.scaling_factor"),
                        &[
                            ("1.25×".into(), 125u16),
                            ("1.50×".into(), 150),
                            ("1.75×".into(), 175),
                            ("2.00×".into(), 200),
                            ("2.50×".into(), 250),
                            ("3.00×".into(), 300),
                        ],
                        lsfg.scaling_factor,
                        |this, v, cx| this.update_lsfg(cx, |s| s.scaling_factor = v),
                        cx,
                    ))
                    .child(self.chip_row(
                        "mako-scale-sharp",
                        t("settings.framegen.mako.sharpness"),
                        &[
                            ("20%".into(), 20u8),
                            ("40%".into(), 40),
                            ("60%".into(), 60),
                            ("80%".into(), 80),
                            ("100%".into(), 100),
                        ],
                        lsfg.scaling_sharpness,
                        |this, v, cx| this.update_lsfg(cx, |s| s.scaling_sharpness = v),
                        cx,
                    ))
                }),
        );

        v_flex()
            .w_full()
            .gap_3()
            .child(fg_card)
            .child(scaling_card)
            .into_any_element()
    }

    fn render_lsfg_card(&self, lsfg: &LsfgSettings, cx: &mut Context<Self>) -> AnyElement {
        let primary = cx.theme().primary;
        group_panel(cx)
            .p_4()
            .child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(IconName::Sparkles).small().text_color(primary))
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(SharedString::new_static("lsfg-vk")),
                            ),
                    )
                    .child(self.chip_row(
                        "lsfg-mult",
                        t("settings.framegen.multiplier"),
                        &[
                            ("2×".into(), 2u8),
                            ("3×".into(), 3),
                            ("4×".into(), 4),
                            ("5×".into(), 5),
                            ("8×".into(), 8),
                        ],
                        lsfg.multiplier.clamp(2, 20),
                        |this, v, cx| this.update_lsfg(cx, |s| s.multiplier = v),
                        cx,
                    ))
                    .child(self.chip_row(
                        "lsfg-flow",
                        t("settings.framegen.flow_scale"),
                        &[
                            ("25%".into(), 25u8),
                            ("50%".into(), 50),
                            ("75%".into(), 75),
                            ("85%".into(), 85),
                            ("100%".into(), 100),
                        ],
                        lsfg.flow_scale,
                        |this, v, cx| this.update_lsfg(cx, |s| s.flow_scale = v),
                        cx,
                    ))
                    .child(self.toggle_row(
                        "fg-lsfg-perf",
                        t("settings.framegen.performance_mode"),
                        t("settings.framegen.performance_mode_help"),
                        lsfg.performance_mode,
                        |this, on, cx| this.update_lsfg(cx, |s| s.performance_mode = on),
                        cx,
                    )),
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
        let lsfg = backend(cx).settings.game(&self.id).lsfg;
        let muted_fg = cx.theme().muted_foreground;

        let has_mako = self.graphics.as_deref().is_some_and(|g| g.mako.is_some());
        let has_lsfg = self
            .graphics
            .as_deref()
            .is_some_and(|g| g.lsfg_blocker().is_none());
        let has_smooth = self
            .graphics
            .as_deref()
            .is_some_and(|g| g.smooth_motion_blocker().is_none());

        let (border, secondary_bg) = {
            let th = cx.theme();
            (th.border, th.secondary)
        };
        let method_item = |id: &'static str,
                           icon: Icon,
                           label: SharedString,
                           target: Method,
                           cx: &mut Context<Self>| {
            let active = method == target;
            let btn = if active {
                Button::new(id).primary()
            } else {
                Button::new(id).ghost()
            };
            btn.small()
                .rounded(CAPSULE_RADIUS)
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(icon.xsmall())
                        .child(label),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_method(target, cx);
                }))
        };
        let selector = h_flex()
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
                Icon::new(IconName::Close),
                t("settings.framegen.method.none"),
                Method::None,
                cx,
            ))
            .child(method_item(
                "fg-method-lsfg",
                Icon::empty().data(SVG_LSFG_DUCK),
                SharedString::new_static("LSFG-VK"),
                Method::LsfgVk,
                cx,
            ))
            .child(method_item(
                "fg-method-mako",
                Icon::empty().data(SVG_MAKO_FIN),
                SharedString::new_static("MAKO"),
                Method::Mako,
                cx,
            ))
            .child(method_item(
                "fg-method-smooth",
                Icon::empty().data(SVG_SMOOTH_MOTION),
                SharedString::new_static("NVIDIA Smooth Motion"),
                Method::SmoothMotion,
                cx,
            ));

        let availability_tags = self.graphics.as_ref().map(|_| {
            h_flex()
                .flex_wrap()
                .gap_1p5()
                .child(if has_mako {
                    Tag::primary()
                        .xsmall()
                        .child(t("settings.framegen.status.mako_ready"))
                } else {
                    Tag::secondary()
                        .xsmall()
                        .outline()
                        .child(t("settings.framegen.status.mako_missing"))
                })
                .child(if has_lsfg {
                    Tag::primary()
                        .xsmall()
                        .child(t("settings.framegen.status.lsfg_ready"))
                } else {
                    Tag::secondary()
                        .xsmall()
                        .outline()
                        .child(t("settings.framegen.status.lsfg_missing"))
                })
                .child(if has_smooth {
                    Tag::primary()
                        .xsmall()
                        .child(t("settings.framegen.status.smooth_ready"))
                } else {
                    Tag::secondary()
                        .xsmall()
                        .outline()
                        .child(t("settings.framegen.status.smooth_missing"))
                })
        });

        let top_card = group_panel(cx).p_4().child(
            v_flex()
                .w_full()
                .gap_2p5()
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w(rems(14.))
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .child(t("settings.framegen.title")),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(muted_fg)
                                        .child(t("settings.framegen.subtitle")),
                                ),
                        )
                        .child(selector),
                )
                .children(availability_tags),
        );

        let body: Option<AnyElement> = match method {
            Method::None => None,
            Method::Mako => Some(self.render_mako_cards(&lsfg, cx)),
            Method::LsfgVk => Some(self.render_lsfg_card(&lsfg, cx)),
            Method::SmoothMotion => Some(
                group_panel(cx)
                    .p_4()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(t("settings.framegen.smooth_motion.desc")),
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
            .gap_3()
            .child(top_card)
            .children(body)
            .children(steam_bar.flatten())
            .into_any_element()
    }
}
