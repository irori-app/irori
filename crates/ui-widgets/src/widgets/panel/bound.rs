//! Author-defined game rows still use native, keyboard-accessible hit targets.
use super::*;

fn expand(pattern: &str, mut read: impl FnMut(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some((prefix, tail)) = rest.split_once('{') {
        let Some((name, next)) = tail.split_once('}') else {
            break;
        };
        out.push_str(prefix);
        if let Some(value) = read(name) {
            out.extend(value.chars().take(160))
        }
        rest = next;
        if out.len() >= 512 {
            break;
        }
    }
    out.push_str(rest);
    out.chars().take(256).collect()
}
pub(super) fn format(
    pattern: &str,
    g: Option<&GameInfo>,
    pct: Option<u16>,
    r: &Reading,
    desk: &Desk,
    cx: &App,
) -> String {
    let models = crate::host::models(cx);
    let lib = models.library.read(cx);
    expand(pattern, |field| {
        if let Some(k) = field.strip_prefix("param.") {
            return Some(desk.kit.as_ref()?.params.get(k)?.to_string());
        }
        match field {
            "count" => return Some(r.count.to_string()),
            "total_minutes" => return Some(r.minutes.to_string()),
            "achievements" => return Some(format!("{}%", pct?)),
            _ => (),
        }
        let g = g?;
        let id = g.id();
        Some(match field {
            "title" | "game" => g.title.clone(),
            "developer" => g.developer.clone()?,
            "publisher" => g.publisher.clone()?,
            "genre" => g.genres.first()?.clone(),
            "store" => crate::host::i18n::runner_name(&id.runner).to_string(),
            "year" => lib.snapshot.release_date(g)?.get(..4)?.to_owned(),
            "last_played" => lib.last_played(&id)?.get(..10)?.to_owned(),
            "minutes" => lib.playtime_minutes(&id).to_string(),
            "playtime" => crate::host::format::playtime(lib.playtime_minutes(&id)),
            "installation" => format!(
                "{:.0}%",
                models.statuses.read(cx).get(&id)?.progress?.percent?
            ),
            _ => return None,
        })
    })
}
pub(super) fn label(b: &Binding, desk: &Desk) -> Option<String> {
    let labels = desk.kit.as_ref()?.labels.get(&b.label)?;
    let lang = crate::host::i18n::language();
    labels
        .get(&lang)
        .or_else(|| labels.get(lang.split(['-', '_']).next()?))
        .or_else(|| labels.get("en"))
        .cloned()
}
pub(super) fn series(points: &[u16], cx: &App) -> Div {
    let max = f32::from(points.iter().copied().max().unwrap_or(1).max(1));
    h_flex()
        .w_full()
        .gap_1()
        .h(rems(2.8))
        .items_end()
        .children(points.iter().map(|v| {
            div()
                .flex_1()
                .rounded_sm()
                .bg(cx.theme().primary)
                .h(rems(2.8 * f32::from(*v) / max))
        }))
}
pub(super) fn pick(state: &Entity<Live>, game: &Arc<GameInfo>, cx: &mut App) {
    if state
        .read(cx)
        .selected
        .as_ref()
        .is_some_and(|g| g.id() == game.id())
    {
        return;
    }
    state.update(cx, |s, cx| {
        s.selected = Some(game.clone());
        cx.notify()
    })
}
pub(super) fn items(
    b: &Binding,
    r: &Reading,
    i: usize,
    width: f32,
    state: &Entity<Live>,
    skin: &Skin,
    cx: &mut App,
) -> Div {
    let mut line = h_flex().w_full().gap_1().min_w_0().overflow_hidden();
    let shown = r
        .games
        .len()
        .min(((width - 1.) / 3.5).floor().max(1.) as usize);
    let w = ((width - 1.) / shown.max(1) as f32 - 0.25).max(1.);
    let selected = state.read(cx).selected.as_ref().map(|g| g.id());
    let draw = addons::hook(cx, |h| h.named_card);
    let offset = state.read(cx).position(i, false);
    for (pos, g) in r
        .games
        .iter()
        .enumerate()
        .cycle()
        .skip(offset % r.games.len().max(1))
        .take(shown)
    {
        let active = selected.as_ref() == Some(&g.id());
        let pct = r.percent.get(pos).copied().flatten();
        let height = if b.format.is_empty() { 3.8 } else { 2.65 };
        let visual = draw
            .and_then(|draw| {
                draw(
                    g,
                    &b.template,
                    (w, height),
                    (active, active),
                    Some(irori_packs::desktop::ImageSpec::for_slot(
                        &skin.desk.images,
                        "widgets",
                        Some(&b.template),
                        skin.layout.image,
                    )),
                    cx,
                )
            })
            .unwrap_or_else(|| {
                let cover = images::cover(g.clone(), skin.desk, skin.layout.image)
                    .height(rems(height))
                    .width(rems(w))
                    .shape(CoverShape::Banner)
                    .animated_active(false);
                skin.frame(cover.into_any_element(), g, cx)
                    .into_any_element()
            });
        let mut card = v_flex()
            .w(rems(w))
            .min_w_0()
            .gap_1()
            .overflow_hidden()
            .rounded_md()
            .child(
                div()
                    .h(rems(height))
                    .w_full()
                    .overflow_hidden()
                    .child(visual),
            );
        if !b.format.is_empty() {
            card = card.child(div().text_sm().truncate().child(format(
                &b.format,
                Some(g),
                pct,
                r,
                skin.desk,
                cx,
            )))
        }
        if b.bar
            && let Some(pct) = pct
        {
            card = card.child(meter(f32::from(pct) / 100., cx))
        }
        let focus = b.focus;
        let click = b.click;
        let current = state.clone();
        let target = g.clone();
        let hover = current.clone();
        let preview = target.clone();
        let color = cx.theme().primary;
        line = line.child(
            card.id(SharedString::from(format!("bound-{i}-{pos}")))
                .keyboard_focusable(cx)
                .cursor_pointer()
                .aria_label(g.title.clone())
                .role(gpui_kit::Role::Button)
                .when(active, |d| d.bg(color.opacity(0.16)))
                .hover(move |s| s.bg(color.opacity(0.12)))
                .on_hover(move |over, _, cx| {
                    if focus && *over {
                        pick(&hover, &preview, cx)
                    }
                })
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    match click {
                        Action::Details => navigate(Route::Game(target.id()), cx),
                        Action::Stats => navigate(Route::Stats, cx),
                        Action::Inspect
                            if current
                                .read(cx)
                                .selected
                                .as_ref()
                                .is_some_and(|g| g.id() == target.id()) =>
                        {
                            navigate(Route::Game(target.id()), cx)
                        }
                        Action::Toggle
                            if current
                                .read(cx)
                                .selected
                                .as_ref()
                                .is_some_and(|g| g.id() == target.id()) =>
                        {
                            current.update(cx, |s, cx| {
                                s.selected = None;
                                cx.notify()
                            })
                        }
                        Action::Select | Action::Toggle | Action::Inspect => {
                            pick(&current, &target, cx)
                        }
                        Action::Next => current.update(cx, |s, cx| {
                            s.advance(i);
                            cx.notify()
                        }),
                    }
                }),
        );
    }
    line
}

pub(super) fn picture<'a>(
    p: &Part,
    game: Option<&'a Arc<GameInfo>>,
    r: &'a Reading,
    position: usize,
) -> Option<&'a Arc<GameInfo>> {
    use Source::*;
    match p.source {
        Selection => game,
        Slideshow => r.games.get(position % r.games.len().max(1)),
        _ => r.games.first(),
    }
}
pub(super) fn downloads(cx: &App) -> (String, Option<String>, Option<f32>, bool) {
    let mut fraction = None;
    let mut subtitle = None;

    let q = &crate::host::models(cx).downloads.read(cx).queue;
    let value = q.active.len().to_string();
    let present = !q.active.is_empty();
    if let Some(first) = q.active.first() {
        fraction = first
            .progress
            .as_ref()
            .and_then(|v| v.percent)
            .map(|v| v / 100.);
        if !crate::host::models(cx)
            .library
            .read(cx)
            .is_hidden(&first.id)
        {
            subtitle = Some(first.title.clone());
        }
    }
    (value, subtitle, fraction, present)
}
pub(super) fn media_image(p: &Part, r: &Reading, skin: &Skin, cx: &App) -> Option<Div> {
    if let Some(image) = r.graphic.as_ref() {
        Some(
            div()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .rounded_md()
                .child(img(image.clone()).size_full().object_fit(skin.fit())),
        )
    } else {
        media::path(
            &p.value,
            skin.layout.motion && !crate::host::style::reduce_motion(cx),
        )
        .map(|path| {
            div()
                .flex_1()
                .min_h_0()
                .rounded_md()
                .overflow_hidden()
                .child(img(path).size_full().object_fit(skin.fit()))
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fields_are_not_reinterpreted() {
        assert_eq!(
            expand("{title} · {year}", |k| (k == "title")
                .then(|| "{year}".to_string())),
            "{year} · "
        );
        assert_eq!(
            expand("x{a}{a}{a}", |_| Some("é".repeat(500)))
                .chars()
                .count(),
            256
        );
    }
}
