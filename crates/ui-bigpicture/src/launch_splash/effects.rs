//! Decorative horizon for games without artwork.

use gpui_kit::{
    AnyElement, Hsla, IntoElement, ParentElement as _, Styled as _, div, relative, rems, svg,
};

/// A bounded illustration, irrespective of the size of a TV or ultrawide.
const WAVES: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 960 90">
<defs><linearGradient id="t"><stop stop-opacity="0"/><stop offset=".5"/><stop offset="1" stop-opacity="0"/></linearGradient></defs>
<g fill="none" stroke="url(#t)" stroke-width="1.3">
<path d="M0 44H960 M0 32C240 81 292 9 480 44S780 12 960 45 M0 8C215 90 315 20 480 44S706 6 960 51 M0 47Q120 4 340 38T600 40T960 17 M0 69Q160 18 400 44T680 35T960 43 M0 29C220 35 288 88 480 44S748 30 960 56 M0 77Q190 5 390 44T745 44T960 48 M0 22Q155 62 417 39T775 38T960 44 M0 15C251 87 277 28 480 44S736 79 960 8"/>
</g></svg>"#;

pub(super) fn horizon(tint: Hsla) -> AnyElement {
    div()
        .absolute()
        .left_0()
        .right_0()
        .top(relative(0.68))
        .h(relative(0.16))
        .flex()
        .items_center()
        .justify_center()
        .child(
            svg()
                .data(WAVES)
                .w(rems(48.))
                .max_w_full()
                .h(rems(4.5))
                .max_h_full()
                .text_color(tint.opacity(0.48)),
        )
        .into_any_element()
}
