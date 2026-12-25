//! Row details for the library.
use super::*;

/// The circle marking a game in selection mode: filled with a tick when
/// picked, empty otherwise. Sits at the top left of a cover, or leads a row.
pub(in super::super) fn pick_mark(picked: bool, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let mark = div()
        .size(rems(1.6))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_2();
    if picked {
        mark.bg(c.primary)
            .border_color(c.bg.opacity(0.9))
            .text_color(cx.theme().primary_foreground)
            .child(Icon::new(IconName::Check).small())
    } else {
        mark.bg(c.bg.opacity(0.72))
            .border_color(gpui_kit::white().opacity(0.85))
    }
    .into_any_element()
}

pub(super) fn list_subtitle(
    game: &irori_core::GameInfo,
    row_size: ListRowSize,
    hidden: bool,
    snapshot: &irori_services::LibrarySnapshot,
) -> Option<String> {
    (row_size != ListRowSize::Compact && !hidden)
        .then(|| {
            let mut parts: Vec<String> = game.genres.iter().take(2).cloned().collect();
            if let Some(year) = snapshot.release_date(game).and_then(|d| d.get(..4))
                && year.bytes().all(|b| b.is_ascii_digit())
            {
                parts.push(year.to_string());
            }
            (!parts.is_empty()).then(|| parts.join(" · "))
        })
        .flatten()
}
