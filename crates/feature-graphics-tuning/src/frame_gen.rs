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

#[cfg(test)]
use gpui_kit::Entity;
use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Window, div, rems,
};
use irori_core::{AfmfSettings, GameId, LAYER_LSFG_VK, LAYER_MAKO, LsfgSettings};
use irori_runtime::frame_gen_install::{
    FrameGenTool, check_frame_gen_update, install_frame_gen_layer, is_newer_frame_gen_version,
    load_tool_update_state,
};
use irori_runtime::graphics::HostGraphics;
use irori_ui::backend;
use irori_ui::components::{SectionCard, SettingRow, divided_stack};
pub use irori_ui::hooks::FrameGenDot;
use irori_ui::hooks::OptiscalerHandle;
use irori_ui::hooks::tuning::AppOptLabel;
use irori_ui::i18n::{t, t_args};
use irori_ui::perf::perf_domain::{
    FrameGenMethod, active_frame_gen_method, apply_frame_gen_method,
};
use irori_ui::settings_widgets::{SegmentedOption, capsule_choice, disclosure_row, group_panel};
use irori_ui::style::caption;
use irori_ui::surface::hairline_color;

pub use self::logos::drop_cached_logos;
#[cfg(test)]
use crate::optiscaler::OptiscalerPanel;

/// Emitted when the user clicks the cross-tab shortcut to open `OptiScaler`
/// directly on its `Frame generation` lane.
pub(crate) struct OpenOptiscalerFgRequested;

pub(super) type Method = FrameGenMethod;

pub struct FrameGenPanel {
    id: GameId,
    optiscaler_fg_display: Option<AppOptLabel>,
    graphics: Option<Arc<HostGraphics>>,
    pub(super) lsfg_update_available: Option<String>,
    pub(super) mako_update_available: Option<String>,
    pub(super) afmf_update_available: Option<String>,
    probed: bool,
    pub(super) installing: Option<FrameGenTool>,
    pub(super) advanced_open: bool,
}

impl EventEmitter<OpenOptiscalerFgRequested> for FrameGenPanel {}

pub(super) fn bento_pair(left: impl IntoElement, right: impl IntoElement) -> Div {
    h_flex()
        .w_full()
        .flex_wrap()
        .items_start()
        .gap_3p5()
        .child(div().flex_1().min_w(rems(20.5)).child(left))
        .child(div().flex_1().min_w(rems(20.5)).child(right))
}

impl FrameGenPanel {
    pub fn new(id: GameId) -> Self {
        Self {
            id,
            optiscaler_fg_display: None,
            graphics: None,
            lsfg_update_available: None,
            mako_update_available: None,
            afmf_update_available: None,
            probed: false,
            installing: None,
            advanced_open: false,
        }
    }

    pub fn with_optiscaler_handle(mut self, optiscaler: Option<OptiscalerHandle>) -> Self {
        self.optiscaler_fg_display = optiscaler.map(|o| o.active_fg_display);
        self
    }

    #[cfg(test)]
    pub(crate) fn with_optiscaler(mut self, optiscaler: Option<Entity<OptiscalerPanel>>) -> Self {
        self.optiscaler_fg_display = optiscaler.map(|o| {
            let f: AppOptLabel = std::rc::Rc::new(move |cx| o.read(cx).active_fg_display());
            f
        });
        self
    }

    pub(super) fn optiscaler_fg_conflict(&self, method: Method, cx: &App) -> Option<SharedString> {
        (method != Method::Off)
            .then(|| (self.optiscaler_fg_display.as_ref()?)(cx))
            .flatten()
    }

    pub(crate) fn sidebar_dot(&self, cx: &App) -> Option<FrameGenDot> {
        let method = self.current_method_app(cx);
        if method == Method::Off {
            return None;
        }
        if self.optiscaler_fg_conflict(method, cx).is_some()
            || self.method_ready(method) == Some(false)
        {
            Some(FrameGenDot::Warning)
        } else {
            Some(FrameGenDot::Active)
        }
    }

    pub(crate) fn sidebar_warning_tooltip(&self, cx: &App) -> SharedString {
        let method = self.current_method_app(cx);
        if let Some(output) = self.optiscaler_fg_conflict(method, cx) {
            t_args(
                "settings.framegen.optifg_conflict",
                &[("output", output.as_ref())],
            )
        } else {
            t("settings.framegen.engine.not_installed")
        }
    }

    pub(super) fn has_vendor_gpu(&self, vendor: &str) -> bool {
        self.graphics
            .as_deref()
            .is_some_and(|g| g.adapters.iter().any(|a| a.vendor_name() == vendor))
    }

    pub(super) fn has_amd_gpu(&self) -> bool {
        self.has_vendor_gpu("AMD")
    }

    pub(super) fn has_nvidia_gpu(&self) -> bool {
        self.has_vendor_gpu("NVIDIA")
    }

    pub(super) fn graphics(&self) -> Option<&HostGraphics> {
        self.graphics.as_deref()
    }

    pub(crate) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.probed {
            self.probed = true;
            self.probe_graphics(window, cx);
        }
    }

    fn probe_graphics(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let app = b.settings.app();
        let online = b.is_online();
        let job = b.spawn_blocking(move || {
            let g = HostGraphics::probe(&app);
            let lsfg_p = load_tool_update_state(FrameGenTool::LsfgVk).available_update;
            let mako_p = load_tool_update_state(FrameGenTool::Mako).available_update;
            let afmf_p = load_tool_update_state(FrameGenTool::Afmf).available_update;
            (g, lsfg_p, mako_p, afmf_p)
        });
        let task = irori_ui::run(cx, async move { Ok(job.await?) });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((g, lsfg_p, mako_p, afmf_p)) = task.await else {
                return;
            };
            let lsfg_managed = g.lsfg.as_ref().is_some_and(|l| l.current && l.managed);
            let mako_managed = g.mako.is_some() && g.mako_managed;
            let afmf_managed = g.afmf && g.afmf_managed;

            let lsfg_avail = g
                .lsfg
                .as_ref()
                .filter(|l| l.current && l.managed)
                .and_then(|l| {
                    lsfg_p.filter(|ver| is_newer_frame_gen_version(l.version.as_deref(), ver))
                });
            let mako_avail = mako_managed
                .then_some(mako_p)
                .flatten()
                .filter(|ver| is_newer_frame_gen_version(g.mako_version.as_deref(), ver));
            let afmf_avail = afmf_managed
                .then_some(afmf_p)
                .flatten()
                .filter(|ver| is_newer_frame_gen_version(g.afmf_version.as_deref(), ver));

            this.update_in(cx, |this, _, cx| {
                this.graphics = Some(Arc::new(g));
                this.lsfg_update_available = lsfg_avail;
                this.mako_update_available = mako_avail;
                this.afmf_update_available = afmf_avail;
                cx.notify();
            })
            .ok();

            if !online {
                return;
            }
            let managed_tools: Vec<FrameGenTool> = [
                (lsfg_managed, FrameGenTool::LsfgVk),
                (mako_managed, FrameGenTool::Mako),
                (afmf_managed, FrameGenTool::Afmf),
            ]
            .into_iter()
            .filter_map(|(ok, tool)| ok.then_some(tool))
            .collect();
            for tool in managed_tools {
                let check_task = cx
                    .update(|_, cx| {
                        irori_ui::run(cx, async move {
                            check_frame_gen_update(
                                tool,
                                irori_core::github_releases::CheckKind::Automatic,
                            )
                            .await
                        })
                    })
                    .ok();
                if let Some(check_task) = check_task
                    && let Ok(update) = check_task.await
                {
                    let ver = update.map(|u| u.latest);
                    this.update_in(cx, |this, _, cx| {
                        match tool {
                            FrameGenTool::LsfgVk => this.lsfg_update_available = ver,
                            FrameGenTool::Mako => this.mako_update_available = ver,
                            FrameGenTool::Afmf => this.afmf_update_available = ver,
                        }
                        cx.notify();
                    })
                    .ok();
                }
            }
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
        active_frame_gen_method(&g.lsfg, &g.afmf, g.smooth_motion)
    }

    pub(super) fn set_method(&mut self, method: Method, cx: &mut Context<Self>) {
        let b = backend(cx);
        let current = b.settings.game(&self.id);
        let (mut lsfg, mut afmf, mut smooth) = (current.lsfg, current.afmf, false);
        apply_frame_gen_method(&mut lsfg, &mut afmf, Some(&mut smooth), method);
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
            Method::Off => {}
            Method::LsfgVk | Method::Mako => {
                let layer = if method == Method::Mako {
                    LAYER_MAKO
                } else {
                    LAYER_LSFG_VK
                };
                let lsfg = LsfgSettings {
                    enabled: true,
                    layer: layer.into(),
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
        backend(cx).settings.set_game_value(
            &self.id,
            "iroriSmoothMotionGraphicsQueue",
            on.then_some(serde_json::Value::Bool(true)),
        );
        cx.notify();
    }

    pub(super) fn section_card(
        &self,
        title: Option<SharedString>,
        rows: Vec<AnyElement>,
    ) -> AnyElement {
        SectionCard::new()
            .first(true)
            .opt_title(title)
            .rows(rows)
            .into_any_element()
    }

    /// Borderless column with caption and hairline-separated rows for use
    /// inside `advanced_disclosure` (avoids nested card-in-card frames).
    pub(super) fn section_column(
        &self,
        title: SharedString,
        rows: Vec<AnyElement>,
        cx: &App,
    ) -> Div {
        v_flex()
            .w_full()
            .min_w_0()
            .child(div().px_4().pt_3().pb_1().child(caption(title, cx)))
            .child(divided_stack(rows, cx))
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
        let options: Vec<SegmentedOption> = items
            .iter()
            .enumerate()
            .map(|(ix, (text, val))| {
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
            })
            .collect();
        let mut row = SettingRow::new(label, capsule_choice(options, false, cx)).stacked(true);
        if let Some(tip) = tooltip {
            row = row.tooltip(SharedString::new_static(id_prefix), tip);
        }
        row.into_any_element()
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
        let sw = Switch::new(id)
            .checked(checked)
            .on_change(cx.listener(move |this, on: &bool, _, cx| on_change(this, *on, cx)))
            .into_any_element();
        SettingRow::new(label, sw)
            .tooltip(SharedString::new_static(id), help)
            .into_any_element()
    }

    pub(super) fn advanced_disclosure_rows(
        &self,
        id: &'static str,
        active_overrides: usize,
        rows: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut card = SectionCard::new().row(self.advanced_header_row(id, active_overrides, cx));
        if self.advanced_open {
            card = card.rows(rows);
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
        let border = hairline_color(cx);
        let bg = cx.theme().background;
        group_panel(cx)
            .overflow_hidden()
            .child(self.advanced_header_row(id, active_overrides, cx))
            .when(self.advanced_open, |card| {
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

    fn advanced_header_row(
        &self,
        id: &'static str,
        active_overrides: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let summary = (active_overrides > 0).then(|| {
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
        });
        disclosure_row(
            id,
            Some(IconName::SlidersHorizontal),
            t("settings.section.advanced"),
            summary,
            self.advanced_open,
            cx,
            cx.listener(|this, _, _, cx| {
                this.advanced_open = !this.advanced_open;
                cx.notify();
            }),
        )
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
        let method = self.current_method_app(cx);
        let game = backend(cx).settings.game(&self.id);
        let max_w = if matches!(method, Method::LsfgVk | Method::Mako | Method::Afmf) {
            rems(72.)
        } else {
            rems(52.)
        };
        let hard_blocked = self.is_hardware_blocked(method);

        let body: Option<AnyElement> = match method {
            Method::Off => None,
            Method::LsfgVk => Some(self.render_lsfg_card(&game.lsfg, cx)),
            Method::Mako => Some(self.render_mako_cards(&game.lsfg, cx)),
            Method::Afmf => Some(self.render_afmf_cards(&game.afmf, cx)),
            Method::SmoothMotion => {
                Some(self.render_smooth_motion_card(game.smooth_motion_graphics_queue, cx))
            }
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
            .child(self.render_summary_card(
                method,
                &game.lsfg,
                &game.afmf,
                game.smooth_motion_graphics_queue,
                cx,
            ))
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
