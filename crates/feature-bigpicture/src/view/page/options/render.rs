//! Main content list and split-pane renderer for `PageView::Options`.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::GameInfo;
use irori_ui::i18n::t;

use super::super::OPTIONS_MAX_W;
use super::super::preview::trunc;
use super::OptionItem;
use super::rail::OptionsRailArgs;
use crate::layout::Metrics;
use crate::model::GameState;
use crate::view::tab_rail::bp_modal_surface;
use crate::view::{BigPictureView, Colors, OptionsFocus, OptionsTab};
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::options_ui::{
    panels::{context_line, options_pending_banner},
    rows::option_row,
};
use irori_ui_bigpicture::types::{PerfScope, PerfSnapshot};

impl BigPictureView {
    fn options_header(
        &self,
        game: &GameInfo,
        state: GameState,
        active_tab: OptionsTab,
        (narrow, compact, c): (bool, bool, Colors),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let switch = |input: GamepadInput, icon, id: &'static str, cx: &mut Context<Self>| {
            h_flex()
                .id(id)
                .role(Role::Button)
                .cursor_pointer()
                .size(rems(2.25))
                .justify_center()
                .rounded_full()
                .bg(c.foreground.opacity(0.07))
                .hover(|d| d.bg(c.primary.opacity(0.16)))
                .child(Icon::new(icon).size(rems(1.35)))
                .on_click(cx.listener(move |this, _, window, cx| this.on_input(input, window, cx)))
        };
        let rail_focused = self.overlay.is_none()
            && self
                .page
                .as_ref()
                .is_some_and(|p| p.opt_focus == OptionsFocus::Rail);
        let crumb = format!(
            "{}   /   {}",
            t("bigpicture.options.game_options_sub"),
            game.title
        )
        .to_uppercase();
        v_flex()
            .w_full()
            .flex_shrink_0()
            .pt(rems(if compact { 0.0 } else { 0.75 }))
            .pb(rems(if compact { 0.5 } else { 1.25 }))
            .gap(rems(if compact { 0.1 } else { 0.5 }))
            .child(
                trunc(crumb)
                    .text_size(rems(0.8125))
                    .line_height(rems(1.15))
                    .font_extrabold()
                    .text_color(c.primary),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .when(narrow, |d| {
                        d.child(switch(
                            GamepadInput::PrevPage,
                            IconName::ChevronLeft,
                            "bp-opt-prev",
                            cx,
                        ))
                    })
                    .child(
                        trunc(active_tab.label())
                            .flex_1()
                            .font_extrabold()
                            .text_size(rems(if compact || narrow { 1.625 } else { 2.25 }))
                            .line_height(rems(if compact || narrow { 2.25 } else { 2.875 }))
                            .text_color(if narrow && rail_focused {
                                c.primary
                            } else {
                                c.foreground
                            }),
                    )
                    .map(|d| {
                        if narrow {
                            d.child(switch(
                                GamepadInput::NextPage,
                                IconName::ChevronRight,
                                "bp-opt-next",
                                cx,
                            ))
                        } else {
                            d.child(self.options_layout_button(c, cx))
                        }
                    }),
            )
            .child(
                trunc(context_line(game, state, active_tab))
                    .when(!compact, |d| d.mt_1p5())
                    .text_base()
                    .font_medium()
                    .line_height(rems(1.45))
                    .text_color(c.foreground.opacity(0.87)),
            )
            .into_any_element()
    }

    fn render_option_row_item(
        &self,
        (ix, item, prev): (usize, &OptionItem, Option<&OptionItem>),
        (game, state, active_tab): (&Arc<GameInfo>, GameState, OptionsTab),
        (focused, compact, c, row_bg): (bool, bool, Colors, gpui_kit::Hsla),
        banner_for_row: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rv = self.describe_option_row(item, prev, game, state, active_tab, cx);
        let (click_item, click_game) = (item.clone(), game.clone());
        let on_click = Box::new(cx.listener(move |this, _, window, cx| {
            if let Some(p) = this.page.as_mut() {
                p.opt_focus = OptionsFocus::Content;
                p.opt_ix = ix;
            }
            this.activate_option_item(click_item.clone(), &click_game, window, cx);
            this.focus.focus(window, cx);
        }));
        option_row(
            ix,
            item,
            rv,
            active_tab,
            (focused, compact, c, row_bg),
            banner_for_row,
            on_click,
        )
    }

    pub(crate) fn render_options_view(
        &self,
        game: &Arc<GameInfo>,
        state: GameState,
        c: Colors,
        m: Metrics,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(page) = self.page.as_ref() else {
            return div().into_any_element();
        };
        let c = c.console_panel(cx);
        let compact = m.compact;
        let narrow = m.width < super::super::NARROW_BELOW;
        let rail_bg = bp_modal_surface(c, 0.86, 0.94, cx);
        let row_bg = bp_modal_surface(c, 0.94, 0.96, cx).blend(c.background.opacity(0.16));

        let (active_tab, focus) = (page.opt_tab, page.opt_focus);
        let active_overlay = self.overlay.is_some();
        let page_snap = self.tuning.as_ref().and_then(|t| t.page_perf_snapshot(cx));
        let fallback_snap;
        let snap = if let Some(s) = page_snap.as_ref() {
            &s.snap
        } else {
            fallback_snap = PerfSnapshot::read(
                &PerfScope::Game(game.id(), game.title.clone()),
                Some(&self.effective_game_settings(&game.id(), cx)),
                cx,
            );
            &fallback_snap
        };
        let ludusavi_missing = page.extras.ludusavi_installed == Some(false);
        let horizontal = page.opt_horizontal;
        let left_rail = (!narrow && !horizontal).then(|| {
            self.render_options_rail(
                OptionsRailArgs {
                    game,
                    c,
                    active_tab,
                    focus,
                    active_overlay,
                    page_snap: page_snap.as_ref(),
                    snap,
                    ludusavi_missing,
                    compact,
                    rail_bg,
                },
                cx,
            )
        });
        let items = self.options_items(game, state, active_tab, cx);
        let active_ix = page.opt_ix.min(items.len().saturating_sub(1));
        let content_focused = !active_overlay && focus == OptionsFocus::Content;

        // Keep 1 direct child per `OptionItem` so `page.opt_scroll.scroll_to_item(page.opt_ix)`
        // always maps 1:1 to every navigable row, even with section headings or banners above it.
        let mut pending_banner = options_pending_banner(active_tab, ludusavi_missing, c);

        let list_children: Vec<AnyElement> = items
            .iter()
            .enumerate()
            .map(|(ix, item)| {
                let prev = ix.checked_sub(1).and_then(|p| items.get(p));
                let banner_for_row = (ix == 0).then(|| pending_banner.take()).flatten();
                self.render_option_row_item(
                    (ix, item, prev),
                    (game, state, active_tab),
                    (content_focused && ix == active_ix, compact, c, row_bg),
                    banner_for_row,
                    cx,
                )
            })
            .collect();

        let banners = self.render_options_banners(
            game,
            state,
            active_tab,
            (page_snap.as_ref(), snap),
            (c, row_bg),
            cx,
        );
        let pane_header = self.options_header(game, state, active_tab, (narrow, compact, c), cx);
        let pane_footer = self.options_footer(active_tab, compact, m.width >= 76.0, c, cx);
        let content_pane = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .child(pane_header)
            .when(!banners.is_empty(), |d| {
                d.child(
                    v_flex()
                        .id("bp-opt-banners")
                        .w_full()
                        .pr_2()
                        .pb_2p5()
                        .gap_2()
                        .overflow_y_scroll()
                        .flex_shrink_0()
                        .max_h(rems((m.height * 0.32).max(4.75)))
                        .children(banners),
                )
            })
            .child(
                v_flex()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        v_flex()
                            .id("bp-opt-scroll")
                            .track_scroll(&page.opt_scroll)
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scroll()
                            .gap_2()
                            .pr_2()
                            .children(list_children),
                    )
                    .vertical_scrollbar(&page.opt_scroll),
            )
            .child(pane_footer);

        h_flex()
            .size_full()
            .min_h_0()
            .items_stretch()
            .when(horizontal, |d| {
                d.flex_col()
                    .gap_2()
                    .child(self.options_top_tabs(page, m.width, c, cx))
            })
            .max_w(rems(OPTIONS_MAX_W))
            .mx_auto()
            .px(rems(if narrow { 1.0 } else { 1.875 }))
            .py(rems(if compact { 0.75 } else { 1.5 }))
            .when(!horizontal, |d| d.gap_9())
            .when_some(left_rail, |d, rail| d.child(rail))
            .child(content_pane.when(horizontal, |d| {
                d.w_full()
                    .max_w(rems((m.width * 0.74).clamp(48.0, 68.0)))
                    .mx_auto()
            }))
            .into_any_element()
    }
}
