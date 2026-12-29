use super::*;
use crate::palette::parse_seed_hex;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{ObjectFit, StyledImage as _, img, px};
use std::sync::LazyLock;

fn snapshot(d: &Design) -> Result<Review> {
    let mut draft = d.draft.clone();
    draft.name = "Studio".into();
    draft.scope = Scope::Desktop;
    draft.review(&[])
}

#[derive(Default)]
pub(super) struct Cache(std::cell::RefCell<Option<(Draft, Option<irori_packs::share::Sample>)>>);

pub(super) struct Artwork {
    pub(super) title: &'static str,
    cover: Arc<Image>,
    banner: Arc<Image>,
}

// Share the same image identities across redraws and the editor's mock library.
static ART: LazyLock<[Artwork; 3]> = LazyLock::new(|| {
    let webp = |bytes: &[u8]| {
        Arc::new(Image::from_bytes(
            gpui_kit::ImageFormat::Webp,
            bytes.to_vec(),
        ))
    };
    [
        Artwork {
            title: "Tide",
            cover: webp(include_bytes!("../../../assets/preview/tide-cover.webp")),
            banner: webp(include_bytes!("../../../assets/preview/tide-banner.webp")),
        },
        Artwork {
            title: "Summit",
            cover: webp(include_bytes!("../../../assets/preview/summit-cover.webp")),
            banner: webp(include_bytes!("../../../assets/preview/summit-banner.webp")),
        },
        Artwork {
            title: "Dawn",
            cover: webp(include_bytes!("../../../assets/preview/dawn-cover.webp")),
            banner: webp(include_bytes!("../../../assets/preview/dawn-banner.webp")),
        },
    ]
});

impl Artwork {
    pub(super) fn image(&self, wide: bool) -> Arc<Image> {
        if wide {
            self.banner.clone()
        } else {
            self.cover.clone()
        }
    }
}

pub(super) fn sample(index: usize) -> &'static Artwork {
    let [tide, summit, dawn] = &*ART;
    match index % ART.len() {
        0 => dawn,
        1 => tide,
        _ => summit,
    }
}

pub(super) fn cards(cache: &Cache, d: &Design, cx: &App) -> AnyElement {
    illustrations(cache, d, None, cx)
}

pub(super) fn artwork_samples(cache: &Cache, d: &Design, w: &Window, cx: &App) -> AnyElement {
    let width = irori_ui::style::visible_size(w).width / w.rem_size();
    // Three panoramic frames per row, bounded by the Studio dialog.
    let height = ((width - 7.).min(WIDTH - 3.) / (3. * 4.5)).clamp(2.75, 6.3);
    illustrations(cache, d, Some(height), cx)
}

fn illustrations(cache: &Cache, d: &Design, height: Option<f32>, cx: &App) -> AnyElement {
    let mut entry = cache.0.borrow_mut();
    if entry.as_ref().is_none_or(|(draft, _)| draft != &d.draft) {
        *entry = Some((
            d.draft.clone(),
            snapshot(d).and_then(|r| r.sample(false)).ok(),
        ));
    }
    let Some((_, Some(c))) = entry.as_ref() else {
        return muted(cx, t("addons.share.wrong")).into_any_element();
    };
    let (Some(bg), Some(panel), Some(text), Some(accent)) = (
        parse_seed_hex(&c.bg),
        parse_seed_hex(&c.panel),
        parse_seed_hex(&c.text),
        parse_seed_hex(&c.accent),
    ) else {
        return muted(cx, t("addons.share.wrong")).into_any_element();
    };
    let banner_h = height.unwrap_or(2.25);
    let title_h = if height.is_some() { 1.95 } else { 1.55 };
    let cover_h = (banner_h * 1.03).clamp(3., 6.1);
    let cover_w = cover_h * 2. / 3.;
    let inset = if height.is_some() { 0.6 } else { 0.35 };
    let mut line = h_flex()
        .w_full()
        .bg(bg)
        .gap_2()
        .rounded_md()
        .p_1()
        .overflow_hidden()
        .text_color(text);
    for art in ART.iter() {
        let title = art.title;
        let banner = div()
            .debug_selector(move || format!("preview-{}-banner", title.to_ascii_lowercase()))
            .w_full()
            .h(rems(banner_h))
            .overflow_hidden()
            .child(
                img(art.banner.clone())
                    .object_fit(ObjectFit::Cover)
                    .size_full()
                    .rounded_t(px(c.radius)),
            );
        let cover = div()
            .debug_selector(move || format!("preview-{}-cover", title.to_ascii_lowercase()))
            .absolute()
            .left(rems(inset))
            .bottom(rems(inset * 0.65))
            .w(rems(cover_w))
            .h(rems(cover_h))
            .rounded_md()
            .border_2()
            .border_color(panel)
            .overflow_hidden()
            .child(
                img(art.cover.clone())
                    .object_fit(ObjectFit::Cover)
                    .size_full()
                    .rounded_md(),
            );
        line = line.child(
            v_flex()
                .relative()
                .min_w_0()
                .flex_1()
                .rounded(px(c.radius))
                .bg(panel)
                .overflow_hidden()
                .child(banner)
                .child(
                    div()
                        .pl(rems(cover_w + inset * 2.))
                        .pr_1()
                        .h(rems(title_h))
                        .line_height(rems(title_h))
                        .truncate()
                        .text_size(rems(c.scale * 0.85))
                        .child(title),
                )
                .child(cover),
        );
    }
    if height.is_none() {
        return line.into_any_element();
    }
    let label = format!(
        "{}  ·  {} / {}",
        t("settings.preview.show"),
        t("addons.scene.block.library.edit.slot.cover"),
        t("addons.studio.banner")
    );
    v_flex()
        .w_full()
        .border_t_1()
        .border_color(cx.theme().border)
        .pt_3()
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .child(Icon::new(I::Eye).small().text_color(accent))
                .child(muted(cx, label)),
        )
        .child(line)
        .into_any_element()
}

pub(super) fn pair(before: &Design, after: &Design) -> Result<[Arc<Image>; 2]> {
    let render = |d: &Design| -> Result<_> {
        let png = snapshot(d)?.preview()?;
        Ok(Arc::new(Image::from_bytes(gpui_kit::ImageFormat::Png, png)))
    };
    Ok([render(before)?, render(after)?])
}

impl Sheet {
    pub(super) fn compare_palette(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = &mut self.studio {
            s.images = None;
        }
        let before = self.session.original().clone();
        let after = self.session.current().clone();
        self.work(
            w,
            cx,
            move || pair(&before, &after),
            move |ed, images, _, _| {
                if let Some(s) = &mut ed.studio
                    && s.pane == Page::Compare
                {
                    s.images = Some(images);
                }
            },
        );
    }
    pub(super) fn palette_pair(&self, s: &State, cx: &Context<Self>) -> AnyElement {
        let mut row = h_flex().w_full().gap_2();
        if let Some([before, after]) = &s.images {
            for (label, image) in [
                ("addons.studio.before", before),
                ("addons.studio.after", after),
            ] {
                row = row.child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(muted(cx, format!("{} · 1280 × 800", t(label))))
                        .child(
                            img(image.clone())
                                .w_full()
                                .h(rems(13.))
                                .object_fit(ObjectFit::Contain),
                        ),
                );
            }
        }
        row.into_any_element()
    }
}

#[gpui_kit::test]
fn examples_decode_as_a_portrait_and_a_panorama(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        for art in ART.iter() {
            let cover = art.cover.to_image_data(cx.svg_renderer()).unwrap().size(0);
            let banner = art.banner.to_image_data(cx.svg_renderer()).unwrap().size(0);
            assert!(cover.height > cover.width && banner.width > banner.height);
            assert_ne!(art.cover.id(), art.banner.id());
        }
    });
}
