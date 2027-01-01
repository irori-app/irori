//! Shared compact artwork for native desktop views and real-game previews.
use gpui_kit::component::StyledExt as _;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, IntoElement, ObjectFit, ParentElement as _, Pixels, Rems, Styled as _,
    StyledImage as _, Window, div, rems,
};
use irori_core::{ArtSlotKind, GameInfo, GameOverrides};
use irori_ui::components::{ArtImage, art_image, art_logo_aspect, art_logo_image, physical_width};
use irori_ui::{UiColors, models};
use std::sync::Arc;

fn initials(title: &str) -> String {
    let mut s = title
        .split_whitespace()
        .filter_map(|word| word.chars().find(|c| c.is_alphanumeric()))
        .take(2)
        .flat_map(char::to_uppercase)
        .take(2)
        .collect::<String>();
    if s.is_empty() {
        s.push(title.trim().chars().next().unwrap_or('?'));
    }
    s
}

fn candidates<'a>(
    g: &'a GameInfo,
    original: Option<&'a str>,
    overrides: Option<&GameOverrides>,
    program: bool,
) -> impl Iterator<Item = (&'a str, ArtSlotKind)> {
    let allowed = |slot| !overrides.is_some_and(|o| o.is_art_cleared(slot));
    let icon = allowed(ArtSlotKind::Icon);
    [
        (icon, g.art_icon.as_deref(), ArtSlotKind::Icon),
        (icon, original, ArtSlotKind::Icon),
        (
            icon && program,
            g.program_icon.as_deref(),
            ArtSlotKind::Icon,
        ),
        (
            allowed(ArtSlotKind::Logo),
            g.art_logo.as_deref(),
            ArtSlotKind::Logo,
        ),
        // Steam and Epic may alias a landscape header to the square slot.
        (
            allowed(ArtSlotKind::Square)
                && (overrides.is_some_and(|o| o.art_square.is_some())
                    || (g.art_square != g.art_wide && g.art_square != g.art_background)),
            g.art_square.as_deref(),
            ArtSlotKind::Square,
        ),
    ]
    .into_iter()
    .filter_map(|(ok, s, slot)| Some((s.map(str::trim).filter(|s| ok && !s.is_empty())?, slot)))
}

fn usable_logo(aspect: f32) -> bool {
    (0.60..=1.67).contains(&aspect)
}

// Only round known opaque assets. Alpha-capable formats and custom symbols
// keep their full outline, even when the symbol reaches the edge.
fn opaque_jpeg(url: &str) -> bool {
    url.split(['?', '#'])
        .next()
        .and_then(|s| s.rsplit_once('.'))
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg"))
}

fn resolve(game: &GameInfo, width: u32, radius: Pixels, cx: &mut App) -> ArtImage {
    let m = models(cx);
    let program = m.settings.read(cx).app.ui.program_icon_art;
    let user = m.library.read(cx).user.clone();
    let overrides = if user.overrides.is_empty() {
        None
    } else {
        user.overrides.get(game.key_str().as_str())
    };
    let snapshot = game
        .custom_art_icon
        .then(|| m.library.read(cx).snapshot.clone());
    let original = snapshot
        .as_ref()
        .and_then(|lib| lib.original_icons.get(&game.id()))
        .map(String::as_str);
    for (url, slot) in candidates(game, original, overrides, program) {
        let mut round = opaque_jpeg(url);
        let art = if slot == ArtSlotKind::Icon
            && !(game.custom_art_icon && game.art_icon.as_deref() == Some(url))
        {
            use irori_ui::art::{Art, art_store};
            match art_store(cx).update(cx, |store, cx| store.get_icon(url, width, cx)) {
                Art::Ready(path) => {
                    round &= !path
                        .file_stem()
                        .and_then(|f| f.to_str()?.rsplit_once('-'))
                        .and_then(|(prefix, _)| {
                            irori_services::art_cache::paths::icon_variant(prefix)
                        })
                        .is_some_and(|(_, alpha)| alpha);
                    ArtImage::Ready(gpui_kit::img(path))
                }
                Art::Loading => ArtImage::Loading,
                Art::Missing => ArtImage::Missing,
            }
        } else if slot == ArtSlotKind::Logo {
            if art_logo_aspect(url, cx).is_some_and(|a| !usable_logo(a)) {
                continue;
            }
            let image = art_logo_image(url, width, true, cx);
            if matches!(image, ArtImage::Ready(_))
                && !art_logo_aspect(url, cx).is_some_and(usable_logo)
            {
                continue;
            }
            image
        } else {
            let image = art_image(url, width, true, cx);
            // A few stores also publish distinct landscape URLs as square art.
            // Inspect only this last fallback, on the existing thumbnail worker.
            if slot == ArtSlotKind::Square && matches!(image, ArtImage::Ready(_)) {
                match irori_ui::art::aspect(url, cx) {
                    Some(ratio) if (0.75..=1.33).contains(&ratio) => {}
                    _ => continue,
                }
            }
            image
        };
        match art {
            ArtImage::Missing => continue,
            ArtImage::Ready(img) if radius > Pixels::ZERO && slot != ArtSlotKind::Logo && round => {
                return ArtImage::Ready(img.rounded(radius));
            }
            other => return other,
        }
    }
    ArtImage::Missing
}

// Leave room for the selection outline inside the unchanged interaction area.
fn icon_geometry(side: Rems, outer_radius: Pixels, rem: Pixels) -> (Rems, Pixels) {
    let size = rems(side.0 * 0.90);
    (size, (outer_radius * 0.90).min(rem * (size.0 * 0.16)))
}

/// Grid, Focus and the picker all paint the artwork directly on the backdrop.
pub fn card_artwork(
    game: &Arc<GameInfo>,
    side: Rems,
    outer_radius: Pixels,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let (size, radius) = icon_geometry(side, outer_radius, window.rem_size());
    artwork(game, size, Some(radius), window, cx)
}

/// The existing ArtStore deduplicates requests and owns retries and decoding.
fn artwork(
    game: &Arc<GameInfo>,
    size: Rems,
    card_radius: Option<Pixels>,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let fallback = Arc::clone(game);
    let text_size = rems((size.0 * 0.32).clamp(0.65, 1.5));
    let letters = move || {
        div()
            .size_full()
            .when_some(card_radius, |el, radius| {
                el.rounded(radius).bg(c.secondary.opacity(0.88))
            })
            .flex()
            .items_center()
            .justify_center()
            .text_size(text_size)
            .font_semibold()
            .text_color(c.fg)
            .child(initials(&fallback.title))
            .into_any_element()
    };
    let content = match resolve(
        game,
        physical_width(size, window),
        card_radius.unwrap_or_default(),
        cx,
    ) {
        ArtImage::Ready(img) => img
            .size(size)
            .object_fit(ObjectFit::Contain)
            .with_fallback(letters)
            .into_any_element(),
        ArtImage::Loading => div()
            .size_full()
            .opacity(0.48)
            .child(letters())
            .into_any_element(),
        ArtImage::Missing => letters(),
    };
    div()
        .size(size)
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .child(content)
        .into_any_element()
}

/// Keep the List title and header aligned across every row density.
pub fn list_thumbnail(
    game: &Arc<GameInfo>,
    width: f32,
    height: f32,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let side = width.min(height * 0.72);
    h_flex()
        .w(rems(width))
        .flex_shrink_0()
        .justify_center()
        .child(artwork(game, rems(side), None, window, cx))
        .into_any_element()
}

/// A keyboard tooltip follows the focused tile even without pointer movement.
pub fn keyboard_title(title: &str, cx: &App) -> AnyElement {
    use gpui_kit::{anchored, deferred};
    let c = UiColors::of(cx);
    deferred(
        anchored().snap_to_window().child(
            div()
                .rounded_md()
                .bg(c.bg)
                .text_color(c.fg)
                .border_1()
                .border_color(c.hairline)
                .px_2()
                .py_1()
                .text_sm()
                .max_w(rems(24.))
                .child(title.to_owned()),
        ),
    )
    .into_any_element()
}

#[cfg(test)]
#[path = "library_icon_tests.rs"]
mod tests;
