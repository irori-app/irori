//! Discreet, dismissible sidebar shortcut for the Getting started checklist.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::{
    Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{KeyboardFocusable as _, SidebarPalette};

use super::hub::{
    HubModel, hub_model, open_getting_started, progress, sidebar_shortcut_visible, update_hub_state,
};

/// Discreet, dismissible sidebar shortcut for "Getting started" that shows
/// live progress (`done/total`) until completed or dismissed.
pub struct GettingStartedBadge {
    hub: Entity<HubModel>,
    collapsed: bool,
    _subscriptions: Vec<Subscription>,
}

impl GettingStartedBadge {
    pub fn new(cx: &mut Context<Self>) -> Self {
        crate::i18n::register();
        let m = models(cx).clone();
        let hub = hub_model(cx);
        Self {
            _subscriptions: vec![
                cx.observe(&hub, |_, _, cx| cx.notify()),
                cx.observe(&m.library, |_, _, cx| cx.notify()),
                cx.observe(&m.settings, |_, _, cx| cx.notify()),
            ],
            hub,
            collapsed: false,
        }
    }

    pub fn set_collapsed(&mut self, collapsed: bool) {
        self.collapsed = collapsed;
    }
}

impl Render for GettingStartedBadge {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hub = self.hub.read(cx);
        let has_games = !models(cx).library.read(cx).snapshot.is_empty();
        let app = models(cx).settings.read(cx).app.clone();
        if !sidebar_shortcut_visible(hub.loaded, has_games, &app, hub.state) {
            return div().into_any_element();
        }
        let (done, total) = progress(has_games, &app, hub.state);
        let done_s = done.to_string();
        let total_s = total.to_string();
        let count_text = t_args(
            "manage.hub.sidebar.progress",
            &[("done", &done_s), ("total", &total_s)],
        );
        let tip = t_args(
            "manage.hub.sidebar.tooltip",
            &[("done", &done_s), ("total", &total_s)],
        );
        let theme = cx.theme();
        let palette = SidebarPalette::new(cx);
        let hover_bg = palette.highlight;
        let hover_fg = palette.selected_text;
        if self.collapsed {
            return h_flex()
                .id("sidebar-getting-started-collapsed")
                .keyboard_focusable(cx)
                .h(rems(2.75))
                .justify_center()
                .items_center()
                .rounded_full()
                .text_color(palette.icon)
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .on_click(|_, window, cx| open_getting_started(window, cx))
                .child(Icon::new(IconName::Sparkles).size(rems(1.35)))
                .into_any_element();
        }
        h_flex()
            .id("sidebar-getting-started")
            .h(rems(2.5))
            .px_2p5()
            .gap_2()
            .items_center()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.sidebar_border)
            .bg(palette.highlight)
            .child(
                h_flex()
                    .id("sidebar-getting-started-open")
                    .keyboard_focusable(cx)
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .items_center()
                    .cursor_pointer()
                    .text_color(palette.text)
                    .hover(move |s| s.text_color(hover_fg))
                    .on_click(|_, window, cx| open_getting_started(window, cx))
                    .child(
                        Icon::new(IconName::Sparkles)
                            .small()
                            .text_color(palette.selected_icon),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_nowrap()
                            .text_sm()
                            .font_medium()
                            .truncate()
                            .child(t("manage.hub.title")),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(palette.caption)
                            .child(count_text),
                    ),
            )
            .child(
                Button::new("sidebar-getting-started-dismiss")
                    .debug_selector(|| "sidebar-getting-started-dismiss".into())
                    .ghost()
                    .xsmall()
                    .compact()
                    .icon(IconName::X)
                    .tooltip(t("manage.hub.sidebar.dismiss"))
                    .on_click(|_, _, cx| update_hub_state(|s| s.dismissed = true, cx)),
            )
            .into_any_element()
    }
}
