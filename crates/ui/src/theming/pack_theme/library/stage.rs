//! Native content retains ownership of input, virtual scrolling and recovery.
use super::*;
use crate::pack_theme::scene;
use gpui_kit::{Animation, AnimationExt as _, Div, StatefulInteractiveElement as _, relative};
use gpui_kit::{
    InteractiveElement as _, ParentElement as _, Styled as _, Window,
    component::{ActiveTheme as _, h_flex, v_flex},
    rems,
};
use irori_settings_schema::settings::widgets::{Entrance, Mask, Pane, Panel, Stage, Zone};

fn fits(stage: &Stage, panel: &Panel, w: &Window) -> bool {
    let visible = crate::style::visible_size(w);
    // Reserve room for chrome, including a full-width navigation rail.
    stage.fits(
        panel,
        visible.width / w.rem_size() - 17.,
        visible.height / w.rem_size() - 10.,
    ) && stage
        .panes
        .keys()
        .filter_map(|k| k.zone())
        .all(|z| panel.in_zone(z))
}

mod finish;
fn frame(mut d: Div, stage: &Stage, key: Pane, cx: &App) -> Div {
    if let Some(f) = stage.finishes.get(&key) {
        return finish::paint(d, *f, cx);
    }
    let theme = cx.theme();
    if stage.gradient
        && !crate::theme::reduce_transparency(cx)
        && !crate::theme::system_contrast(cx)
    {
        d = d.bg(gpui_kit::linear_gradient(
            136.,
            gpui_kit::linear_color_stop(theme.primary.opacity(0.15), 0.),
            gpui_kit::linear_color_stop(theme.secondary.opacity(0.72), 1.),
        ));
    }
    if stage.shadow {
        d = d.shadow(crate::surface::elevation_shadow(cx))
    }
    if key == Pane::Collection {
        return d;
    }
    match stage.mask {
        Mask::Native => d,
        Mask::Round => d.rounded(rems(1.)),
        Mask::Arch => d.rounded_t(rems(1.8)).rounded_b_md(),
        Mask::Cut => d.rounded_tl(rems(1.4)).rounded_br(rems(1.4)),
    }
}

fn canvas(
    stage: &Stage,
    body: AnyElement,
    mut zone: impl FnMut(Zone) -> Option<AnyElement>,
    motion: bool,
    cx: &App,
) -> AnyElement {
    let mut root = div()
        .id("library-stage")
        .debug_selector(|| "library-stage".into())
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_hidden();
    let mut body = Some(body);

    for (order, key) in stage.ordered().into_iter().enumerate() {
        let [x, y, width, height] = stage.panes[&key];
        let r = |v| relative(f32::from(v) * 0.01);
        let slot = div()
            .absolute()
            .left(r(x))
            .top(r(y))
            .w(r(width))
            .h(r(height))
            .p_1();
        let surface = frame(
            v_flex().relative().size_full().min_h_0().overflow_hidden(),
            stage,
            key,
            cx,
        );
        let surface = if let Some(z) = key.zone() {
            surface.child(
                div()
                    .id(format!("stage-{key:?}"))
                    .size_full()
                    .overflow_y_scroll()
                    .children(zone(z)),
            )
        } else {
            surface.children(body.take())
        };
        let custom = stage.transitions.get(&key).copied();
        let view = if motion && (custom.is_some() || stage.entrance != Entrance::Native) {
            use irori_settings_schema::settings::widgets::TransitionAxis as Axis;
            let start = stage
                .timing
                .get(&key)
                .copied()
                .map_or(order as u64 * 45, u64::from);
            let style = stage.entrance;
            let recipe = custom.unwrap_or_default();
            let start = custom.map_or(start, |v| u64::from(v.delay));
            let duration = u64::from(recipe.duration) * u64::from(recipe.repeat);
            surface
                .with_animation(
                    format!("stage-in-{key:?}"),
                    Animation::new(std::time::Duration::from_millis(duration + start)),
                    move |d, t| {
                        let progress = recipe.progress(
                            (t * (duration + start) as f32 - start as f32) / duration as f32,
                        );
                        let delta = if custom.is_none() {
                            (1. - progress).powi(3)
                        } else {
                            (1. - progress) * f32::from(recipe.intensity) / 100.
                        };
                        let d = d.opacity((1. - delta).clamp(0., 1.));
                        match recipe.axis {
                            Axis::Up => return d.top(rems(delta * 1.6)),
                            Axis::Down => return d.top(rems(-delta * 1.6)),
                            Axis::Left => return d.left(rems(delta * 1.6)),
                            Axis::Right => return d.left(rems(-delta * 1.6)),
                            Axis::Zoom => return d.p(rems(delta.max(0.) * 2.)),
                            Axis::Fade => return d,
                            Axis::Auto => {}
                        }
                        match style {
                            Entrance::Panorama => d.left(rems(1.6 * delta)),
                            Entrance::Curtain => {
                                d.top(rems(if key == Pane::Bottom { delta } else { -delta }))
                            }
                            _ => d.top(rems(0.8 * delta)),
                        }
                    },
                )
                .into_any_element()
        } else {
            surface.into_any_element()
        };
        root = root.child(slot.child(view));
    }
    root.into_any_element()
}

/// Position the desktop's native view in a responsive layout without changing its input model.
pub fn arrange(
    mut parts: Vec<AnyElement>,
    end: bool,
    home_enabled: bool,
    panel: Arc<Panel>,
    game: Option<Arc<GameInfo>>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    use irori_settings_schema::settings::widgets::{Recipe::Classic, Zone::*};
    if parts.is_empty() {
        return parts;
    }
    let Some(render) = crate::hooks::addons::hook(cx, |a| a.widget_panel) else {
        return parts;
    };
    let narrow = crate::style::visible_size(window).width / window.rem_size() < 66.;
    let layout = panel
        .desk
        .stage
        .as_deref()
        .filter(|stage| panel.desk.shelf.recipe == Classic && fits(stage, &panel, window));
    let motion = layout
        .is_some_and(|s| !s.transitions.is_empty() || s.entrance != Entrance::Native)
        && scene::stage_motion(window, cx);
    let mut zone = |z| {
        panel
            .in_zone(z)
            .then(|| render((panel.clone(), z, game.clone()), window, cx))
    };
    let index = if end { 0 } else { parts.len() - 1 };
    if home_enabled
        && panel.desk.shelf.recipe == Classic
        && let Some(home) = zone(Home)
    {
        parts[index] = home;
        return parts;
    }
    if let Some(stage) = layout {
        let body = parts.remove(index);
        let mut areas = stage
            .ordered()
            .into_iter()
            .filter_map(|key| key.zone())
            .filter_map(&mut zone)
            .collect::<Vec<_>>()
            .into_iter();
        let canvas = canvas(stage, body, |_| areas.next(), motion, cx);
        parts.insert(index, canvas);
        return parts;
    }
    if ![Top, Bottom, Left, Right, Banner]
        .iter()
        .any(|z| panel.in_zone(*z))
    {
        return parts;
    }
    let body = parts.remove(index);

    if panel
        .desk
        .stage
        .as_ref()
        .is_some_and(|s| !s.panes.is_empty())
    {
        // A small window can fit several rows of widgets but then leaves
        // too little space to use the native list. Scroll the rows together.
        let widgets = v_flex()
            .id("stage-compact")
            .w_full()
            .max_h(relative(0.34))
            .flex_shrink_0()
            .overflow_y_scroll()
            .children(
                [Banner, Top, Left, Right, Bottom]
                    .into_iter()
                    .filter_map(zone),
            );
        let group = v_flex()
            .flex_1()
            .size_full()
            .min_h_0()
            .child(widgets)
            .child(body);
        parts.insert(index, group.into_any_element());
        return parts;
    }
    let mut center = v_flex()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .h_full()
        .children(zone(Banner))
        .children(zone(Top));
    let mut group = h_flex().flex_1().min_w_0().min_h_0().w_full().items_start();
    if narrow {
        center = center
            .children([Left, Right].into_iter().filter_map(&mut zone))
            .child(body);
    } else {
        let side = |elem| div().w(rems(15.)).h_full().child(elem);
        group = group.children(zone(Left).map(side));
        center = center.child(body);
    }
    group = group.child(center.children(zone(Bottom)));
    if !narrow && let Some(right) = zone(Right) {
        group = group.child(div().w(rems(15.)).h_full().child(right));
    }
    parts.insert(index, group.into_any_element());
    parts
}
