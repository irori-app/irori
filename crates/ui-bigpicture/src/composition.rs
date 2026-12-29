//! Home art direction. Only visible cards are painted. No textures, retained
//! per-title state, frame callbacks, or extra artwork requests.
use crate::{Colors, layout::HomeLayout};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, Bounds, Div, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, SpringAnimation, SpringConfig,
    StatefulInteractiveElement as _, Styled as _, canvas, div, fill, linear_color_stop,
    linear_gradient, point, px, relative, rems, size,
};
use irori_ui::i18n::t;

/// Critically damped. All surfaces in one moving track share the same spring.
/// Shorter travel time for a dense list, more inertia for the film and dock.
pub fn travel(layout: HomeLayout) -> SpringConfig {
    let rate = match layout {
        HomeLayout::Cinema => 29.,
        HomeLayout::Shelves => 34.,
        HomeLayout::Wall => 39.,
        HomeLayout::Compact => 48.,
        HomeLayout::Dock => 27.,
        HomeLayout::Showcase => 31.,
        HomeLayout::Crossbar => 36.,
        HomeLayout::Tiles => 43.,
        _ => 32.,
    };
    SpringConfig::new(rate * rate, 2. * rate, 1.)
}

pub fn emphasis(layout: HomeLayout, active: bool) -> SpringAnimation<f32> {
    SpringAnimation::new(travel(layout))
        .to(if active { 1. } else { 0. })
        .with_epsilon(0.005)
}

fn wash(angle: f32, start: Hsla, end: Hsla) -> gpui_kit::Background {
    linear_gradient(
        angle,
        linear_color_stop(start, 0.),
        linear_color_stop(end, 1.),
    )
}

/// Sun, waterline and paper silhouettes. The same small print scales from a
/// list thumbnail to the stage, with less detail at thumbnail sizes.
fn print(c: Colors, title: &str, layout: HomeLayout, stage: bool) -> Div {
    let seed = title
        .bytes()
        .take(96)
        .fold(17u32, |v, b| v.wrapping_mul(31).wrapping_add(u32::from(b)));
    let plate = (seed / 12) % 4;
    let tone = match seed % 6 {
        0 => c.primary,
        1 => c.magenta,
        2 => c.blue,
        3 => c.green,
        4 => c.red,
        _ => c.yellow,
    };
    let dusk = if seed % 2 == 0 { c.blue } else { c.magenta };
    let sky = c.popover.blend(dusk.opacity(0.37));
    let haze = c.popover.blend(tone.opacity(0.84));
    let ridge = c.background.blend(tone.opacity(0.36));
    let sun = c.foreground.blend(c.yellow.opacity(0.4));
    let x = if stage {
        match layout {
            HomeLayout::Dock => 0.50,
            HomeLayout::Compact => 0.84,
            HomeLayout::Wall => 0.25,
            HomeLayout::Tiles => 0.28,
            HomeLayout::Showcase => 0.82,
            HomeLayout::Cinema => 0.73,
            HomeLayout::Crossbar => 0.88,
            _ => 0.67,
        }
    } else {
        0.26 + (seed % 41) as f32 * 0.012
    };
    let horizon = if plate == 2 && !stage {
        0.59
    } else if stage && layout == HomeLayout::Showcase {
        0.63
    } else {
        0.48
    };
    div()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .bg(linear_gradient(
            170.,
            linear_color_stop(sky, 0.),
            linear_color_stop(haze, horizon + 0.08),
        ))
        .child(
            canvas(
                |_, _, _| {},
                move |b, _, window, _| {
                    let (w, h) = (b.size.width, b.size.height);
                    let u = w.min(h);
                    if u <= px(0.) {
                        return;
                    }
                    if plate == 1 || plate == 3 {
                        night_print(b, window, x, [sky, ridge, sun, c.background], plate == 3);
                        return;
                    }
                    let y = h * horizon;
                    let radius = u
                        * (if stage {
                            0.123
                        } else {
                            0.135 + (seed % 7) as f32 * 0.012
                        });
                    let center = b.origin + point(w * x, y - radius * 0.63);
                    for (scale, alpha) in [(1.32, 0.15), (1., 0.94)] {
                        let r = radius * scale;
                        window.paint_quad(
                            fill(
                                Bounds::new(center - point(r, r), size(r * 2., r * 2.)),
                                sun.opacity(alpha),
                            )
                            .corner_radii(r),
                        );
                    }
                    let surface = Bounds::new(b.origin + point(px(0.), y), size(w, h - y));
                    window.paint_quad(fill(surface, wash(180., ridge, c.background)));
                    if u > px(48.) {
                        for i in 0..4 {
                            let dx = radius * (1.24 - 0.25 * i as f32);
                            let edge = point(w * x - dx * 0.5, y + u * (0.018 + 0.032 * i as f32));
                            window.paint_quad(fill(
                                Bounds::new(b.origin + edge, size(dx, u * 0.012)),
                                sun.opacity(0.58 - 0.12 * i as f32),
                            ));
                        }
                    }
                    if plate == 2 && u > px(48.) {
                        // Break up the silhouette with towers, mirrored across the waterline.
                        for i in 0..5 {
                            let a = if x > 0.5 { 0. } else { 0.48 };
                            let tower =
                                u * (0.12 + 0.064 * ((seed.rotate_right(i * 3)) % 6) as f32);
                            let edge = point(w * (a + 0.102 * i as f32), y - tower);
                            window.paint_quad(fill(
                                Bounds::new(b.origin + edge, size(w * 0.09, tower * 1.64)),
                                wash(180., sky, ridge),
                            ));
                        }
                    }
                    for (i, edge) in [0., 1.].into_iter().enumerate() {
                        let near = (i == 1) == (x > 0.5);
                        let r = w * if near { 0.55 } else { 0.72 };
                        let offset = if plate == 2 {
                            0.13
                        } else if near {
                            0.04
                        } else {
                            -0.12
                        };
                        let start = b.origin + point(w * edge - r, y + u * offset);
                        window.paint_quad(
                            fill(
                                Bounds::new(start, size(r * 2., r * 2.)),
                                wash(180., if near { c.popover } else { ridge }, c.background),
                            )
                            .corner_radii(r),
                        );
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
}

/// Two cooler silhouettes. A banded planet or a receding arcade, painted
/// into the same clipped canvas. Only the star field is omitted on tiny art.
fn night_print(
    b: Bounds<gpui_kit::Pixels>,
    window: &mut gpui_kit::Window,
    x: f32,
    inks: [Hsla; 4],
    arcade: bool,
) {
    let [sky, ridge, light, base] = inks;
    let (w, h) = (b.size.width, b.size.height);
    let u = w.min(h);
    let center = b.origin + point(w * x, h * 0.43);
    if arcade {
        for i in 0..4 {
            let r = u * (0.49 - 0.102 * i as f32);
            let tint = if i == 3 {
                light
            } else {
                ridge.blend(light.opacity(0.13 * i as f32))
            };
            window.paint_quad(
                fill(
                    Bounds::new(center - point(r, r), size(r * 2., h + r * 2.)),
                    wash(180., tint, base),
                )
                .corner_radii(r),
            );
        }
    } else {
        if u > px(48.) {
            for (x, y) in [
                (0.09, 0.3),
                (0.28, 0.1),
                (0.74, 0.18),
                (0.54, 0.21),
                (0.86, 0.1),
                (0.22, 0.48),
                (0.92, 0.46),
            ] {
                let r = (u * 0.006).min(px(3.));
                window.paint_quad(
                    fill(
                        Bounds::new(b.origin + point(w * x, h * y), size(r * 2., r * 2.)),
                        light.opacity(0.74),
                    )
                    .corner_radii(r),
                );
            }
        }
        let r = u * 0.286;
        window.paint_quad(
            fill(
                Bounds::new(center - point(r, r), size(r * 2., r * 2.)),
                wash(151., light, sky),
            )
            .corner_radii(r),
        );
        for (y, alpha) in [(0.11, 0.74), (0.23, 0.37)] {
            window.paint_quad(
                fill(
                    Bounds::new(center + point(-r * 1.45, r * y), size(r * 2.9, r * 0.052)),
                    light.opacity(alpha),
                )
                .corner_radii(r * 0.03),
            );
        }
    }
    let start = h * 0.64;
    window.paint_quad(fill(
        Bounds::new(b.origin + point(px(0.), start), size(w, h - start)),
        wash(180., ridge, base),
    ));
}
pub fn horizon(c: Colors, title: &str, layout: HomeLayout) -> Div {
    print(c, title, layout, true)
}

pub fn cover(c: Colors, title: &str, layout: HomeLayout, w: f32, h: f32) -> Div {
    let caption = w >= 4.75 && h >= 4.0 && layout != HomeLayout::Compact;
    let art = print(c, title, layout, false);
    if !caption {
        return art;
    }
    let font = (w * 0.115).clamp(0.85, 1.16).min(h * 0.19);
    let inset = (w * 0.075).clamp(0.35, 1.);
    art.child(
        div()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .h(relative(0.4))
            .bg(linear_gradient(
                180.,
                linear_color_stop(c.background.opacity(0.), 0.),
                linear_color_stop(c.background, 0.8),
            )),
    )
    .child(
        div()
            .absolute()
            .bottom(rems(inset * 0.88))
            .left(rems(inset))
            .right(rems(inset))
            .font_bold()
            .text_size(rems(font))
            .text_color(c.foreground)
            .truncate()
            .child(SharedString::from(title.to_owned())),
    )
}
/// A single thumb follows the controller. Its counter updates on the
/// input frame, even if the spring reverses before settling.
pub fn position(index: usize, count: usize, c: Colors) -> Div {
    let index = index.min(count.saturating_sub(1));
    let target = index as f32 / count.saturating_sub(1).max(1) as f32;
    h_flex()
        .flex_none()
        .items_center()
        .gap_2()
        .rounded_full()
        .bg(c.background.opacity(0.82))
        .px_2()
        .text_sm()
        .font_semibold()
        .text_color(c.foreground.opacity(0.9))
        .child(format!("{} / {count}", index.saturating_add(1).min(count)))
        .child(
            div()
                .relative()
                .rounded_full()
                .w(rems(5.))
                .h(px(4.))
                .bg(c.foreground.opacity(0.18))
                .child(
                    div()
                        .absolute()
                        .h_full()
                        .rounded_full()
                        .bg(c.ring)
                        .w(rems(1.))
                        .debug_selector(|| "bp-home-thumb".into())
                        .with_spring(
                            "bp-home-position",
                            SpringAnimation::new(travel(HomeLayout::Shelves)).to(target),
                            |d, p| d.left(rems(4. * p.clamp(0., 1.))),
                        ),
                ),
        )
}

/// Compact position feedback for the active shelf in Shelves and Wall.
pub fn shelf_heading(
    icon: IconName,
    tint: Option<Hsla>,
    title: SharedString,
    count: usize,
    current: Option<usize>,
    selection: Option<SharedString>,
    c: Colors,
) -> Div {
    let active = current.is_some();
    let fg = c.foreground.opacity(if active { 1.0 } else { 0.6 });
    let ic_fg = tint.map_or(fg, |color| color.opacity(if active { 1. } else { 0.65 }));
    h_flex()
        .gap_2()
        .items_center()
        .text_xl()
        .min_w_0()
        .child(Icon::new(icon).small().text_color(ic_fg))
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_bold()
                .text_color(fg)
                .child(title),
        )
        .when_some(selection, |d, name| {
            d.child(div().h(rems(1.)).w(px(1.)).bg(c.border)).child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_lg()
                    .font_semibold()
                    .text_color(c.foreground)
                    .child(name),
            )
        })
        .when_some(current.filter(|_| count > 1), |d, ix| {
            d.child(div().flex_1()).child(position(ix, count, c))
        })
        .when(!active && count > 0, |d| {
            d.child(
                div()
                    .flex_none()
                    .text_sm()
                    .text_color(c.muted_foreground)
                    .child(count.to_string()),
            )
        })
}

/// Brushed edge and shadow behind a row, outside the individual hit targets.
pub fn ledge(c: Colors, gutter: f32, active: bool) -> Div {
    let lip = if active { c.ring } else { c.foreground };
    div()
        .absolute()
        .left(rems(gutter))
        .right(rems(gutter))
        .bottom_0()
        .h(rems(0.52))
        .border_t_1()
        .border_color(lip.opacity(if active { 0.62 } else { 0.25 }))
        .bg(wash(
            180.,
            c.popover.opacity(0.96),
            c.background.opacity(0.04),
        ))
        .child(
            div()
                .absolute()
                .bottom(relative(1.))
                .w_full()
                .h(rems(1.6))
                .bg(wash(0., lip.opacity(0.12), lip.opacity(0.))),
        )
}

/// The wall indexes the current line at the edge of the display. A bounded
/// column of ticks avoids a second scrolling list for very large collections.
pub fn ruler(c: Colors, index: usize, count: usize, cols: usize) -> Div {
    let lines = count.div_ceil(cols.max(1)).max(1);
    let progress = (index / cols.max(1)) as f32 / lines.saturating_sub(1).max(1) as f32;
    div()
        .absolute()
        .top(rems(3.4))
        .bottom(rems(1.2))
        .left(rems(0.82))
        .w(rems(0.21))
        .rounded_full()
        .bg(c.foreground.opacity(0.20))
        .child(
            div()
                .absolute()
                .w_full()
                .h(relative(0.12))
                .rounded_full()
                .bg(c.ring)
                .with_spring(
                    "bp-wall-ruler",
                    SpringAnimation::new(travel(HomeLayout::Wall)).to(progress),
                    |el, t| el.top(relative(0.88 * t.clamp(0., 1.))),
                ),
        )
}

/// A three-row locator for the active row and its neighbours. Map at most three
/// lines, even with tens of thousands of entries.
pub fn mosaic(c: Colors, index: usize, count: usize, cols: usize) -> Div {
    let cols = cols.max(1);
    let rows = count.div_ceil(cols).min(3);
    let start = (index / cols)
        .saturating_sub(1)
        .min(count.div_ceil(cols).saturating_sub(rows))
        * cols;
    let pitch = 0.51;
    div()
        .relative()
        .flex_none()
        .h(rems(rows as f32 * pitch))
        .w(rems(cols as f32 * pitch))
        .children((start..(start + rows * cols).min(count)).map(|i| {
            div()
                .absolute()
                .top(rems(((i - start) / cols) as f32 * pitch))
                .left(rems((i % cols) as f32 * pitch))
                .size(rems(0.37))
                .rounded(px(1.))
                .bg(if index == i {
                    c.ring
                } else {
                    c.foreground.opacity(0.35)
                })
        }))
}

pub fn caption(c: Colors, title: &str) -> Div {
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .px_2()
        .pt_3()
        .pb_2()
        .bg(wash(180., c.background.opacity(0.28), c.background))
        .child(
            div()
                .font_bold()
                .text_sm()
                .text_color(c.foreground)
                .truncate()
                .child(SharedString::from(title.to_owned())),
        )
}

/// A short, anchored band reflects the width of the selected slide.
/// Contrast only behind the compact metadata, independent of cover brightness.
pub fn detail_scrim(c: Colors) -> Div {
    div()
        .absolute()
        .top(rems(-0.55))
        .bottom(rems(-0.55))
        .left(rems(-0.72))
        .right_0()
        .rounded(c.radius)
        .bg(wash(
            90.,
            c.background.opacity(0.90),
            c.background.opacity(0.58),
        ))
}

pub fn spot(c: Colors) -> Div {
    div()
        .absolute()
        .inset_0()
        .border_b_2()
        .border_color(c.ring)
        .bg(wash(0., c.ring.opacity(0.31), c.ring.opacity(0.)))
}

pub fn axis(c: Colors, rail: bool) -> Div {
    div()
        .absolute()
        .inset_0()
        .child(
            div()
                .absolute()
                .left(relative(0.5))
                .top_0()
                .bottom_0()
                .w(px(2.))
                .bg(wash(
                    180.,
                    c.ring.opacity(if rail { 0.28 } else { 0.90 }),
                    c.ring.opacity(0.),
                )),
        )
        .child(
            div()
                .absolute()
                .left(relative(0.5))
                .right_0()
                .top(relative(0.5))
                .h(px(2.))
                .bg(wash(
                    90.,
                    c.ring.opacity(if rail { 0.30 } else { 0.94 }),
                    c.ring.opacity(0.2),
                )),
        )
        .child(
            div()
                .absolute()
                .right_0()
                .top(relative(0.5))
                .size(rems(0.48))
                .mt(rems(-0.20))
                .rounded_full()
                .bg(c.ring),
        )
}

/// Make adjacent cells read as one continuous strip of film.
pub fn film(c: Colors) -> Div {
    div()
        .absolute()
        .inset_0()
        .bg(wash(
            180.,
            c.background.opacity(0.32),
            c.background.opacity(0.96),
        ))
        .child(
            canvas(
                |_, _, _| {},
                move |b, _, window, _| {
                    let w = b.size.width;
                    let unit = b.size.height * 0.024;
                    if unit <= px(0.) {
                        return;
                    }
                    let gap = (unit * 4.6).max(w / 72.);
                    for i in 0..72 {
                        let x = gap * (i as f32 + 0.5);
                        if x >= w {
                            break;
                        }
                        window.paint_quad(
                            fill(
                                Bounds::new(
                                    b.origin + point(x, b.size.height - unit * 1.4),
                                    size(unit * 1.88, unit),
                                ),
                                c.foreground.opacity(0.22),
                            )
                            .corner_radii(unit * 0.24),
                        );
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
}

pub fn index_card(c: Colors, index: usize, count: usize) -> Div {
    h_flex()
        .px_2()
        .py_1()
        .rounded(c.radius)
        .bg(c.background.opacity(0.84))
        .gap_2()
        .items_center()
        .flex_none()
        .child(
            div()
                .font_bold()
                .text_size(rems(1.42))
                .text_color(c.foreground)
                .child(format!("{:02}", index.saturating_add(1))),
        )
        .child(div().w(rems(2.75)).h(px(2.)).bg(c.ring))
        .child(
            div()
                .font_semibold()
                .text_sm()
                .text_color(c.muted_foreground)
                .child(format!("{count:02}")),
        )
}

pub fn spring_scroll_y(
    spring: gpui_kit::SpringConfig,
    id: &'static str,
    target: f32,
    top_fn: impl Fn(f32) -> f32 + 'static,
    inner: Div,
) -> AnyElement {
    inner
        .with_spring(
            id,
            SpringAnimation::new(spring).to(target),
            move |el, v: f32| el.top(rems(top_fn(v))),
        )
        .into_any_element()
}

/// The on-screen keyboard owns selection while the query is being edited.
pub fn no_results(
    c: Colors,
    metrics: crate::layout::Metrics,
    osk_height: f32,
    title: Option<SharedString>,
    query: Option<String>,
    clear: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> AnyElement {
    let label = t("bigpicture.osk.clear");

    v_flex()
        .size_full()
        .pb(rems(osk_height))
        .items_center()
        .justify_center()
        .gap_2()
        .overflow_hidden()
        .child(
            div()
                .max_w(rems(metrics.width * 0.8))
                .truncate()
                .text_color(c.muted_foreground)
                .children(title),
        )
        .child(
            div()
                .max_w(rems(metrics.width * 0.84))
                .truncate()
                .font_semibold()
                .text_lg()
                .text_color(c.foreground)
                .child(t("bigpicture.library.empty")),
        )
        .when(query.is_some(), |d| {
            d.child(
                h_flex()
                    .id("bp-clear-no-results")
                    .debug_selector(|| "bp-clear-no-results".into())
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .cursor_pointer()
                    .items_center()
                    .gap_2()
                    .rounded_full()
                    .px_4()
                    .py_2()
                    .bg(c.primary)
                    .text_color(c.primary_foreground)
                    .font_bold()
                    .child(label)
                    .child(
                        div()
                            .max_w(rems(metrics.width * 0.45))
                            .truncate()
                            .child(query.unwrap_or_default()),
                    )
                    .on_click(clear),
            )
        })
        .into_any_element()
}
