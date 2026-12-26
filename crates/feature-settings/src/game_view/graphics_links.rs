//! Contextual shortcuts into the same pages used by search and the sidebar.
use super::{GameSection, GameSettingsView};
use crate::widgets::{disclosure_row, group_panel};
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{Context, Div, ParentElement as _, SharedString, Styled as _};
use gpui_kit::{InteractiveElement as _, assets::IconName};
use gpui_kit::{div, rems};
use irori_ui::{
    backend, components::CapsuleBtn, i18n::t, perf::perf_domain::active_frame_gen_method,
};

impl GameSettingsView {
    pub(super) fn upscaling_overview(&self, cx: &Context<Self>) -> Div {
        use GameSection::{DisplayPerformance, FrameGen, OptiScaler};
        let sections = self.sections(cx);
        let form = self.form.read(cx);
        let mut side = v_flex().flex_1().min_w(rems(21.)).gap_3();
        let card = |id, section: GameSection, tab, label, help| {
            let mut button = CapsuleBtn::outline(id, label);
            button.icon = Some(section.icon());
            button.debug_id = Some(id.into());
            button.on_click = Some(Box::new(cx.listener(move |this, _, w, cx| {
                this.open_with_subtab(section, tab, w, cx);
            })));
            group_panel(cx)
                .rounded_xl()
                .p_4()
                .gap_3()
                .child(h_flex().w_full().items_center().flex_wrap().child(button))
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(t(help)),
                )
        };
        if sections.contains(&OptiScaler) {
            side = side.child(card(
                "overview-opti",
                OptiScaler,
                None,
                if form
                    .optiscaler_panel()
                    .is_some_and(|panel| (panel.is_installed_and_enabled)(cx))
                {
                    format!("OptiScaler · {}", t("settings.common.on")).into()
                } else {
                    t("settings.framegen.open_optiscaler")
                },
                "settings.optiscaler.summary",
            ));
        }
        let gamescope = self
            .display_perf_tabs(cx)
            .iter()
            .any(|tab| tab.id == "gamescope");
        if gamescope {
            side = side.child(card(
                "overview-gs",
                DisplayPerformance,
                Some("gamescope"),
                form.gamescope_label(),
                "settings.field.gamescope_enable_upscaling.tip",
            ));
        }
        let guide = disclosure_row(
            "upscaling-guide-toggle",
            Some(IconName::Info),
            t("settings.graphics.scale_guide"),
            None,
            self.upscaling_guide_open,
            cx,
            cx.listener(|this, _, _, cx| {
                this.upscaling_guide_open = !this.upscaling_guide_open;
                cx.notify();
            }),
        );
        let mut panel = group_panel(cx)
            .debug_selector(|| "upscaling-guide".into())
            .rounded_xl()
            .child(guide);
        if self.upscaling_guide_open {
            for (label, help) in [
                Some((
                    t("settings.graphics.upgrade_title"),
                    "settings.graphics.upgrade_help",
                )),
                sections.contains(&OptiScaler).then(|| {
                    (
                        t("settings.group.optiscaler"),
                        "settings.optiscaler.dx12_upscaler.help",
                    )
                }),
                Some(("Wine FSR".into(), "settings.field.enable_fsr.tip")),
                gamescope.then(|| {
                    (
                        "Gamescope".into(),
                        "settings.field.gamescope_enable_upscaling.tip",
                    )
                }),
            ]
            .into_iter()
            .flatten()
            {
                panel = panel.child(
                    v_flex()
                        .w_full()
                        .gap_1()
                        .px_4()
                        .pb_3()
                        .text_sm()
                        .child(div().font_semibold().child(label))
                        .child(div().text_color(cx.theme().muted_foreground).child(t(help))),
                );
            }
        }
        side = side.child(panel);
        if sections.contains(&FrameGen) {
            side = side.child(card(
                "overview-fg",
                FrameGen,
                None,
                FrameGen.label(),
                "settings.framegen.multiplier_help",
            ));
        }
        h_flex()
            .w_full()
            .items_start()
            .flex_wrap()
            .gap_4()
            .child(div().flex_1().min_w(rems(21.)).child(self.form.clone()))
            .child(side)
    }

    pub(super) fn graphics_links(&self, cx: &Context<Self>) -> Option<Div> {
        use GameSection::{DisplayPerformance, FrameGen, OptiScaler, PerformanceHud, ShadersHdr};
        let summary = self.section == DisplayPerformance && self.display_perf_tab == "display-gpu";
        if !summary
            && !matches!(self.section, FrameGen | ShadersHdr | OptiScaler)
            && (self.section != GameSection::Upscaling || self.combined_upscaling(cx))
        {
            return None;
        }
        let sections = self.sections(cx);
        let form = self.form.read(cx);
        let tabs = self.display_perf_tabs(cx);
        let mut links = Vec::new();
        let mut add = |id, section: GameSection, tab: Option<&'static str>, label: SharedString| {
            if !sections.contains(&section) {
                return;
            }
            let mut button = CapsuleBtn::outline(id, label);
            button.icon = Some(section.icon());
            button.tooltip = Some(self.section_label(section, cx));
            button.debug_id = Some(id.into());
            button.on_click =
                Some(Box::new(cx.listener(move |this, _, w, cx| {
                    this.open_with_subtab(section, tab, w, cx)
                })));
            links.push(button);
        };
        if tabs.iter().any(|t| t.id == "gamescope") && self.section != OptiScaler {
            let label = if self.section == ShadersHdr {
                form.hdr_label("gamescope.enableHdr", "Gamescope")
            } else {
                form.gamescope_label()
            };
            add("overview-gs", DisplayPerformance, Some("gamescope"), label);
        }
        if matches!(self.section, ShadersHdr | FrameGen)
            && tabs.iter().any(|t| t.id == "display-gpu")
        {
            let label = if self.section == ShadersHdr && self.uses_wine(cx) {
                form.hdr_label("enableHDR", "Wine")
            } else {
                t("settings.game.section.display_gpu")
            };
            add(
                "overview-display",
                DisplayPerformance,
                Some("display-gpu"),
                label,
            );
        }
        if summary || self.section == FrameGen {
            let configured = form
                .optiscaler_panel()
                .is_some_and(|o| (o.is_installed_and_enabled)(cx));
            if summary && !configured && sections.contains(&GameSection::Upscaling) {
                add(
                    "overview-opti",
                    GameSection::Upscaling,
                    None,
                    GameSection::Upscaling.label(),
                );
            } else {
                add(
                    "overview-opti",
                    OptiScaler,
                    None,
                    t("settings.group.optiscaler"),
                );
            }
        }
        if summary || matches!(self.section, OptiScaler | GameSection::Upscaling) {
            let game = backend(cx).settings.game(&self.id);
            let method = active_frame_gen_method(&game.lsfg, &game.afmf, game.smooth_motion);
            let name = method
                .brand_name()
                .map(SharedString::new_static)
                .or_else(|| {
                    form.optiscaler_panel()
                        .and_then(|o| (o.active_fg_display)(cx))
                })
                .unwrap_or_else(|| FrameGen.label());
            use irori_ui::perf::perf_domain::FrameGenMethod as Method;
            let name = match method {
                Method::Mako if !game.lsfg.adaptive_mode => {
                    format!("{name} · {}×", game.lsfg.multiplier.clamp(2, 5)).into()
                }
                Method::LsfgVk => format!("{name} · {}×", game.lsfg.multiplier.clamp(2, 8)).into(),
                _ => name,
            };
            add("overview-fg", FrameGen, None, name);
        }
        if summary {
            let configured = form.hdr_configured(self.uses_wine(cx))
                || self.renodx.as_ref().is_some_and(|p| (p.is_active)(cx));
            let label = t(if configured {
                "settings.graphics.hdr_configured"
            } else {
                "settings.display.hdr_off"
            });
            add("overview-hdr", ShadersHdr, None, label);
        }
        if summary || self.section == FrameGen {
            let cap = form.selected_fps_cap().map_or_else(
                || t("settings.gamescope.fps_uncapped"),
                |fps| format!("{fps} FPS").into(),
            );
            add(
                "overview-fps",
                PerformanceHud,
                None,
                if summary {
                    cap
                } else {
                    format!("{} · {cap}", PerformanceHud.label()).into()
                },
            );
        }
        if links.is_empty() {
            return None;
        }
        let row = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .flex_wrap()
            .children(links);
        if self.section == ShadersHdr {
            return Some(form.output_card(Some(row.children(self.shader_shortcuts(cx))), cx));
        }
        Some(if summary {
            form.output_card(Some(row), cx)
        } else if self.section == FrameGen {
            self.frame_preview(row, cx)
        } else {
            row
        })
    }
    fn shader_shortcuts(&self, cx: &Context<Self>) -> Vec<Div> {
        let mut keys = vec![];
        let mut add = |name: SharedString, value: String| {
            if !value.trim().is_empty() {
                keys.push(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .text_xs()
                        .child(div().text_color(cx.theme().muted_foreground).child(name))
                        .child(div().font_semibold().child(value)),
                );
            }
        };
        if self.supports_graphics_mods(cx)
            && let Some(rs) = &self.reshade
            && (rs.is_installed)(cx)
        {
            add(
                t("settings.reshade.config.overlay_key_label"),
                (rs.overlay_key_label)(cx),
            );
            add(
                t("settings.reshade.config.effects_key_label"),
                (rs.effects_key_label)(cx),
            );
        }
        if self.supports_vkbasalt(cx)
            && self
                .vkbasalt
                .as_ref()
                .is_some_and(|vk| (vk.available)(cx) == Some(true))
        {
            let key = backend(cx).settings.game(&self.id).vkbasalt.toggle_key;
            add(
                t("settings.postfx.vkbasalt.title"),
                if key.trim().is_empty() {
                    "Home".into()
                } else {
                    key
                },
            );
        }
        keys
    }
    fn frame_preview(&self, row: Div, cx: &Context<Self>) -> Div {
        let form = self.form.read(cx);
        let game = backend(cx).settings.game(&self.id);
        use irori_ui::perf::perf_domain::FrameGenMethod as Method;
        let method = active_frame_gen_method(&game.lsfg, &game.afmf, game.smooth_motion);
        let mult = match method {
            Method::Mako if game.lsfg.adaptive_mode => {
                game.lsfg.adaptive_max_multiplier.clamp(2, 5) as u32
            }
            Method::Mako => game.lsfg.multiplier.clamp(2, 5) as u32,
            Method::LsfgVk => game.lsfg.multiplier.clamp(2, 8) as u32,
            Method::Afmf | Method::SmoothMotion => 2,
            Method::Off
                if form
                    .optiscaler_panel()
                    .and_then(|o| (o.active_fg_display)(cx))
                    .is_some() =>
            {
                return row;
            }
            Method::Off => 1,
        };
        let hz = form.display_hz();
        let adaptive = method == Method::Mako && game.lsfg.adaptive_mode;
        let cap = if adaptive && !game.lsfg.adaptive_target_refresh_rate && game.lsfg.target_fps > 0
        {
            let target = u32::from(game.lsfg.target_fps);
            Some(hz.map_or(target, |rate| rate.min(target)))
        } else {
            hz
        };
        let output = preview_rate(self.preview_fps, mult, cap);
        let th = cx.theme();
        let label = t("settings.hud.simulation");
        let title = hz.map_or_else(|| label.to_string(), |hz| format!("{label} · {hz} Hz"));
        let mut preview = h_flex().w_full().items_center().flex_wrap().gap_2();
        for (id, base) in [
            ("sim30", 30),
            ("sim45", 45),
            ("sim60", 60),
            ("sim90", 90),
            ("sim120", 120),
        ] {
            let mut btn = CapsuleBtn::outline(id, format!("{base} FPS").into());
            if self.preview_fps == base {
                btn.icon = Some(gpui_kit::assets::IconName::Check);
            }
            btn.on_click = Some(Box::new(cx.listener(move |this, _, _, cx| {
                this.preview_fps = base;
                cx.notify();
            })));
            preview = preview.child(btn);
        }
        let rate = if adaptive {
            format!(
                "{} FPS × ≤{mult} → ≤{output} FPS · {}",
                self.preview_fps,
                t("settings.framegen.cadence.adaptive")
            )
        } else {
            format!("{} FPS × {mult} → {output} FPS", self.preview_fps)
        };
        let bars = h_flex().items_center().gap_1().children((0..24).map(|n| {
            let real = rendered_frame(n, self.preview_fps, output);
            div()
                .w(rems(0.31))
                .h(rems(1.8))
                .rounded_sm()
                .bg(if real { th.blue } else { th.yellow })
        }));
        let surfaces = [th.background, th.secondary].map(|bg| bg.blend(th.blue.opacity(0.075)));
        let ink = |color| {
            irori_ui::style::legible(color, &surfaces, irori_ui::style::TEXT_CONTRAST + 0.15, cx)
        };
        let mut legend = h_flex().gap_2().text_xs().child(
            div()
                .text_color(ink(th.blue))
                .child(t("settings.framegen.cadence.real")),
        );
        if output > self.preview_fps {
            legend = legend.child(
                div()
                    .text_color(ink(th.yellow))
                    .child(t("settings.framegen.cadence.generated")),
            );
        }
        let hero = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_xs().text_color(ink(th.blue)).child(title))
                    .child(div().text_lg().font_semibold().child(rate)),
            )
            .child(v_flex().gap_1().child(bars).child(legend));
        group_panel(cx)
            .rounded_xl()
            .border_color(th.blue.opacity(0.25))
            .bg(th.blue.opacity(0.075))
            .p_4()
            .gap_3()
            .child(hero)
            .child(preview)
            .child(row)
    }
}

fn rendered_frame(index: u32, base: u32, output: u32) -> bool {
    output <= base || (index * base) % output < base
}

#[test]
fn preview_bars_respect_capped_output() {
    for (base, output, count) in [(60, 120, 12), (60, 90, 16), (90, 60, 24), (60, 60, 24)] {
        assert_eq!(
            (0..24).filter(|&n| rendered_frame(n, base, output)).count(),
            count
        );
    }
}

fn preview_rate(base: u32, mult: u32, hz: Option<u32>) -> u32 {
    (base * mult).min(hz.unwrap_or(u32::MAX))
}

#[test]
fn simulation_tracks_the_monitor_without_writing_a_cap() {
    assert_eq!(preview_rate(60, 2, Some(180)), 120);
    assert_eq!(preview_rate(60, 2, Some(75)), 75);
    assert_eq!(preview_rate(45, 3, None), 135);
}
