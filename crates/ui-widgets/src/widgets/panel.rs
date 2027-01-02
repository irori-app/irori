//! Layout is derived from the measured content area. Additional rows scroll
//! independently and never replace the native virtual collection.
use super::*;
use crate::host::components::GameCover;
use crate::host::settings::CoverShape;
use data::{Live, Reading};
use gpui_kit::component::{Icon, Sizable as _};

#[derive(IntoElement)]
struct Dashboard(View);
pub fn render(view: View, _: &mut Window, _: &mut App) -> AnyElement {
    div()
        .id(SharedString::from(format!("dashboard-{:?}", view.1)))
        .w_full()
        .min_h_0()
        .flex_shrink_0()
        .child(Dashboard(view))
        .into_any_element()
}
mod bound;
mod cinema;
mod navigation;
mod visuals;
use visuals::Skin;
fn columns(width: f32) -> usize {
    ((width + 0.5) / 12.).floor().clamp(1., 8.) as usize
}
fn layout(panel: &Panel, width: f32) -> Vec<f32> {
    let n = columns(width);
    let unit = (width + 0.5) / n as f32;
    panel
        .tiles
        .iter()
        .map(|t| unit * n.min(t.span as usize) as f32 - 0.51)
        .collect()
}
impl RenderOnce for Dashboard {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let (all, zone, game) = self.0;
        let size = crate::host::style::visible_size(w);
        let width = w.use_keyed_state("widget-width", cx, |w, _| {
            (size.width / w.rem_size() - 18.).max(12.)
        });
        let multi = [Zone::Top, Zone::Banner, Zone::Bottom]
            .into_iter()
            .filter(|&z| all.in_zone(z))
            .count()
            > 1;
        let panel_rev = crate::host::pack_theme::scene::dashboard_revision(cx);
        let (p, page_rev, tabs) =
            navigation::page(all, panel_rev, zone, *width.read(cx) > 26., w, cx);
        let state = w.use_keyed_state(
            SharedString::from(format!(
                "desktop-widget-state-{zone:?}-{panel_rev}-{page_rev}"
            )),
            cx,
            |_, cx| Live::attach(p.clone(), cx),
        );
        let any_game_running = crate::host::models(cx)
            .statuses
            .read(cx)
            .playing()
            .next()
            .is_some();
        if w.is_visible() && w.is_window_active() && !any_game_running {
            let auto = !crate::host::style::reduce_motion(cx)
                && p.tiles.iter().any(|t| {
                    t.layout.motion
                        && t.parts
                            .iter()
                            .any(|v| matches!(v.source, Source::Slideshow | Source::Latest))
                });
            if auto
                || p.tiles.iter().flat_map(|t| &t.parts).any(|v| {
                    v.source == Source::Clock
                        || v.source == Source::Decor && v.value.contains("{time}")
                })
            {
                state.update(cx, |s, cx| s.tick(auto, cx));
            }
        }
        let space = *width.read(cx);
        let space = if tabs.is_some() && p.desk.vertical && space > 26. {
            space - 7.
        } else {
            space
        };
        let vertical = p.desk.vertical && *width.read(cx) > 26.;
        let measure = gpui_kit::canvas(
            move |bounds, w, cx| {
                let actual = (bounds.size.width / w.rem_size() - 1.).max(1.);
                if (actual - *width.read(cx)).abs() > 0.1 {
                    width.update(cx, |old, cx| {
                        *old = actual;
                        cx.notify()
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .size_full();
        let h = (size.height / w.rem_size() * 0.33).clamp(6., 8.5);
        if p.desk.presentation() == Presentation::Cinema
            && zone == Zone::Top
            && tabs.is_none()
            && let Some(hero) = cinema::hero(&p, game.as_ref(), &state, space, w, cx)
        {
            return hero.relative().flex_shrink_0().child(measure);
        }
        let insights = p.desk.presentation() == Presentation::Dashboard && !p.desk.grid;
        let mut row = h_flex().w_full().min_w_0().flex_wrap().gap(rems(0.5));
        let cols = columns(space).min(6);
        let grid = p.desk.grid.then(|| grid::place(&p.tiles, cols));
        let step = (space + 0.5) / cols as f32;
        if let Some(rects) = &grid {
            let total = rects.iter().map(|r| r.y + r.h).max().unwrap_or_default();
            row = row.relative().h(rems(total as f32 * (h + 0.5)));
        }
        let mut index = 0;
        let mut any = false;
        for (pos, (tile, mut span)) in p.tiles.iter().zip(layout(&p, space)).enumerate() {
            let style = tile
                .parts
                .first()
                .and_then(|p| p.binding.as_deref())
                .and_then(|b| p.desk.kit.as_ref()?.styles.get(&b.style));
            let styled = style.map(|s| {
                let mut t = tile.clone();
                t.layout.frame = s.frame;
                t.layout.fit = s.fit;
                t.finish = s.finish;
                t
            });
            let tile = styled.as_ref().unwrap_or(tile);
            let skin = Skin {
                layout: &tile.layout,
                desk: &p.desk,
                game: game.as_ref(),
                banner: zone == Zone::Banner,
            };

            let mut height = h;
            if insights && let [part] = tile.parts.as_slice() {
                if zone == Zone::Left {
                    height = match part.source {
                        Source::Clock | Source::Playtime => 4.75,
                        Source::Activity => 11.,
                        _ => h,
                    };
                }
                if zone == Zone::Bottom && p.tiles.len() == 2 && space >= 24. {
                    let unit = (space + 0.48)
                        / p.tiles
                            .iter()
                            .map(|t| f32::from(t.span))
                            .sum::<f32>()
                            .max(1.);
                    span = unit * f32::from(tile.span) - 0.52;
                    height = ((size.height / w.rem_size() - 10.) * 0.28 - 1.).clamp(6., 9.);
                }
            }
            let mut box_el = finish(tile, cx).w(rems(span.max(1.))).h(rems(height));
            if let Some(rects) = &grid {
                let r = rects[pos];
                span = (r.w as f32 * step - 0.51).max(1.);
                box_el = box_el
                    .absolute()
                    .left(rems(r.x as f32 * step))
                    .top(rems(r.y as f32 * (h + 0.5)))
                    .w(rems(span))
                    .h(rems(r.h as f32 * (h + 0.5) - 0.5));
            }
            let mut shown = false;
            for part in &tile.parts {
                let el = block(part, index, span, tile.parts.len(), &state, &skin, cx);
                index += 1;
                if let Some(el) = el {
                    shown = true;
                    box_el = box_el.child(el);
                }
            }
            if shown {
                row = row.child(box_el);
                any = true;
            }
        }
        let max =
            (f32::from(p.rows) * (h + 0.5)).min((size.height / w.rem_size() * 0.43).max(h + 0.5));
        let vh = size.height / w.rem_size();
        let max = match zone {
            Zone::Home => (vh - 15.).max(h),
            Zone::Left | Zone::Right if size.width / w.rem_size() >= 66. => (vh - 17.).max(h),
            Zone::Sidebar | Zone::Game => max.min(vh * 0.32),
            _ if multi => max.min(vh * 0.17),
            _ => max,
        };
        div()
            .w_full()
            .flex()
            .when(!vertical, |d| d.flex_col())
            .min_w_0()
            .flex_shrink_0()
            .relative()
            .child(measure)
            .children(tabs)
            .when(any, |v| {
                v.child(
                    div()
                        .id("widget-panel")
                        .min_w_0()
                        .when(vertical, |d| d.flex_1())
                        .max_h(rems(max))
                        .overflow_y_scroll()
                        .px_2()
                        .pb_2()
                        .child(row),
                )
            })
    }
}
fn meter(v: f32, cx: &App) -> Div {
    div()
        .h(rems(0.27))
        .w_full()
        .rounded_full()
        .overflow_hidden()
        .bg(cx.theme().foreground.opacity(0.09))
        .child(
            div()
                .h_full()
                .w(gpui_kit::relative(v.clamp(0., 1.)))
                .bg(cx.theme().primary),
        )
}
fn action(el: Div, id: String, label: SharedString, route: Route, cx: &App) -> AnyElement {
    let a = cx.theme().primary;
    el.id(SharedString::from(id))
        .keyboard_focusable(cx)
        .cursor_pointer()
        .aria_label(label)
        .role(gpui_kit::Role::Button)
        .hover(move |s| s.bg(a.opacity(0.1)))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            if route == Route::Stores {
                crate::host::hooks::manage::request_stores_tab("news", cx);
            }
            navigate(route.clone(), cx)
        })
        .into_any_element()
}
fn game_cards(
    r: &Reading,
    p: &Part,
    i: usize,
    width: f32,
    n: usize,
    skin: &Skin,
    cx: &mut App,
) -> Div {
    let strip = matches!(p.source, Source::Shelf | Source::Extension);
    let h = if n == 1 { 4.3 } else { 1.5 };
    let mut line = h_flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .w_full()
        .overflow_hidden();
    for (pos, g) in r
        .games
        .iter()
        .take(if strip {
            ((width - 1.) / (h * 0.75 + 0.5)).clamp(1., 6.) as usize
        } else {
            1
        })
        .enumerate()
    {
        let cover = images::cover(g.clone(), skin.desk, skin.layout.image)
            .height(rems(h))
            .width(rems(if strip {
                h * 0.75
            } else if n == 1 {
                4.6
            } else {
                1.5
            }))
            .shape(if strip {
                CoverShape::Portrait
            } else {
                CoverShape::Square
            })
            .animated_active(false);
        let el = h_flex()
            .min_w_0()
            .gap_2()
            .rounded_md()
            .child(
                div()
                    .flex_shrink_0()
                    .child(skin.frame(cover.into_any_element(), g, cx)),
            )
            .when(!strip, |d| {
                d.flex_1().child(
                    div()
                        .min_w_0()
                        .text_sm()
                        .font_semibold()
                        .truncate()
                        .child(g.title.clone()),
                )
            });
        line = line.child(action(
            el,
            format!("widget-game-{i}-{pos}"),
            g.title.clone().into(),
            Route::Game(g.id()),
            cx,
        ));
    }
    line
}
mod history;
use history::activity;
fn heading(p: &Part, i: usize, state: &Entity<Live>, insights: bool, cx: &App) -> Div {
    use Source::*;
    let title = if insights
        && p.source == Shelf
        && p.title.is_empty()
        && p.binding
            .as_ref()
            .and_then(|b| b.query.as_ref())
            .is_some_and(|q| q.order == Order::Minutes)
    {
        t("library.sort.dir.most_first")
    } else {
        caption(p)
    };
    let mut header = h_flex()
        .gap_1()
        .min_w_0()
        .w_full()
        .text_sm()
        .font_semibold()
        .child(
            Icon::new(p.source.icon())
                .small()
                .text_color(cx.theme().primary),
        )
        .child(div().flex_1().min_w_0().truncate().child(title.clone()));
    if matches!(p.source, Random | Rediscover | Slideshow | Latest) {
        let live = state.clone();
        let carousel = matches!(p.source, Slideshow | Latest);
        header = header.child(
            div()
                .id(("reroll", i))
                .px_1()
                .rounded_full()
                .cursor_pointer()
                .keyboard_focusable(cx)
                .aria_label(p.source.name())
                .role(gpui_kit::Role::Button)
                .text_color(cx.theme().primary)
                .child(Icon::new(gpui_kit::assets::IconName::RefreshCw).small())
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    if carousel {
                        live.update(cx, |s, cx| {
                            s.advance(i);
                            cx.notify()
                        })
                    } else {
                        data::reroll(&live, cx)
                    }
                }),
        );
    }
    header
}
struct Display {
    header: Div,
    el: Div,
    content: Option<Div>,
    present: bool,
    route: Option<Route>,
    value: String,
    subtitle: Option<String>,
    fraction: Option<f32>,
}
struct BoundContext<'a> {
    game: Option<&'a Arc<GameInfo>>,
    desk: &'a Desk,
    values: &'a [Reading],
    position: usize,
    reading: &'a Reading,
    loading: bool,
}
impl Display {
    fn bind(mut self, p: &Part, context: BoundContext<'_>, cx: &App) -> Self {
        use Source::*;
        let BoundContext {
            game,
            desk,
            values,
            position,
            reading: r,
            loading,
        } = context;
        let Self {
            present,
            route,
            value,
            subtitle,
            fraction,
            ..
        } = &mut self;
        if let Some(b) = p.binding.as_deref() {
            if !*present {
                let fallback = if loading {
                    &b.loading
                } else if r.missing {
                    &b.unavailable
                } else {
                    &b.empty
                };
                if !fallback.is_empty() {
                    *value = fallback.clone();
                    *present = true;
                    *route = None;
                }
            } else if (!b.format.is_empty() || b.bar)
                && !matches!(
                    p.source,
                    Pin | Random | Rediscover | Resume | Shelf | Extension
                )
            {
                let selected = if p.source == Slideshow {
                    r.games.get(position % r.games.len().max(1))
                } else {
                    game
                };
                let pct = selected.and_then(|g| {
                    if let Some(index) = r.index.as_ref() {
                        let entry = index.games.get(g.id().key_str().as_str())?;
                        return data::percentage(entry.unlocked, entry.total);
                    }
                    values.iter().find_map(|r| {
                        let pos = r.games.iter().position(|v| v.id() == g.id())?;
                        r.percent.get(pos).copied().flatten()
                    })
                });
                if !b.format.is_empty() {
                    *value = bound::format(&b.format, selected.map(Arc::as_ref), pct, r, desk, cx);
                    *subtitle = None;
                }
                if b.bar {
                    *fraction = pct.map(|v| f32::from(v) / 100.)
                }
            }
            if *present && b.click == Action::Stats {
                *route = Some(Route::Stats);
            }
        }

        self
    }
}
impl Display {
    fn show(self, p: &Part, i: usize, n: usize, loading: bool, cx: &App) -> Option<AnyElement> {
        use Source::*;
        let title = caption(p);
        let Self {
            mut header,
            mut el,
            content,
            present,
            route,
            mut value,
            subtitle,
            fraction,
        } = self;
        if !present && p.hide_empty {
            return None;
        }
        let compact = n > 1;
        if n == 3 {
            el = el.flex_row().items_center().justify_between();
            header = header.flex_1().min_w_0();
        }
        if !matches!(p.source, Picture | Decor | Media | Selection) || !p.title.is_empty() {
            el = el.child(header);
        }
        if !present && value.is_empty() {
            value = if loading && p.source != Text {
                t("settings.common.loading").to_string()
            } else {
                t("addons.widgets.empty").to_string()
            };
        }
        if !value.is_empty() {
            el = el.child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_semibold()
                    .when(compact || matches!(p.source, Text | News), |d| d.text_sm())
                    .when(!compact && !matches!(p.source, Text | News), |d| {
                        d.text_xl()
                    })
                    .child(value),
            );
        }
        if !compact {
            el = el
                .children(subtitle.map(|s| {
                    div()
                        .text_sm()
                        .truncate()
                        .text_color(cx.theme().muted_foreground)
                        .child(s)
                }))
                .children(fraction.map(|v| meter(v, cx)));
        }
        el = el.children(content);
        Some(if let Some(route) = route {
            action(el, format!("widget-{i}"), title, route, cx)
        } else {
            el.into_any_element()
        })
    }
}
fn sample_art(name: &str) -> Div {
    let sample = match name {
        "Summit" => 2,
        "Tide" => 1,
        _ => 0,
    };
    div()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .rounded_md()
        .child(art(sample))
}

fn collection_summary(r: &Reading, cx: &App) -> (String, Option<String>, Option<gpui_kit::Div>) {
    let value = r.metric.map(|n| n.to_string()).unwrap_or_default();
    let chart = (!r.series.is_empty()).then(|| bound::series(&r.series, cx));
    (value, r.caption.clone(), chart)
}

fn block(
    p: &Part,
    i: usize,
    width: f32,
    n: usize,
    state: &Entity<Live>,
    skin: &Skin,
    cx: &mut App,
) -> Option<AnyElement> {
    use Source::*;
    let empty = Reading::default();
    let live = state.read(cx);
    let animate = skin.layout.motion && !crate::host::style::reduce_motion(cx);
    let position = live.position(i, animate);
    let values = live.values.clone();
    let loaded = values.get(i);
    let r = loaded.unwrap_or(&empty);
    let binding = p.binding.as_deref();
    if binding.is_some_and(|b| {
        width < f32::from(b.min_rem) || (b.max_rem != 0 && width > f32::from(b.max_rem))
    }) {
        return None;
    }
    let localized = binding
        .and_then(|b| bound::label(b, skin.desk))
        .map(|title| Part { title, ..p.clone() });
    let p = localized.as_ref().unwrap_or(p);
    let selected = state.read(cx).selected.clone();
    let game = if binding.is_some_and(|b| b.follow) {
        selected.as_ref().or(skin.game)
    } else {
        skin.game
    };
    let dashboard = skin.desk.presentation() == Presentation::Dashboard;
    let mut header = heading(p, i, state, dashboard, cx);
    let mut el = v_flex()
        .w_full()
        .min_w_0()
        .min_h_0()
        .flex_1()
        .gap_1()
        .overflow_hidden()
        .justify_center()
        .rounded_md();
    let mut route = None;
    let mut value = String::new();
    let mut subtitle = None;
    let mut fraction = None;
    let mut present = true;
    let mut content = None;
    match p.source {
        Music => return live_tools::music(p, i, skin.desk.shelf.console, width, cx),
        Friends => return live_tools::friends(p, i, state, cx),
        Pin | Random | Rediscover | Resume | Shelf | Extension => {
            present = !r.games.is_empty();
            if let Some(b) = binding {
                if b.series {
                    (value, subtitle, content) = collection_summary(r, cx);
                    present = !value.is_empty() || subtitle.is_some() || content.is_some();
                } else if present {
                    content = Some(bound::items(b, r, i, width, state, skin, cx))
                }
            } else if present {
                content = Some(game_cards(r, p, i, width, n, skin, cx));
            }
        }
        Picture | Selection | Slideshow => {
            let item = bound::picture(p, game, r, position);
            if let Some(g) = item {
                route = Some(Route::Game(g.id()));
                if p.source != Picture {
                    value = g.title.clone();
                    subtitle = Some(skin.description(g, cx));
                }
                if p.value != "text" {
                    content = Some(skin.picture(g, width, n, p, cx));
                }
            } else if p.source == Picture {
                content = Some(sample_art(&p.value));
            } else {
                present = false
            }
        }
        Latest => {
            if let Some(b) = r.latest.get(position % r.latest.len().max(1)) {
                route = Some(Route::Game(b.game.id()));
                value = b.name.clone();
                subtitle = Some(format!("{} · {}", b.detail, b.game.title));
                fraction = Some(b.fraction);
                if b.icon.starts_with("https://")
                    && let Some(icon) = crate::host::components::art_img(&b.icon, 64, true, cx)
                {
                    header = header.child(icon.size(rems(1.5)).object_fit(ObjectFit::Contain));
                }
            } else {
                present = false
            }
        }
        Media => {
            content = bound::media_image(p, r, skin, cx);
            present = content.is_some();
        }
        Decor => {
            if p.value == "—" {
                content = Some(meter(1., cx));
            } else {
                el = visuals::gradient(el, cx).px_2();
                value = p
                    .value
                    .replace("{time}", &widget_time())
                    .replace(
                        "{date}",
                        &chrono::Local::now().format("%d/%m/%Y").to_string(),
                    )
                    .replace("{game}", skin.game.map_or("", |g| g.title.as_str()));
            }
        }
        Playtime | Count => {
            value = if p.source == Count {
                r.count.to_string()
            } else {
                crate::host::format::playtime(r.minutes)
            };
            route = Some(Route::Stats);
            present = r.count != 0;
        }
        Text => {
            value = p.value.clone();
            present = !value.is_empty();
        }

        Clock => value = widget_time(),
        Activity => {
            value = r.activity.iter().sum::<usize>().to_string();
            present = r.activity.iter().any(|&v| v > 0);
            route = Some(Route::Stats);
            if n == 1 {
                content = Some(activity(
                    i,
                    &r.activity,
                    skin.desk.presentation() == Presentation::Dashboard,
                    cx,
                ));
            }
        }
        Achievements | Retro => {
            present = r.unlocked > 0 || r.total > 0;
            value = if p.source == Retro {
                format!("{} · {}", r.unlocked, r.points)
            } else {
                format!("{} / {}", r.unlocked, r.total)
            };
            subtitle = r.recent.as_ref().map(|(_, label)| label.clone());
            fraction = (r.total > 0).then(|| r.unlocked as f32 / r.total as f32);
            route = Some(Route::Stats);
        }
        Downloads => {
            (value, subtitle, fraction, present) = bound::downloads(cx);
            route = Some(Route::Downloads);
        }
        News => {
            present = r.headline.is_some();
            if let Some((s, text)) = &r.headline {
                value = text.clone();
                subtitle = Some(s.clone());
            }
            route = Some(Route::Stores);
        }
    }
    let result = Display {
        header,
        el,
        content,
        present,
        route,
        value,
        subtitle,
        fraction,
    };
    result
        .bind(
            p,
            BoundContext {
                game,
                desk: skin.desk,
                values: &values,
                position,
                reading: r,
                loading: loaded.is_none(),
            },
            cx,
        )
        .show(p, i, n, loaded.is_none(), cx)
}
#[cfg(test)]
mod tests;

/// One tile in the paged desktop layout. Preserve the projection's original
/// part indices even when the user moves the widget to another page.
pub(super) fn embedded(
    state: &Entity<Live>,
    tile: &Tile,
    skin_desk: &Desk,
    game: Option<&Arc<GameInfo>>,
    start: usize,
    (width, radius): (f32, gpui_kit::Pixels),
    cx: &mut App,
) -> Div {
    let skin = Skin {
        layout: &tile.layout,
        desk: skin_desk,
        game,
        banner: false,
    };
    if skin_desk.presentation() == Presentation::Dashboard
        && tile.parts.len() == 1
        && tile.layout.fit == Fit::Cover
        && let Some(banner) = visuals::dashboard_banner(
            &tile.parts[0],
            start,
            state,
            game,
            radius,
            width >= 18. && skin_desk.shelf.console.is_some_and(|s| s.resume_icon),
            cx,
        )
    {
        return banner;
    }
    let mut content = finish(tile, cx).size_full().justify_center();
    for (i, p) in tile.parts.iter().enumerate() {
        if let Some(el) = block(p, start + i, width, tile.parts.len(), state, &skin, cx) {
            content = content.child(el)
        }
    }
    content
}
