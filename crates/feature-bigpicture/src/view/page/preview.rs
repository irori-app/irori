//! Right-hand tabbed preview pane of the Big Picture game page: `LB`/`RB`
//! tabs switching between Overview & Media, Achievements, Compatibility, and
//! Details, using cached data loaded off the UI thread.

mod tabs;

pub(super) use tabs::{quick_facts, raw_install_size};

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::GameInfo;
use irori_ui::i18n::t_args;
use irori_ui::theme::reduce_transparency;

use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::model::{GameState, PagePaneTab};
use crate::view::chrome::{active_kind, glyph};
use crate::view::{BigPictureView, Colors, PageFocus};

/// Best landscape artwork for the Overview 16:9 preview: screenshot first,
/// then hero art, falling back to wide cover art.
pub(super) fn preview_art(game: &GameInfo) -> Option<&str> {
    game.extra
        .as_ref()
        .and_then(|e| e.screenshots.first().map(String::as_str))
        .filter(|s| !s.is_empty())
        .or_else(|| game.hero_art())
        .or_else(|| game.wide_cover_art())
}

/// Shorten a long install path to its last two segments (`.../common/Crisol`).
pub(super) fn shorten_path(path: &str) -> String {
    let trimmed = path.trim().trim_end_matches(['/', '\\']);
    let sep = if trimmed.contains('\\') && !trimmed.contains('/') {
        '\\'
    } else {
        '/'
    };
    let parts: Vec<&str> = trimmed
        .split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .collect();
    match parts.as_slice() {
        [.., parent, leaf] if parts.len() > 2 => format!("...{sep}{parent}{sep}{leaf}"),
        _ => trimmed.to_string(),
    }
}

pub(super) fn col() -> Div {
    v_flex().w_full().min_w_0()
}

pub(super) fn trunc(text: impl Into<SharedString>) -> Div {
    div().min_w_0().truncate().child(text.into())
}

pub(super) fn card_box(c: Colors) -> Div {
    let dark = c.background.l < 0.5;
    let fill = if dark {
        c.background.opacity(0.42)
    } else {
        c.muted.opacity(0.85)
    };
    let border = c.foreground.opacity(if dark { 0.09 } else { 0.10 });
    col()
        .rounded(rems(0.85))
        .bg(fill)
        .border_1()
        .border_color(border)
}

pub(super) fn kpi_tile(
    icon: IconName,
    label: SharedString,
    value: SharedString,
    c: Colors,
) -> AnyElement {
    let icon_chip = div()
        .size(rems(2.25))
        .flex_shrink_0()
        .rounded(rems(0.6))
        .bg(c.primary.opacity(0.14))
        .border_1()
        .border_color(c.primary.opacity(0.28))
        .flex()
        .items_center()
        .justify_center()
        .child(Icon::new(icon).small().text_color(c.primary));
    card_box(c)
        .flex_1()
        .px_3p5()
        .py_3()
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .gap_3()
                .items_center()
                .child(icon_chip)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            trunc(label)
                                .text_xs()
                                .font_semibold()
                                .text_color(c.muted_foreground),
                        )
                        .child(trunc(value).text_lg().font_bold().text_color(c.foreground)),
                ),
        )
        .into_any_element()
}

impl BigPictureView {
    /// Tabbed right preview pane showing Overview & Media, Achievements,
    /// Compatibility, or Details.
    pub(super) fn render_preview(
        &self,
        game: &Arc<GameInfo>,
        state: GameState,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = self
            .page
            .as_ref()
            .map_or(PagePaneTab::Overview, |p| p.pane_tab);
        let in_pane = self
            .page
            .as_ref()
            .is_some_and(|p| p.focus == PageFocus::Pane && self.overlay.is_none());
        let is_dark = c.background.l < 0.5;
        let pane_bg = if reduce_transparency(cx) {
            c.popover
        } else {
            c.popover.opacity(if is_dark { 0.80 } else { 0.92 })
        };
        let body = match active {
            PagePaneTab::Overview => self.render_overview_tab(game, state, c, m, window, cx),
            PagePaneTab::Achievements => self.render_achievements_tab(c, window, cx),
            PagePaneTab::Compatibility => self.render_compatibility_tab(game, c, m, cx),
            PagePaneTab::Details => self.render_details_tab(game, c, m, cx),
        };
        let body_scrolls_internally = active == PagePaneTab::Achievements
            && self
                .page
                .as_ref()
                .and_then(|p| p.extras.achievement_list.as_deref())
                .is_some_and(|l| !l.is_empty());

        v_flex()
            .id("bp-page-details")
            .role(Role::Region)
            .flex_1()
            .min_w_0()
            .h_full()
            .p_5()
            .gap_4()
            .rounded(rems(1.05))
            .bg(pane_bg)
            .border_1()
            .border_color(if in_pane {
                c.primary.opacity(0.62)
            } else {
                c.foreground.opacity(0.12)
            })
            .shadow_xl()
            .overflow_hidden()
            .child(self.render_pane_tabs(active, c, cx))
            .child(
                v_flex()
                    .id("bp-pane-body")
                    .role(Role::TabPanel)
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .when(!body_scrolls_internally, |d| d.overflow_y_scroll())
                    .child(body),
            )
            .into_any_element()
    }

    fn render_pane_tabs(
        &self,
        active: PagePaneTab,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = active_kind(cx);
        let ach_counts: Option<(usize, usize)> = self.page.as_ref().and_then(|p| {
            if let Some(full) = p.extras.achievement_list.as_deref()
                && !full.is_empty()
            {
                let unlocked = full.iter().filter(|a| a.is_unlocked()).count();
                return Some((unlocked, full.len()));
            }
            p.extras
                .achievements
                .as_ref()
                .filter(|a| a.total > 0)
                .map(|a| (a.unlocked, a.total))
        });
        let dark = c.background.l < 0.5;
        let (track_bg, active_bg, active_border) = if dark {
            (
                c.background.opacity(0.55),
                c.primary.opacity(0.22),
                c.primary.opacity(0.65),
            )
        } else {
            (c.muted.opacity(0.95), c.background, c.primary.opacity(0.55))
        };
        let shoulder = |id: &'static str, input: GamepadInput| {
            div()
                .id(id)
                .flex_shrink_0()
                .cursor_pointer()
                .child(glyph(input, kind, c, cx))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.on_input(input, window, cx);
                    this.focus.focus(window, cx);
                }))
        };
        let tabs = h_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .p_1()
            .rounded(rems(0.75))
            .bg(track_bg)
            .border_1()
            .border_color(c.foreground.opacity(if dark { 0.08 } else { 0.10 }))
            .children(PagePaneTab::ALL.into_iter().map(|tab| {
                let selected = tab == active;
                let label = match (tab, ach_counts) {
                    (PagePaneTab::Achievements, Some((unlocked, total))) => t_args(
                        "bigpicture.page.tab.achievements_count",
                        &[
                            ("unlocked", &unlocked.to_string()),
                            ("total", &total.to_string()),
                        ],
                    ),
                    _ => tab.label(),
                };
                h_flex()
                    .id(tab.id())
                    .role(Role::Tab)
                    .aria_selected(selected)
                    .flex_1()
                    .min_w_0()
                    .justify_center()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1p5()
                    .rounded(rems(0.55))
                    .border_1()
                    .cursor_pointer()
                    .text_sm()
                    .map(|d| {
                        if selected {
                            d.bg(active_bg)
                                .border_color(active_border)
                                .font_bold()
                                .text_color(c.foreground)
                        } else {
                            d.border_color(gpui_kit::transparent_black())
                                .font_semibold()
                                .text_color(c.muted_foreground)
                                .hover(|s| {
                                    s.bg(c.foreground.opacity(0.08)).text_color(c.foreground)
                                })
                        }
                    })
                    .child(Icon::new(tab.icon()).xsmall().text_color(if selected {
                        c.primary
                    } else {
                        c.muted_foreground
                    }))
                    .child(trunc(label))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.set_pane_tab(tab, window, cx)),
                    )
            }));
        h_flex()
            .id("bp-pane-tabs")
            .role(Role::TabList)
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2p5()
            .child(shoulder("bp-pane-prev", GamepadInput::PrevPage))
            .child(tabs)
            .child(shoulder("bp-pane-next", GamepadInput::NextPage))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
