//! Shared desktop game imagery. No file I/O, extra caches or tasks in the view.
use super::*;
use crate::host::components::{GameCover, art_img};
use irori_packs::desktop::ImageSpec;
pub fn instance(
    id: &str,
    slot: &str,
    game: &Arc<GameInfo>,
    size: (f32, f32),
    selected: bool,
    cx: &App,
) -> Option<AnyElement> {
    let panel = crate::host::pack_theme::scene::dashboard(cx)?;
    let name = panel.desk.kit.as_ref()?.components.get(id)?;
    let draw = crate::host::hooks::addons::hook(cx, |h| h.named_card)?;
    let spec = ImageSpec::for_slot(&panel.desk.images, slot, Some(name), None);
    draw(game, name, size, (false, selected), Some(spec), cx)
}

pub fn resolve(cx: &App, slot: &str, recipe: Option<&str>) -> ImageSpec {
    crate::host::pack_theme::scene::dashboard(cx).map_or_else(ImageSpec::default, |p| {
        ImageSpec::for_slot(&p.desk.images, slot, recipe, None)
    })
}

fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|s| s.chars().next())
        .take(2)
        .flat_map(char::to_uppercase)
        .take(2)
        .collect()
}

// Remote references may only use an already available original. The existing
// thumbnail pipeline probes that local file off the UI thread.
pub(super) fn icon_path(game: &GameInfo) -> Option<std::borrow::Cow<'_, str>> {
    let value = game
        .art_icon
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or(game.program_icon.as_deref())?
        .trim();
    if value.starts_with("https://") || value.starts_with("http://") {
        let path = crate::host::Paths::try_get()?.art_original(value);
        return Some(path.to_string_lossy().into_owned().into());
    }
    (value.starts_with("file:///")
        || value.starts_with("~/")
        || std::path::Path::new(value).is_absolute())
    .then(|| value.into())
}

pub fn render(game: &GameInfo, spec: ImageSpec, (w, h): (f32, f32), cx: &mut App) -> Div {
    render_rounded(game, spec, (w, h), gpui_kit::Pixels::ZERO, cx)
}

pub(crate) fn render_rounded(
    game: &GameInfo,
    spec: ImageSpec,
    (w, h): (f32, f32),
    radius: gpui_kit::Pixels,
    cx: &mut App,
) -> Div {
    let icon = spec.source == GameImage::Icon;
    let image = match spec.source {
        GameImage::Icon => icon_path(game).and_then(|s| art_img(&s, 128, true, cx)),
        GameImage::Text => None,
        GameImage::Logo => game
            .art_logo
            .as_deref()
            .and_then(|s| art_img(s, 320, true, cx)),
        source => match source {
            GameImage::Banner => game.wide_cover_art(),
            GameImage::Square => game.art_square.as_deref().or_else(|| game.cover_art()),
            _ => game.cover_art(),
        }
        .and_then(|s| art_img(s, if w < 8. { 192 } else { 480 }, false, cx)),
    };
    let fallback = icon && image.is_none() && spec.cover_fallback;
    let image = image.or_else(|| {
        if fallback {
            game.cover_art().and_then(|s| art_img(s, 192, false, cx))
        } else {
            None
        }
    });
    let small = icon && !fallback;
    let mut base = v_flex()
        .relative()
        .w(rems(w))
        .h(rems(h))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(radius)
        .overflow_hidden()
        .when(
            !spec.transparent || !(icon || spec.source == GameImage::Logo),
            |d| d.bg(cx.theme().muted),
        );
    let caption = |text: String| {
        div()
            .w_full()
            .px_1()
            .text_center()
            .text_sm()
            .truncate()
            .child(text)
    };
    if let Some(pic) = image {
        let show = small && spec.title && h >= 3. && w >= 3.;
        let side = w.min(if show { h - 1.35 } else { h })
            * match spec.size {
                IconScale::Small => 0.46,
                IconScale::Medium => 0.68,
                IconScale::Large => 0.9,
            };
        let pic = if small {
            pic.size(rems(side)).object_fit(ObjectFit::Contain)
        } else if spec.source == GameImage::Logo {
            pic.size_full().object_fit(ObjectFit::Contain)
        } else {
            pic.size_full().object_fit(ObjectFit::Cover).rounded(radius)
        };
        base = base
            .child(pic)
            .when(show, |d| d.child(caption(game.title.clone())));
    } else if icon || w < 3. {
        let short = initials(&game.title);
        base = base.child(
            div()
                .text_size(rems((w.min(h) * 0.35).clamp(0.65, 1.8)))
                .font_bold()
                .when_else(
                    short.is_empty(),
                    |d| {
                        d.child(gpui_kit::component::Icon::new(
                            gpui_kit::assets::IconName::Gamepad2,
                        ))
                    },
                    |d| d.child(short),
                ),
        );
        if spec.title && h >= 3. && w >= 3. {
            base = base.child(caption(game.title.clone()))
        }
    } else {
        base = base.child(caption(game.title.clone()));
    }
    base
}

pub fn cover(game: Arc<GameInfo>, desk: &Desk, local: Option<GameImage>) -> GameCover {
    GameCover::new(game).image(ImageSpec::for_slot(&desk.images, "widgets", None, local))
}

pub fn sample(i: usize, spec: ImageSpec, h: f32, title: SharedString, wide: bool) -> Div {
    use gpui_kit::{assets::IconName as I, component::Icon};
    let d = v_flex()
        .h(rems(h))
        .relative()
        .rounded_md()
        .overflow_hidden()
        .items_center()
        .justify_center();
    match spec.source {
        GameImage::Icon => d.child(Icon::new([I::Gamepad2, I::Trophy, I::Clock][i % 3]).size(
            rems(
                h * match spec.size {
                    IconScale::Small => 0.4,
                    IconScale::Medium => 0.58,
                    IconScale::Large => 0.78,
                },
            ),
        )),
        GameImage::Text | GameImage::Logo => d.child(div().truncate().text_sm().child(title)),
        _ => d.child(
            img(crate::host::pack_theme::studio_art::sample(i % 3).image(
                if spec.source == GameImage::Cover {
                    false
                } else {
                    wide
                },
            ))
            .size_full()
            .object_fit(ObjectFit::Cover),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_titles_are_unicode_and_bounded() {
        assert_eq!(initials("  órbita   azul  2"), "ÓA");
        assert_eq!(initials("東京"), "東");
        assert_eq!(initials(""), "");
    }
}
