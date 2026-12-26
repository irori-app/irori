//! Keep all shader panels mounted in the view state, but show one editor at a time.
use super::GameSettingsView;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window,
    assets::IconName,
    component::{ActiveTheme as _, h_flex, v_flex},
    div,
    prelude::FluentBuilder as _,
    rems,
};
use gpui_kit::{
    AnyView, StatefulInteractiveElement as _,
    component::{Icon, Sizable as _, StyledExt as _},
};
use irori_ui::{
    i18n::t,
    style::{TEXT_CONTRAST, legible},
};
use irori_ui::{style::KeyboardFocusable as _, surface::icon_halo};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tool {
    ReShade,
    RenoDx,
    VkBasalt,
}

impl Tool {
    fn label(self) -> (IconName, SharedString) {
        match self {
            Self::ReShade => (IconName::Sparkles, t("settings.reshade.label")),
            Self::RenoDx => (IconName::Sun, t("settings.renodx.title")),
            Self::VkBasalt => (IconName::Palette, t("settings.postfx.vkbasalt.title")),
        }
    }

    fn resolve(self, tools: &[Self]) -> Option<Self> {
        if tools.contains(&self) {
            Some(self)
        } else {
            tools.first().copied()
        }
    }
}

fn state(installed: bool, active: bool) -> SharedString {
    if active {
        t("settings.optiscaler.status.active")
    } else if installed {
        t("settings.optiscaler.status.disabled")
    } else {
        t("settings.sysinfo.not_installed")
    }
}

impl GameSettingsView {
    fn shader_editors(&self, cx: &Context<Self>) -> Vec<(Tool, SharedString, AnyView)> {
        let mut tools = Vec::new();
        if self.supports_graphics_mods(cx) {
            let active = self.reshade.as_ref().is_some_and(|rs| (rs.is_active)(cx));
            if let Some(rs) = &self.reshade {
                tools.push((
                    Tool::ReShade,
                    state((rs.is_installed)(cx), active),
                    rs.view.clone(),
                ));
            }
            if let Some(rn) = &self.renodx {
                let status = if active {
                    state((rn.is_installed)(cx), (rn.is_active)(cx))
                } else {
                    t("settings.renodx.reshade_required")
                };
                tools.push((Tool::RenoDx, status, rn.view.clone()));
            }
        }
        if self.supports_vkbasalt(cx)
            && let Some(vk) = &self.vkbasalt
        {
            let status = match (vk.available)(cx) {
                Some(true) if (vk.is_active)(cx) => t("settings.optiscaler.status.active"),
                Some(true) => t("settings.postfx.vkbasalt.ready"),
                Some(false) => t("settings.sysinfo.not_installed"),
                None => t("settings.mods_quick.checking_updates"),
            };
            tools.push((Tool::VkBasalt, status, vk.view.clone()));
        }
        tools
    }

    pub(super) fn shader_picker(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let tools = self.shader_editors(cx);
        let ids = tools.iter().map(|e| e.0).collect::<Vec<_>>();
        let Some(selected) = self.shader_tool.resolve(&ids) else {
            return div().into_any_element();
        };
        let wide = f32::from(irori_ui::style::visible_size(window).width)
            / f32::from(window.rem_size())
            >= 76.;
        let rail = if wide {
            v_flex().w(rems(15.)).flex_shrink_0()
        } else {
            h_flex().w_full().flex_wrap()
        };
        let mut rail = rail.gap_2();
        let mut body = v_flex().flex_1().min_w_0().gap_3();
        for (tool, status, view) in tools {
            let (icon, title) = tool.label();
            let active = selected == tool;
            if active {
                body = body.child(view);
            }
            let th = cx.theme();
            let accent = if active {
                legible(
                    th.primary,
                    &[th.background, th.secondary],
                    TEXT_CONTRAST,
                    cx,
                )
            } else {
                th.foreground
            };
            let fill = if active {
                th.primary.opacity(0.10)
            } else {
                th.secondary
            };
            let border = if active {
                th.primary.opacity(0.70)
            } else {
                th.border
            };
            let muted = th.muted_foreground;
            rail = rail.child(
                h_flex()
                    .id(("shader-tool", tool as usize))
                    .keyboard_focusable(cx)
                    .aria_label(format!("{title} · {status}"))
                    .cursor_pointer()
                    .items_center()
                    .gap_2()
                    .p(if wide { rems(0.75) } else { rems(0.5) })
                    .when(!wide, |d| d.flex_1().min_w(rems(10.)))
                    .rounded_xl()
                    .border_1()
                    .border_color(border)
                    .bg(fill)
                    .hover(move |d| d.border_color(accent))
                    .child(icon_halo(icon, accent, rems(1.8), cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(th.foreground)
                                    .child(title),
                            )
                            .child(div().text_xs().text_color(muted).child(status)),
                    )
                    .when(active, |row| {
                        row.child(Icon::new(IconName::Check).small().text_color(accent))
                    })
                    .when(wide && !active, |row| {
                        row.child(Icon::new(IconName::ChevronRight).small().text_color(muted))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.shader_tool = tool;
                        cx.notify();
                    })),
            );
        }
        let layout = if wide {
            h_flex().items_start()
        } else {
            v_flex()
        };
        layout
            .w_full()
            .gap_4()
            .when(ids.len() > 1, |d| d.child(rail))
            .child(body.when(!wide, |d| d.flex_none().w_full()))
            .into_any_element()
    }
}

#[test]
fn shader_selection_respects_available_editors() {
    use self::Tool::*;
    assert_eq!(ReShade.resolve(&[VkBasalt]), Some(VkBasalt));
    assert_eq!(VkBasalt.resolve(&[ReShade, RenoDx]), Some(ReShade));
    assert_eq!(RenoDx.resolve(&[ReShade, RenoDx, VkBasalt]), Some(RenoDx));
    assert_eq!(VkBasalt.resolve(&[]), None);
}
