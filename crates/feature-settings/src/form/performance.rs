//! Shared display overview. Keep all controls bound to the original registry,
//! including conditional and legacy settings, and route edits to their owners.
#[cfg(all(test, target_os = "linux"))]
mod tests;

use super::{
    FormTarget, JumpToField, SettingsForm,
    render::{GroupLayout, viewport_rem},
    wave_card,
};
use crate::{
    displays::{hdr_badge, mode_compact, vrr_badge},
    registry::{self, FieldSpec},
    widgets::{group_panel, semantic_pill_tag},
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, Div, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    Window, div, rems,
};
use irori_services::displays::Display;
use irori_ui::{components::CapsuleBtn, i18n::t};

impl SettingsForm {
    pub(super) fn shader_cache_control(
        &self,
        spec: &'static FieldSpec,
        disabled: bool,
        row: &mut crate::widgets::RowState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use gpui_kit::InteractiveElement as _;
        use gpui_kit::component::{
            Disableable as _, Sizable as _,
            button::Button,
            menu::{DropdownMenu as _, PopupMenuItem},
        };
        use irori_core::settings::DEFAULT_SHADER_CACHE_GIB;
        let path = spec.path;
        let current = self
            .value(path)
            .and_then(|v| v.as_u64())
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(DEFAULT_SHADER_CACHE_GIB);
        // 0 omits both driver overrides. The driver may still impose its own limit.
        let sizes = [
            (Some(0), t("settings.graphics.cache_driver")),
            (Some(1), SharedString::new_static("1 GB")),
            (Some(5), SharedString::new_static("5 GB")),
            (
                Some(DEFAULT_SHADER_CACHE_GIB),
                format!("{DEFAULT_SHADER_CACHE_GIB} GB").into(),
            ),
            (None, t("settings.hud.mode.custom")),
        ];
        let custom = self.pref_open.contains(path)
            || !sizes.iter().any(|(value, _)| *value == Some(current));
        let selection = (!custom).then_some(current);
        let selected = sizes
            .iter()
            .find(|(value, _)| *value == selection)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| t("settings.hud.mode.custom"));
        let form = cx.entity().downgrade();
        let menu = Button::new("shader-cache-sizes")
            .debug_selector(|| "shader-cache-sizes".into())
            .outline()
            .small()
            .rounded(crate::widgets::CAPSULE_RADIUS)
            .dropdown_caret(true)
            .disabled(disabled)
            .accessibility_label(spec.label_text())
            .label(selected)
            .dropdown_menu(move |mut menu, _, _| {
                for (size, label) in &sizes {
                    let form = form.clone();
                    let size = *size;
                    menu = menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(selection == size)
                            .on_click(move |_, window, cx| {
                                if let Some(view) = form.upgrade() {
                                    view.update(cx, |this, cx| {
                                        if let Some(size) = size {
                                            this.pref_open.remove(path);
                                            this.errors.remove(path);
                                            this.write(path, size.into(), window, cx);
                                        } else {
                                            this.pref_open.insert(path);
                                            cx.notify();
                                        }
                                    });
                                }
                            }),
                    );
                }
                menu
            });
        if !custom {
            return menu.into_any_element();
        }
        row.stacked = true;
        let input = self.render_control(spec, disabled, false, Some(row), window, cx);
        h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(menu)
            .child(
                h_flex()
                    .id("shader-cache-custom")
                    .debug_selector(|| "shader-cache-custom".into())
                    .items_center()
                    .gap_1()
                    .child(input)
                    .child("GB"),
            )
            .into_any_element()
    }

    pub(crate) fn selected_display(&self) -> Option<&Display> {
        if self.fps_gamescope_on() {
            return self.target_display(&self.string_value("gamescope.preferOutput"));
        }
        self.displays.as_deref()?.main()
    }

    pub(crate) fn output_summary(&self) -> Option<SharedString> {
        let display = self.selected_display()?;
        let mut parts = vec![display.label()];
        if let Some(mode) = display.current {
            parts.push(mode_compact(&mode).to_string());
        }
        for (label, _) in [hdr_badge(display), vrr_badge(display)]
            .into_iter()
            .flatten()
        {
            parts.push(label.to_string());
        }
        Some(parts.join(" · ").into())
    }

    pub(in crate::form) fn studio_link(
        &self,
        id: &'static str,
        path: &'static str,
        label: SharedString,
        cx: &Context<Self>,
    ) -> Option<CapsuleBtn> {
        let spec = registry::find(path)?;
        let mut btn = CapsuleBtn::outline(id, label);
        btn.icon = Some(match path {
            "gamescope.iroriEnabled" => IconName::Layers,
            "panel.performance-hud" => IconName::Gauge,
            _ => IconName::ChevronRight,
        });
        if path == "panel.performance-hud" {
            btn.tooltip = Some(t("settings.page.performance_hud"));
        }
        btn.on_click = Some(Box::new(
            cx.listener(move |_, _, _, cx| cx.emit(JumpToField(spec))),
        ));
        Some(btn)
    }

    fn issue(
        &self,
        text: SharedString,
        fixes: &[(&'static str, &'static str, bool)],
        cx: &Context<Self>,
    ) -> Div {
        let mut line = h_flex()
            .w_full()
            .flex_wrap()
            .gap_2()
            .items_center()
            .p_3()
            .rounded_lg()
            .bg(cx.theme().warning.opacity(0.09))
            .child(
                div()
                    .flex_1()
                    .min_w(rems(10.))
                    .text_color(cx.theme().warning)
                    .child(text),
            );
        for &(key, path, value) in fixes {
            let mut button = CapsuleBtn::outline(path, t(key));
            button.debug_id = Some(format!("resolve-{path}").into());
            button.on_click = Some(Box::new(cx.listener(move |this, _, window, cx| {
                this.write(path, value.into(), window, cx)
            })));
            line = line.child(button);
        }
        line
    }

    pub(super) fn output_warnings(&self, cx: &Context<Self>) -> Vec<Div> {
        let mut warnings = Vec::new();
        if self.bool_value("enableHDR") && !self.bool_value("enableWineWayland") {
            warnings.push(self.issue(
                t("settings.graphics.hdr_paused"),
                &[(
                    "settings.graphics.enable_wayland",
                    "enableWineWayland",
                    true,
                )],
                cx,
            ));
        }
        let gs = self.fps_gamescope_on();
        if gs && self.bool_value("gamescope.enableUpscaling") && self.bool_value("enableFSR") {
            warnings.push(self.issue(
                t("settings.graphics.double_scale"),
                &[
                    ("settings.graphics.keep_gamescope", "enableFSR", false),
                    (
                        "settings.graphics.keep_wine",
                        "gamescope.enableUpscaling",
                        false,
                    ),
                ],
                cx,
            ));
        }
        if let Some(out) = self.selected_display() {
            if gs
                && out.vrr_capable == Some(false)
                && self.bool_value("gamescope.enableAdaptiveSync")
            {
                warnings.push(
                    self.issue(
                        format!(
                            "{} · {}",
                            out.label(),
                            t("settings.display.vrr_unsupported")
                        )
                        .into(),
                        &[(
                            "settings.graphics.disable_vrr",
                            "gamescope.enableAdaptiveSync",
                            false,
                        )],
                        cx,
                    ),
                );
            }
            if out.hdr_capable == Some(false)
                && (self.bool_value("enableHDR") || gs && self.bool_value("gamescope.enableHdr"))
            {
                warnings.push(
                    self.issue(
                        format!(
                            "{} · {}",
                            out.label(),
                            t("settings.display.hdr_unsupported")
                        )
                        .into(),
                        &[],
                        cx,
                    ),
                );
            }
        }
        warnings
    }

    pub(crate) fn gamescope_label(&self) -> SharedString {
        let mut detail = t(if self.fps_gamescope_on() {
            "settings.common.on"
        } else {
            "settings.gamescope.off"
        })
        .to_string();
        if self.fps_gamescope_on() && self.bool_value("gamescope.enableUpscaling") {
            detail = super::gamescope::upscale_short_label(
                &self.string_value("gamescope.upscaleMethod"),
            )
            .to_owned();
            if let (Some(input), Some(output)) = (
                super::gamescope::parse_dim(&self.string_value("gamescope.gameHeight")),
                super::gamescope::parse_dim(&self.string_value("gamescope.upscaleHeight")),
            ) {
                detail = format!("{input}p → {output}p · {detail}");
            }
        }
        format!("Gamescope · {detail}").into()
    }

    pub(crate) fn output_card(&self, links: Option<Div>, cx: &App) -> Div {
        use irori_ui::displays::CapabilityTone;
        let mut card = group_panel(cx)
            .p_4()
            .gap_3()
            .bg(cx.theme().primary.opacity(0.06));
        let gpu = self.string_value("iroriGpu");
        let cards = self
            .graphics
            .as_ref()
            .map(|g| g.adapters.as_slice())
            .unwrap_or_default();
        let selected = cards
            .iter()
            .find(|c| c.slot == gpu)
            .map(|c| c.name())
            .unwrap_or_else(|| {
                if !gpu.is_empty() {
                    gpu
                } else if let [only] = cards {
                    only.name()
                } else {
                    t("settings.gpu.system_choice").to_string()
                }
            });
        let th = cx.theme();
        let mut top = h_flex().w_full().flex_wrap().items_center().gap_4();
        let display = self.selected_display();
        let stat = |label: SharedString, value: SharedString| {
            v_flex()
                .flex_1()
                .min_w(rems(11.))
                .gap_1()
                .child(div().text_xs().text_color(th.muted_foreground).child(label))
                .child(div().text_base().font_semibold().child(value))
        };
        if let Some(out) = display {
            let monitor = v_flex()
                .items_center()
                .gap_0p5()
                .child(
                    h_flex()
                        .w(rems(5.))
                        .h(rems(3.))
                        .rounded_md()
                        .items_center()
                        .justify_center()
                        .bg(th.blue.opacity(0.18))
                        .border_2()
                        .border_color(th.blue.opacity(0.65))
                        .child(div().text_xs().truncate().child(out.connector.clone())),
                )
                .child(
                    div()
                        .w(rems(2.))
                        .h(rems(0.2))
                        .rounded_full()
                        .bg(th.blue.opacity(0.65)),
                );
            let mode = out.current.as_ref().map(mode_compact);
            let (name, value) = match mode {
                Some(mode) => (
                    format!("{} · {}", t("settings.display.label"), out.label()).into(),
                    mode,
                ),
                None => (t("settings.display.label"), out.label().into()),
            };
            top = top.child(monitor).child(stat(name, value));
        }
        if !cards.is_empty() || !selected.is_empty() {
            top = top.child(stat(t("settings.graphics.selected_gpu"), selected.into()));
        }
        if let Some(out) = display {
            let badges =
                [vrr_badge(out), hdr_badge(out)]
                    .into_iter()
                    .flatten()
                    .map(|(text, tone)| {
                        let color = match tone {
                            CapabilityTone::Active | CapabilityTone::Capable => th.green,
                            CapabilityTone::Muted => th.muted_foreground,
                        };
                        semantic_pill_tag(text, color, cx)
                    });
            top = top.child(h_flex().flex_wrap().gap_2().children(badges));
        }
        if display.is_some() || !cards.is_empty() {
            card = card
                .rounded_xl()
                .border_color(th.blue.opacity(0.25))
                .bg(th.blue.opacity(0.075))
                .child(
                    top.pb_3()
                        .border_b_1()
                        .border_color(irori_ui::surface::hairline_color(cx)),
                );
        }
        let Some(links) = links else {
            return card;
        };
        let title = if matches!(self.target, FormTarget::Game(_)) {
            t("settings.graphics.configured")
        } else {
            t("settings.graphics.defaults")
        };
        card.child(
            h_flex()
                .w_full()
                .items_center()
                .gap_3()
                .child(div().text_xs().text_color(th.muted_foreground).child(title))
                .child(links.flex_1().min_w_0()),
        )
    }

    pub(crate) fn hdr_configured(&self, wine: bool) -> bool {
        (wine && self.bool_value("enableWineWayland") && self.bool_value("enableHDR"))
            || (self.fps_gamescope_on() && self.bool_value("gamescope.enableHdr"))
    }

    pub(crate) fn hdr_label(&self, path: &'static str, name: &'static str) -> SharedString {
        let enabled = self.bool_value(path)
            && if path == "enableHDR" {
                self.bool_value("enableWineWayland")
            } else {
                self.fps_gamescope_on()
            };
        let state = t(if enabled {
            "settings.display.hdr_on"
        } else {
            "settings.display.hdr_off"
        });
        format!("{name} · {state}").into()
    }

    pub(super) fn performance_page(
        &self,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if self.subtab == Some("gamescope") {
            return self.render_gamescope_studio(window, cx);
        }
        let mut body = v_flex().w_full().gap_3().children(self.output_warnings(cx));
        let game = matches!(self.target, FormTarget::Game(_));
        let narrow = viewport_rem(window) < if game { 72. } else { 68. };
        let mut links = Vec::new();
        if !game && cfg!(target_os = "linux") && !irori_runtime::locations::is_gamescope_session() {
            links.extend(self.studio_link(
                "perf-open-gs",
                "gamescope.iroriEnabled",
                self.gamescope_label(),
                cx,
            ));
        }
        if !game
            && cfg!(target_os = "linux")
            && fields
                .iter()
                .any(|f| f.group == "settings.group.frame_rate")
        {
            let label = self.selected_fps_cap().map_or_else(
                || t("settings.gamescope.fps_uncapped"),
                |fps| format!("{fps} FPS").into(),
            );
            links.extend(self.studio_link("open-fps-studio", "panel.performance-hud", label, cx));
        }
        if !game && (!links.is_empty() || self.output_summary().is_some()) {
            let row = (!links.is_empty()).then(|| {
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .children(links)
            });
            body = body.child(self.output_card(row, cx));
        }
        let mut left = v_flex().flex_1().min_w_0().gap_3();
        let mut right = v_flex().flex_1().min_w_0().gap_3();
        let mut groups: Vec<Vec<&FieldSpec>> = Vec::new();
        for &field in fields {
            if let Some(group) = groups
                .iter_mut()
                .find(|g| g.first().is_some_and(|f| f.group == field.group))
            {
                group.push(field)
            } else {
                groups.push(vec![field]);
            }
        }
        // Keep GPU options before System even for targets that surface GameMode first.
        for group in &mut groups {
            group.sort_by_key(|f| match f.path {
                "iroriGpu" | "useGameMode" => 0,
                "iroriNvidiaReflex" => 2,
                _ => 1,
            });
        }
        groups.sort_by_key(|g| g[0].group == "settings.group.system");
        let overview = game && self.subtab == Some("upscalers");
        if overview {
            groups.sort_by_key(|g| g[0].group != "settings.group.upscalers");
        }
        let mut has_left = false;
        let mut has_right = false;
        for group in groups {
            let Some(first) = group.first() else { continue };
            let icon = match first.group {
                "settings.group.frame_rate" if cfg!(target_os = "linux") => continue,
                "settings.group.graphics_card" => Some(IconName::Cpu),
                "settings.group.system" => Some(IconName::Gauge),
                "settings.group.display" => Some(IconName::Monitor),
                "settings.group.upscalers" if overview => Some(IconName::Scaling),
                _ => None,
            };
            let card = if let Some(icon) = icon {
                let mut rows = Vec::new();
                for spec in &group {
                    // Use Compatibility's existing NVAPI field. Hiding Reflex while
                    // NVAPI is off preserves the user's value when enabled again.
                    if game
                        && spec.path == "iroriNvidiaReflex"
                        && !self.native
                        && !self.bool_value("iroriNoWine")
                        && self
                            .graphics
                            .as_ref()
                            .is_some_and(|g| g.has_nvidia_driver())
                        && let Some(nvapi) = self
                            .fields
                            .iter()
                            .copied()
                            .find(|f| f.path == "autoInstallDxvkNvapi")
                    {
                        rows.push(self.render_field(nvapi, true, window, cx));
                        if !self.bool_value(nvapi.path) && self.highlighted_field != Some(spec.path)
                        {
                            continue;
                        }
                    }
                    rows.push(self.render_field(spec, true, window, cx));
                }
                let title = match first.group {
                    "settings.group.upscalers" if overview => {
                        rows.insert(
                            0,
                            div()
                                .px_4()
                                .py_3()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(t("settings.graphics.upgrade_help"))
                                .into_any_element(),
                        );
                        t("settings.graphics.upgrade_title")
                    }
                    "settings.group.display" if overview => t("settings.graphics.fsr"),
                    _ => first.group_text(),
                };
                wave_card::card(title, icon, true, rows, cx)
            } else {
                let layout = GroupLayout {
                    first_tight: true,
                    compact_rows: false,
                    narrow_rail: true,
                    side_by_side: false,
                };
                let Some(card) = self.render_group_panel(&group, layout, window, cx) else {
                    continue;
                };
                card
            };
            if matches!(
                first.group,
                "settings.group.graphics_card" | "settings.group.system"
            ) {
                left = left.child(card);
                has_left = true;
            } else {
                right = right.child(card);
                has_right = true;
            }
        }
        if !narrow && has_left && has_right {
            body.child(
                h_flex()
                    .items_start()
                    .w_full()
                    .gap_4()
                    .child(left)
                    .child(right),
            )
        } else {
            body.children(has_left.then_some(left.flex_none().w_full()))
                .children(has_right.then_some(right.flex_none().w_full()))
        }
    }
}
