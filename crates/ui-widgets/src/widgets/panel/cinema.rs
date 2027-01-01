//! One large image for the active game, with a bounded recent list.
//! Custom layouts and smaller viewports keep the normal widget renderer.
use super::*;
use gpui_kit::{Animation, AnimationExt as _, linear_color_stop, linear_gradient};

pub(super) fn hero(
    panel: &Panel,
    game: Option<&Arc<GameInfo>>,
    state: &Entity<Live>,
    space: f32,
    window: &Window,
    cx: &mut App,
) -> Option<Div> {
    let [feature, row] = panel.tiles.as_slice() else {
        return None;
    };
    let [spot] = feature.parts.as_slice() else {
        return None;
    };
    let [list] = row.parts.as_slice() else {
        return None;
    };
    let stage = panel.desk.stage.as_deref()?;
    let [_, _, width, height] = *stage.panes.get(&Pane::Top)?;
    let vh = crate::host::style::visible_size(window).height / window.rem_size();
    if spot.source != Source::Selection
        || !spot.binding.as_ref().is_some_and(|b| b.follow)
        || list.source != Source::Shelf
        || !list
            .binding
            .as_ref()
            .is_some_and(|b| b.click == Action::Inspect && b.template.is_empty())
        || space < 38.
        || width < 75
        || height < 30
        || vh < 38.
        || panel.desk.grid
    {
        return None;
    }
    let live = state.read(cx);
    let games = live
        .values
        .get(1)?
        .games
        .iter()
        .take(5)
        .cloned()
        .collect::<Vec<_>>();
    let current = live
        .selected
        .as_ref()
        .filter(|g| games.iter().any(|v| v.id() == g.id()))
        .or_else(|| games.first())
        .or(game)?
        .clone();
    let h = ((vh - 10.) * f32::from(height) / 100. - 0.6).clamp(8., 26.);
    let motion = crate::host::pack_theme::scene::stage_motion(window, cx);
    let hero = banner(&current, motion, cx);
    let title = current.title.clone().into();
    let art = action(
        div().size_full().child(hero),
        "cinema-open".into(),
        title,
        Route::Game(current.id()),
        cx,
    );
    let mut rail = v_flex()
        .w(gpui_kit::relative(0.28))
        .min_w_0()
        .h_full()
        .gap_1();
    for (index, g) in games.iter().enumerate() {
        let selected = g.id() == current.id();
        let target = g.clone();
        let active = state.clone();
        let accent = cx.theme().primary;
        let thumbnail = GameCover::new(g.clone())
            .width(rems(3.6))
            .height(rems((h / 5. - 0.5).clamp(1.45, 2.6)))
            .shape(CoverShape::Banner)
            .animated_active(false);
        rail = rail.child(
            h_flex()
                .id(("cinema-recent", index))
                .keyboard_focusable(cx)
                .role(gpui_kit::Role::Button)
                .aria_label(g.title.clone())
                .flex_1()
                .min_h_0()
                .max_h(rems(4.))
                .rounded_md()
                .px_1()
                .gap_2()
                .cursor_pointer()
                .overflow_hidden()
                .border_1()
                .border_color(accent.opacity(if selected { 0.85 } else { 0. }))
                .bg(if selected {
                    accent.opacity(0.14)
                } else {
                    cx.theme().secondary.opacity(0.55)
                })
                .hover(move |d| d.bg(accent.opacity(0.20)))
                .child(thumbnail)
                .child(div().min_w_0().truncate().text_sm().child(g.title.clone()))
                .on_click(move |_, _, cx| {
                    if active
                        .read(cx)
                        .selected
                        .as_ref()
                        .is_some_and(|s| s.id() == target.id())
                    {
                        navigate(Route::Game(target.id()), cx)
                    } else {
                        bound::pick(&active, &target, cx)
                    }
                }),
        );
    }
    Some(
        h_flex()
            .h(rems(h))
            .w_full()
            .gap_2()
            .px_2()
            .child(div().flex_1().min_w_0().h_full().child(art))
            .when(!games.is_empty(), |d| d.child(rail)),
    )
}

fn banner(game: &Arc<GameInfo>, motion: bool, cx: &mut App) -> AnyElement {
    let image = game
        .art_background
        .as_deref()
        .or_else(|| game.wide_cover_art())
        .or_else(|| game.cover_art())
        .and_then(|v| crate::host::components::art_img(v, 1280, true, cx));
    let logo = crate::host::models(cx)
        .settings
        .read(cx)
        .app
        .ui
        .show_hero_logos
        .then(|| {
            game.art_logo
                .as_deref()
                .and_then(|v| crate::host::components::art_img(v, 512, true, cx))
        })
        .flatten();
    let bg = cx.theme().background;
    let opaque =
        crate::host::theme::reduce_transparency(cx) || crate::host::theme::system_contrast(cx);
    let mut text = v_flex()
        .gap_1()
        .min_w_0()
        .max_w(gpui_kit::relative(0.78))
        .p_3()
        .when(opaque, |d| d.bg(bg).rounded_md());
    text = if let Some(mark) = logo {
        text.child(mark.w(rems(13.)).h(rems(4.)).object_fit(ObjectFit::Contain))
    } else {
        text.child(
            div()
                .font_semibold()
                .text_2xl()
                .line_clamp(2)
                .child(game.title.clone()),
        )
    };
    let content = v_flex()
        .relative()
        .size_full()
        .overflow_hidden()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .children(image.map(|v| {
            v.absolute()
                .inset_0()
                .size_full()
                .rounded_lg()
                .object_fit(ObjectFit::Cover)
        }))
        .child(
            v_flex()
                .relative()
                .size_full()
                .justify_end()
                .items_start()
                .p_2()
                .rounded_lg()
                .when(!opaque, |d| {
                    d.bg(linear_gradient(
                        62.,
                        linear_color_stop(bg.opacity(0.98), 0.),
                        linear_color_stop(bg.opacity(0.), 0.84),
                    ))
                })
                .child(
                    text.children(
                        game.developer
                            .clone()
                            .map(|v| div().text_sm().truncate().child(v)),
                    ),
                ),
        );
    if !motion || opaque {
        return content.into_any_element();
    }
    content
        .with_animation(
            format!("cinema-{}", game.key_str()),
            Animation::new(std::time::Duration::from_millis(260)),
            |d, p| {
                let v = (1. - p).powi(3);
                d.opacity(1. - v).left(rems(0.65 * v))
            },
        )
        .into_any_element()
}
