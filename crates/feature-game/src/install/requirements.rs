//! Collapsible "System requirements" disclosure for [`InstallSheet`]: shows
//! the PC hardware fit verdict when collapsed, a 1-line warning when below
//! minimum, and the full Minimum / Recommended table on click.

use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::dialog::Confirm;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, BoxShadow, Context, InteractiveElement as _, IntoElement, ParentElement, Role,
    Styled, div, point, px,
};
use irori_extras::pc_check::Verdict;
use irori_ui::components::{PillTone, pill_div};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;

use super::InstallSheet;
use crate::page::pc_check::{
    below_minimum_summary, render_compact_pc_strip, render_requirements_table, verdict_badge_label,
};

impl InstallSheet {
    fn toggle_requirements(&mut self, cx: &mut Context<Self>) {
        self.requirements_expanded = !self.requirements_expanded;
        cx.notify();
    }

    pub(super) fn render_requirements(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.is_modify() || self.requirements.is_empty() {
            return None;
        }
        let c = UiColors::of(cx);
        let (hover_bg, ring) = (c.secondary.opacity(0.75), cx.theme().ring);
        let verdict = self.pc_check.as_ref().map(|check| check.verdict);
        let verdict_pill = verdict.and_then(|v| {
            let label = verdict_badge_label(v)?;
            let (tone, icon) = match v {
                Verdict::Recommended => (PillTone::Success, Some(IconName::CircleCheck)),
                Verdict::Minimum => (PillTone::Warning, Some(IconName::CircleCheck)),
                Verdict::Below => (PillTone::Danger, Some(IconName::TriangleAlert)),
                Verdict::Unknown => (PillTone::Neutral, None),
            };
            Some(pill_div(label, tone, icon, false, cx))
        });
        let below_summary = self
            .pc_check
            .as_ref()
            .filter(|check| check.verdict == Verdict::Below)
            .and_then(below_minimum_summary);
        let icon_color = if verdict == Some(Verdict::Below) {
            c.danger
        } else {
            c.muted
        };
        let chevron = if self.requirements_expanded {
            IconName::ChevronUp
        } else {
            IconName::ChevronDown
        };

        let header = h_flex()
            .id("install-requirements-toggle")
            .debug_selector(|| "install-requirements-toggle".into())
            .role(Role::Button)
            .tab_index(0)
            .focus_visible(move |style| {
                style.shadow(vec![BoxShadow {
                    color: ring,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(2.),
                    inset: true,
                }])
            })
            .cursor_pointer()
            .w_full()
            .px_3p5()
            .py_2p5()
            .items_center()
            .justify_between()
            .gap_3()
            .hover(move |s| s.bg(hover_bg))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| this.toggle_requirements(cx)))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_requirements(cx)))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .child(Icon::new(IconName::Cpu).small().text_color(icon_color))
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("game.install.system_requirements")),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .children(verdict_pill)
                    .child(Icon::new(chevron).small().text_color(c.muted)),
            );

        let mut card = Self::card(cx).child(header);
        if self.requirements_expanded {
            let pc_strip = self
                .pc_check
                .as_ref()
                .filter(|check| !check.parts.is_empty())
                .map(|check| render_compact_pc_strip(check, cx));
            let body = v_flex()
                .debug_selector(|| "install-requirements-body".into())
                .w_full()
                .px_3p5()
                .pt_3()
                .pb_3p5()
                .gap_2p5()
                .border_t_1()
                .border_color(c.border)
                .children(pc_strip)
                .when_some(below_summary, |col, line| {
                    col.child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(c.danger_fg)
                            .child(line),
                    )
                })
                .child(render_requirements_table(&self.requirements, cx));
            card = card.child(body);
        } else if let Some(summary) = below_summary {
            card = card.child(
                div()
                    .debug_selector(|| "install-requirements-below-summary".into())
                    .w_full()
                    .px_3p5()
                    .py_2()
                    .border_t_1()
                    .border_color(c.border)
                    .text_xs()
                    .font_medium()
                    .text_color(c.danger_fg)
                    .child(summary),
            );
        }
        Some(card.into_any_element())
    }
}
