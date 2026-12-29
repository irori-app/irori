//! The desktop activity column is a shortcut into the same store-grouped list.
use super::{FriendsDialog, FriendsSource as Source, activity::Game, artwork::MAX_TILES};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, relative, rems,
};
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

    fn game_preview(
        art: &mut super::artwork::RailArt,
        selected: bool,
        i: usize,
        game: &Game,
        width: u32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let scene = super::scenery::Scene::new(&game.title, cx);
        let image = art.background(i, width, scene, cx);
        let theme = cx.theme();
        let title = game.title.clone();
        let dim = legible(theme.muted_foreground, &[scene.paper], TEXT_CONTRAST, cx);
        let accent = theme.primary;
        let line = hairline_color(cx);
        let hover = theme.foreground.opacity(0.46);
        let background = theme.secondary;
        let name_list = game.names.join(", ");
        let badges = h_flex()
            .items_center()
            .flex_shrink_0()
            .w(rems(1.75 * game.stores.len() as f32))
            .children(game.stores.iter().filter_map(|store| {
                let color = match store {
                    Source::Steam | Source::BattleNet => theme.info,
                    Source::Xbox => theme.success,
                    _ => return None,
                };
                let base = background.blend(color.opacity(0.13));
                Some(
                    h_flex()
                        .flex_shrink_0()
                        .size(rems(1.6))
                        .mr(rems(0.15))
                        .rounded_full()
                        .items_center()
                        .justify_center()
                        .bg(base)
                        .child(store.mark(
                            1.,
                            legible(color, &[base], irori_ui::style::ICON_CONTRAST, cx),
                        )),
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
            .h(rems(7.1))
            .gap_2()
            .px_4()
            .justify_center()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(if selected { accent } else { line })
            .when(!selected, |d| d.hover(move |s| s.border_color(hover)))
            .on_click(cx.listener(move |this, _, w, cx| this.choose_game(&title, w, cx)))
            .child(image)
            .child(
                div()
                    .w(relative(0.64))
                    .min_w_0()
                    .truncate()
                    .font_bold()
                    .text_xl()
                    .child(game.title.clone()),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .w(relative(0.64))
                    .child(badges)
                    .child(div().min_w_0().truncate().text_sm().child(name_list))
                    .when(game.count > game.names.len(), |r| {
                        r.child(
                            div()
                                .text_sm()
                                .text_color(dim)
                                .child(format!("+{}", game.count - game.names.len())),
                        )
                    }),
            )
            .child(
                h_flex()
                    .absolute()
                    .top_3()
                    .right_3()
                    .size(rems(1.6))
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(scene.paper.opacity(0.90))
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
            .into_any_element()
    }

    pub(super) fn playing_pane(
        &mut self,
        height: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = irori_ui::components::physical_width(rems(Self::rail_width(window)), window);
        self.artwork.sync(&self.activity.games, cx);
        let theme = cx.theme();
        let count = self.activity.playing;
        let heading = h_flex()
            .items_center()
            .gap_2()
            .h(rems(2.5))
            .px_1()
            .child(Icon::new(IconName::Gamepad2).text_color(theme.success))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_bold()
                    .text_lg()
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
        let previews = self
            .activity
            .games
            .iter()
            .enumerate()
            .take(MAX_TILES)
            .map(|(i, game)| {
                Self::game_preview(
                    &mut self.artwork,
                    self.chosen_title.as_ref() == Some(&game.title),
                    i,
                    game,
                    width,
                    cx,
                )
            });
        v_flex()
            .w(rems(Self::rail_width(window)))
            .debug_selector(|| "friends-activity".into())
            .gap_2()
            .flex_shrink_0()
            .min_w_0()
            .child(heading)
            .child(
                v_flex()
                    .id("friends-games")
                    .gap_3()
                    .max_h(rems((height - 3.25).max(5.)))
                    .overflow_y_scroll()
                    .children(previews),
            )
            .into_any_element()
    }
}
