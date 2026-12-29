//! The desktop activity column is a shortcut into the same store-grouped list.
use super::{FriendsDialog, FriendsSource as Source, activity::Game};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, linear_color_stop, linear_gradient,
    rems,
};
use irori_ui::components::StoreLogo;
use irori_ui::i18n::t;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_color;

impl FriendsDialog {
    pub(super) fn choose_game(&mut self, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        let clear = self.chosen_title.as_deref() == Some(title);
        self.chosen_title = (!clear).then(|| title.to_owned());
        self.filter_focus = false;
        self.search.update(cx, |input, cx| {
            input.replace_all(if clear { "" } else { title }, window, cx);
        });
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn game_preview(&self, i: usize, game: &Game, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let selected = self.chosen_title.as_ref() == Some(&game.title);
        let title = game.title.clone();
        let dim = theme.muted_foreground;
        let accent = theme.primary;
        let line = hairline_color(cx);
        let hover = theme.foreground.opacity(0.06);
        let background = theme.secondary;
        let name_list = game.names.join(", ");
        let tint = super::person::accent(&title, cx);
        let fill = linear_gradient(
            110.,
            linear_color_stop(tint.opacity(0.18), 0.),
            linear_color_stop(tint.opacity(0.045), 1.),
        );
        let badges = h_flex()
            .items_center()
            .flex_shrink_0()
            .w(rems(1.75 * game.stores.len() as f32))
            .children(game.stores.iter().filter_map(|store| {
                let (icon, color) = match store {
                    Source::Steam => (StoreLogo::Steam.icon(), theme.info),
                    Source::Xbox => (Icon::new(IconName::Gamepad2), theme.success),
                    Source::BattleNet => (StoreLogo::BattleNet.icon(), theme.info),
                    _ => return None,
                };
                let base = background.blend(color.opacity(0.12));
                Some(
                    h_flex()
                        .flex_shrink_0()
                        .size(rems(1.6))
                        .mr(rems(0.15))
                        .rounded_full()
                        .items_center()
                        .justify_center()
                        .bg(base)
                        .child(icon.size(rems(1.0)).text_color(legible(
                            color,
                            &[base],
                            irori_ui::style::ICON_CONTRAST,
                            cx,
                        ))),
                )
            }));
        let tip = format!("{title} · {name_list}");
        let label = tip.clone();
        v_flex()
            .id(("friends-game", i))
            .debug_selector(move || format!("friends-game-{i}"))
            .keyboard_focusable(cx)
            .aria_label(label)
            .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
            .cursor_pointer()
            .relative()
            .overflow_hidden()
            .min_w_0()
            .w_full()
            .flex_shrink_0()
            .gap_2()
            .px_4()
            .py_3()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(if selected { accent } else { line })
            .bg(fill)
            .when(!selected, |d| d.hover(move |s| s.bg(hover)))
            .on_click(cx.listener(move |this, _, w, cx| this.choose_game(&title, w, cx)))
            .child(
                div().absolute().right_4().bottom(rems(-1.5)).flex().child(
                    Icon::new(IconName::Gamepad2)
                        .size(rems(6.5))
                        .text_color(tint.opacity(0.085)),
                ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_bold()
                            .text_lg()
                            .child(game.title.clone()),
                    )
                    .child(
                        Icon::new(if selected {
                            IconName::X
                        } else {
                            IconName::ChevronRight
                        })
                        .small()
                        .text_color(if selected { accent } else { dim }),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(badges)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(name_list),
                    )
                    .when(game.count > game.names.len(), |r| {
                        r.child(
                            div()
                                .text_sm()
                                .text_color(dim)
                                .child(format!("+{}", game.count - game.names.len())),
                        )
                    }),
            )
            .into_any_element()
    }

    pub(super) fn playing_pane(
        &self,
        height: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let count = self.activity.playing;
        let heading = h_flex()
            .items_center()
            .gap_2()
            .h(rems(2.75))
            .px_1()
            .child(Icon::new(IconName::Gamepad2).text_color(theme.success))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_semibold()
                    .child(t("manage.friends.now_playing")),
            )
            .child(
                div()
                    .rounded_full()
                    .px_2()
                    .bg(theme.success.opacity(0.13))
                    .text_sm()
                    .font_semibold()
                    .text_color(legible(
                        theme.success,
                        &[theme.background.blend(theme.success.opacity(0.13))],
                        TEXT_CONTRAST,
                        cx,
                    ))
                    .child(count.to_string()),
            );
        // Keep a bounded set of shortcuts. The Playing filter covers the full list.
        let edge = hairline_color(cx);
        let radius = theme.radius_lg;
        let background = theme.secondary.opacity(0.64);
        let previews = self
            .activity
            .games
            .iter()
            .enumerate()
            .take(8)
            .map(|(i, game)| self.game_preview(i, game, cx));
        v_flex()
            .w(rems(Self::rail_width(window)))
            .debug_selector(|| "friends-activity".into())
            .px_3()
            .pb_3()
            .pt_1()
            .gap_1()
            .rounded(radius)
            .bg(background)
            .border_1()
            .border_color(edge)
            .flex_shrink_0()
            .min_w_0()
            .child(heading)
            .child(
                v_flex()
                    .id("friends-games")
                    .gap_2()
                    .max_h(rems((height - 4.25).max(5.)))
                    .overflow_y_scroll()
                    .children(previews),
            )
            .into_any_element()
    }
}
