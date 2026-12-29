use super::*;
use crate::palette::parse_seed_hex;
use gpui_kit::{ObjectFit, StyledImage as _, img, px};
use irori_ui::components::GameCover;

fn snapshot(d: &Design) -> Result<Review> {
    let mut draft = d.draft.clone();
    draft.name = "Studio".into();
    draft.scope = Scope::Desktop;
    draft.review(&[])
}

#[derive(Default)]
pub(super) struct Cache(std::cell::RefCell<Option<(Draft, Option<irori_packs::share::Sample>)>>);

pub(super) fn cards(cache: &Cache, d: &Design, cx: &App) -> AnyElement {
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
    let width = 2.2;
    let mut line = h_flex()
        .w_full()
        .bg(bg)
        .gap_2()
        .rounded_md()
        .p_1()
        .overflow_hidden()
        .text_color(text);
    for title in ["Tide", "Summit", "Dawn"] {
        let game = Arc::new(irori_core::GameInfo {
            title: title.into(),
            ..Default::default()
        });
        line = line.child(
            h_flex()
                .gap_1()
                .p_1()
                .min_w_0()
                .flex_1()
                .rounded(px(c.radius))
                .bg(panel)
                .overflow_hidden()
                .when(title == "Tide", |card| card.border_2().border_color(accent))
                .child(
                    GameCover::new(game)
                        .width(rems(width))
                        .height(rems(3.))
                        .radius(px(c.radius)),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(rems(c.scale * 0.85))
                        .child(title),
                ),
        );
    }
    line.into_any_element()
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
