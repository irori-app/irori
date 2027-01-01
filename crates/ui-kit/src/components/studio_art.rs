//! Same immutable local samples for the author canvas and desktop decorations.

use gpui_kit::{
    AnyElement, Div, Hsla, Image, IntoElement, ObjectFit, ParentElement, Styled, StyledImage, div,
    img, rems,
};
use std::sync::{Arc, LazyLock};
pub struct Artwork {
    pub title: &'static str,
    cover: Arc<Image>,
    banner: Arc<Image>,
}

// Share the same image identities across redraws and the editor's mock library.
pub static ART: LazyLock<[Artwork; 3]> = LazyLock::new(|| {
    let webp = |bytes: &[u8]| {
        Arc::new(Image::from_bytes(
            gpui_kit::ImageFormat::Webp,
            bytes.to_vec(),
        ))
    };
    [
        Artwork {
            title: "Tide",
            cover: webp(include_bytes!("../../assets/preview/tide-cover.webp")),
            banner: webp(include_bytes!("../../assets/preview/tide-banner.webp")),
        },
        Artwork {
            title: "Summit",
            cover: webp(include_bytes!("../../assets/preview/summit-cover.webp")),
            banner: webp(include_bytes!("../../assets/preview/summit-banner.webp")),
        },
        Artwork {
            title: "Dawn",
            cover: webp(include_bytes!("../../assets/preview/dawn-cover.webp")),
            banner: webp(include_bytes!("../../assets/preview/dawn-banner.webp")),
        },
    ]
});

impl Artwork {
    pub fn image(&self, wide: bool) -> Arc<Image> {
        if wide {
            self.banner.clone()
        } else {
            self.cover.clone()
        }
    }
}

pub fn sample(index: usize) -> &'static Artwork {
    let [tide, summit, dawn] = &*ART;
    match index % ART.len() {
        0 => dawn,
        1 => tide,
        _ => summit,
    }
}

pub fn frame(
    child: AnyElement,
    bg: Option<Hsla>,
    accent: Hsla,
    rounding: Option<u8>,
    stroke: Option<u8>,
    scale: f32,
) -> AnyElement {
    let mut frame = div().min_w_0().w_full();
    if let Some(color) = bg {
        frame = frame.bg(color);
    }
    if let Some(r) = rounding {
        frame = frame
            .rounded(rems(f32::from(r) * scale / 18.))
            .overflow_hidden();
    }
    if let Some(n) = stroke.filter(|&n| n > 0) {
        frame = frame
            .border(rems(f32::from(n) * scale / 18.))
            .border_color(accent.opacity(0.65));
    }
    frame.child(child).into_any_element()
}

pub fn motif(dots: bool, accent: Hsla, scale: f32) -> AnyElement {
    let mark = |i| {
        let line = div().bg(accent.opacity(0.65 - i as f32 * 0.065));
        if dots {
            line.rounded_full().size(rems(0.48 * scale))
        } else {
            line.h(rems((0.45 + i as f32 * 0.18) * scale))
                .w(rems(0.18 * scale))
        }
    };
    let motif: Div = div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .gap(rems(0.28 * scale))
        .children((0..7).map(mark));
    motif.into_any_element()
}
pub fn banner(index: usize) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .child(
            img(sample(index).image(true))
                .size_full()
                .object_fit(ObjectFit::Cover),
        )
        .into_any_element()
}

pub fn tile(
    title: gpui_kit::SharedString,
    value: gpui_kit::SharedString,
    scale: f32,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .w_full()
        .gap(rems(0.22 * scale))
        .child(
            div()
                .text_size(rems(0.72 * scale))
                .opacity(0.8)
                .child(title),
        )
        .child(div().text_size(rems(0.95 * scale)).child(value))
        .into_any_element()
}
