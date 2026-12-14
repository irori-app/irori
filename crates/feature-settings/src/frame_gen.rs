//! Per-game Linux Frame Generation studio (`Off | LSFG-VK | MAKO | AFMF |
//! Smooth Motion`) with a constrained Hero + Bento layout, contextual readiness
//! and 1-click installer footer, upstream v2 controls, and unified Steam Launch
//! Options bar.

mod afmf_card;
mod cadence;
mod hero;
mod logos;
mod lsfg_card;
mod mako_card;

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Window, div, rems,
};
use irori_core::{AfmfSettings, FrameGenLayer, GameId, LAYER_LSFG_VK, LAYER_MAKO, LsfgSettings};
use irori_reshade::FgOutput;
use irori_runtime::frame_gen_install::{FrameGenTool, install_frame_gen_layer};
use irori_runtime::graphics::HostGraphics;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::caption;
use irori_ui::surface::hairline_color;

pub(crate) use self::logos::drop_cached_logos;
use crate::optiscaler::OptiscalerPanel;
use crate::widgets::{
    SegmentedOption, capsule_choice, disclosure_row, group_panel, label_with_tooltip,
};

/// Emitted when the user clicks the cross-tab shortcut to open `OptiScaler`
/// directly on its `Frame generation` lane.
pub(crate) struct OpenOptiscalerFgRequested;

/// Status dot shown on the `Frame gen` sidebar item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameGenDot {
    Active,
    Warning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Method {
    None,
    LsfgVk,
    Mako,
    Afmf,
    SmoothMotion,
}

pub struct FrameGenPanel {
    id: GameId,
    optiscaler: Option<Entity<OptiscalerPanel>>,
    graphics: Option<Arc<HostGraphics>>,
    probed: bool,
    pub(super) installing: Option<FrameGenTool>,
    pub(super) advanced_open: bool,
}

impl EventEmitter<OpenOptiscalerFgRequested> for FrameGenPanel {}

impl FrameGenPanel {
    pub fn new(id: GameId) -> Self {
        Self {
            id,
            optiscaler: None,
            graphics: None,
            probed: false,
            installing: None,
            advanced_open: false,
        }
    }

    pub(crate) fn with_optiscaler(mut self, optiscaler: Option<Entity<OptiscalerPanel>>) -> Self {
        self.optiscaler = optiscaler;
        self
    }

    pub(super) fn optiscaler_fg_conflict(&self, method: Method, cx: &App) -> Option<FgOutput> {
        if method == Method::None {
            return None;
        }
        self.optiscaler.as_ref()?.read(cx).active_fg_output()
    }

    pub(crate) fn sidebar_dot(&self, cx: &App) -> Option<FrameGenDot> {
        let method = self.current_method_app(cx);
        if method == Method::None {
            return None;
        }
        if self.optiscaler_fg_conflict(method, cx).is_some() {
            return Some(FrameGenDot::Warning);
        }
        match self.method_ready(method) {
            Some(false) => Some(FrameGenDot::Warning),
            _ => Some(FrameGenDot::Active),
        }
    }

    pub(super) fn has_amd_gpu(&self) -> bool {
        self.graphics
            .as_deref()
            .is_some_and(|g| g.adapters.iter().any(|a| a.vendor_name() == "AMD"))
    }

    pub(super) fn has_nvidia_gpu(&self) -> bool {
        self.graphics
            .as_deref()
            .is_some_and(|g| g.adapters.iter().any(|a| a.vendor_name() == "NVIDIA"))
    }

    pub(super) fn graphics(&self) -> Option<&HostGraphics> {
        self.graphics.as_deref()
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

    pub(super) fn install_tool(
        &mut self,
        tool: FrameGenTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    pub(super) fn current_method_app(&self, cx: &App) -> Method {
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

    pub(super) fn set_method(&mut self, method: Method, cx: &mut Context<Self>) {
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
        self.advanced_open = false;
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

    pub(super) fn reset_current_method(&mut self, method: Method, cx: &mut Context<Self>) {
        let b = backend(cx);
        match method {
            Method::None => {}
            Method::LsfgVk => {
                let lsfg = LsfgSettings {
                    enabled: true,
                    layer: LAYER_LSFG_VK.into(),
                    ..Default::default()
                };
                b.settings
                    .set_game_value(&self.id, "iroriLsfg", serde_json::to_value(&lsfg).ok());
            }
            Method::Mako => {
                let lsfg = LsfgSettings {
                    enabled: true,
                    layer: LAYER_MAKO.into(),
                    ..Default::default()
                };
                b.settings
                    .set_game_value(&self.id, "iroriLsfg", serde_json::to_value(&lsfg).ok());
            }
            Method::Afmf => {
                let afmf = AfmfSettings {
                    enabled: true,
                    ..Default::default()
                };
                b.settings
                    .set_game_value(&self.id, "iroriAfmf", serde_json::to_value(&afmf).ok());
            }
            Method::SmoothMotion => {
                b.settings
                    .set_game_value(&self.id, "iroriSmoothMotionGraphicsQueue", None);
            }
        }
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

    pub(super) fn update_smooth_graphics_queue(&mut self, on: bool, cx: &mut Context<Self>) {
        let val = if on {
            Some(serde_json::Value::Bool(true))
        } else {
            None
        };
        backend(cx)
            .settings
            .set_game_value(&self.id, "iroriSmoothMotionGraphicsQueue", val);
        cx.notify();
    }

    pub(super) fn section_card(
        &self,
        title: Option<SharedString>,
        rows: Vec<AnyElement>,
        cx: &App,
    ) -> Div {
        let border = hairline_color(cx);
        let mut card = group_panel(cx).overflow_hidden();
        for (ix, row) in rows.into_iter().enumerate() {
            card = card.child(
                div()
                    .w_full()
                    .when(ix > 0, |d| d.border_t_1().border_color(border))
                    .child(row),
            );
        }
        v_flex()
            .w_full()
            .min_w_0()
            .gap_1p5()
            .when_some(title, |col, label| {
                col.child(div().px_1().child(caption(label, cx)))
            })
            .child(card)
    }

    /// Borderless column with caption and hairline-separated rows for use
    /// inside `advanced_disclosure` (avoids nested card-in-card frames).
    pub(super) fn section_column(
        &self,
        title: SharedString,
        rows: Vec<AnyElement>,
        cx: &App,
    ) -> Div {
        let border = hairline_color(cx);
        let mut col = v_flex()
            .w_full()
            .min_w_0()
            .child(div().px_4().pt_3().pb_1().child(caption(title, cx)));
        for (ix, row) in rows.into_iter().enumerate() {
            col = col.child(
                div()
                    .w_full()
                    .when(ix > 0, |d| d.border_t_1().border_color(border))
                    .child(row),
            );
        }
        col
    }

    pub(super) fn chip_row<T: Copy + PartialEq + 'static>(
        id_prefix: &'static str,
        label: SharedString,
        tooltip: Option<SharedString>,
        items: &[(SharedString, T)],
        current: T,
        on_pick: impl Fn(&mut Self, T, &mut Context<Self>) + Copy + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted_fg = cx.theme().muted_foreground;
        let options = items.iter().enumerate().map(|(ix, (text, val))| {
            let v = *val;
            let id = format!("fg-{id_prefix}-{ix}");
            SegmentedOption {
                id: ElementId::Name(id.clone().into()),
                debug_id: id,
                label: text.clone(),
                tooltip: None,
                selected: current == v,
                on_click: Box::new(cx.listener(move |this, _, _, cx| on_pick(this, v, cx))),
            }
        });
        let tip = tooltip.map(|tip| (SharedString::new_static(id_prefix), tip));
        v_flex()
            .w_full()
            .px_4()
            .py_3()
            .items_start()
            .gap_2()
            .when(!label.is_empty(), |col| {
                col.child(label_with_tooltip(label, tip, muted_fg))
            })
            .child(capsule_choice(options, false, cx))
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
            .px_4()
            .py_3()
            .items_center()
            .justify_between()
            .gap_3()
            .child(div().flex_1().min_w_0().child(label_with_tooltip(
                label,
                Some((SharedString::new_static(id), help)),
                muted_fg,
            )))
            .child(
                Switch::new(id)
                    .checked(checked)
                    .on_change(cx.listener(move |this, on: &bool, _, cx| on_change(this, *on, cx))),
            )
            .into_any_element()
    }

    pub(super) fn advanced_disclosure_rows(
        &self,
        id: &'static str,
        active_overrides: usize,
        rows: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let expanded = self.advanced_open;
        let border = hairline_color(cx);
        let summary = Self::advanced_summary(active_overrides);
        let mut card = group_panel(cx).overflow_hidden().child(disclosure_row(
            id,
            Some(IconName::SlidersHorizontal),
            t("settings.section.advanced"),
            summary,
            expanded,
            cx,
            cx.listener(|this, _, _, cx| {
                this.advanced_open = !this.advanced_open;
                cx.notify();
            }),
        ));
        if expanded {
            for row in rows {
                card = card.child(div().w_full().border_t_1().border_color(border).child(row));
            }
        }
        card.into_any_element()
    }

    pub(super) fn advanced_disclosure(
        &self,
        id: &'static str,
        active_overrides: usize,
        content: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let expanded = self.advanced_open;
        let border = hairline_color(cx);
        let bg = cx.theme().background;
        let summary = Self::advanced_summary(active_overrides);
        group_panel(cx)
            .overflow_hidden()
            .child(disclosure_row(
                id,
                Some(IconName::SlidersHorizontal),
                t("settings.section.advanced"),
                summary,
                expanded,
                cx,
                cx.listener(|this, _, _, cx| {
                    this.advanced_open = !this.advanced_open;
                    cx.notify();
                }),
            ))
            .when(expanded, |card| {
                card.child(
                    div()
                        .w_full()
                        .py_1()
                        .bg(bg.opacity(0.25))
                        .border_t_1()
                        .border_color(border)
                        .child(content),
                )
            })
            .into_any_element()
    }

    fn advanced_summary(active_overrides: usize) -> Option<SharedString> {
        (active_overrides > 0).then(|| {
            let count = active_overrides.to_string();
            if active_overrides == 1 {
                t_args(
                    "settings.framegen.advanced_active_one",
                    &[("count", count.as_str())],
                )
            } else {
                t_args(
                    "settings.framegen.advanced_active_other",
                    &[("count", count.as_str())],
                )
            }
        })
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
        let smooth_queue = game.smooth_motion_graphics_queue;

        let is_bento = matches!(method, Method::Mako | Method::Afmf);
        let max_w = if is_bento { rems(72.) } else { rems(52.) };
        let hard_blocked = self.is_hardware_blocked(method);

        let body: Option<AnyElement> = match method {
            Method::None => None,
            Method::LsfgVk => Some(self.render_lsfg_card(&lsfg, cx)),
            Method::Mako => Some(self.render_mako_cards(&lsfg, cx)),
            Method::Afmf => Some(self.render_afmf_cards(&afmf, cx)),
            Method::SmoothMotion => Some(self.render_smooth_motion_card(smooth_queue, cx)),
        };

        v_flex()
            .id("frame-gen-panel")
            .w_full()
            .max_w(max_w)
            .min_w_0()
            .gap_4()
            .child(self.render_engine_tiles(method, cx))
            .children(self.render_optifg_conflict_banner(method, cx))
            .children(self.render_blocker_banner(method, cx))
            .child(self.render_summary_card(method, &lsfg, &afmf, smooth_queue, cx))
            .when_some(body, |col, content| {
                col.child(
                    div()
                        .w_full()
                        .when(hard_blocked, |d| d.opacity(0.45))
                        .child(content),
                )
            })
            .into_any_element()
    }
}
