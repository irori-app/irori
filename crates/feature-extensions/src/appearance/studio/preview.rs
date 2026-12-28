use super::*;
use crate::slots_prefs::parse_seed_hex;
use gpui_kit::{ObjectFit, StyledImage as _, img, px};
use irori_ui::components::GameCover;

fn snapshot(d: &Design, tv: bool) -> Result<Review> {
    let mut draft = d.draft.clone();
    draft.name = "Studio".into();
    draft.scope = if tv { Scope::BigScreen } else { Scope::Desktop };
    draft.review(&[])
}

#[derive(Default)]
pub(super) struct Cache(
    std::cell::RefCell<Option<(Draft, bool, Option<irori_packs::share::Sample>)>>,
);

pub(super) fn cards(cache: &Cache, d: &Design, tv: bool, cx: &App) -> AnyElement {
    let mut entry = cache.0.borrow_mut();
    if entry
        .as_ref()
        .is_none_or(|(draft, screen, _)| *screen != tv || draft != &d.draft)
    {
        *entry = Some((
            d.draft.clone(),
            tv,
            snapshot(d, tv).and_then(|r| r.sample(tv)).ok(),
        ));
    }
    let Some((_, _, Some(c))) = entry.as_ref() else {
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
    let shape = if tv {
        d.draft.screen.covers.shape.as_deref()
    } else {
        None
    };
    let width = match shape {
        Some("landscape") => 4.5,
        Some("square") => 3.,
        _ => 2.2,
    };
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

pub(super) fn pair(before: &Design, after: &Design, tv: bool) -> Result<[Arc<Image>; 2]> {
    let render = |d: &Design| -> Result<_> {
        let png = snapshot(d, tv)?.preview()?;
        Ok(Arc::new(Image::from_bytes(gpui_kit::ImageFormat::Png, png)))
    };
    Ok([render(before)?, render(after)?])
}

impl Sheet {
    pub(super) fn compare(&mut self, tv: bool, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = &mut self.studio {
            s.tv = tv;
            s.images = None;
        }
        let before = self.session.original().clone();
        let after = self.session.current().clone();
        self.work(
            w,
            cx,
            move || pair(&before, &after, tv),
            move |ed, images, _, _| {
                if let Some(s) = &mut ed.studio
                    && s.pane == Page::Compare
                    && s.tv == tv
                {
                    s.images = Some(images);
                }
            },
        );
    }
    pub(super) fn comparison(&self, s: &State, cx: &Context<Self>) -> AnyElement {
        let mut line = h_flex().gap_2().flex_wrap();
        let scope = self.session.current().draft.scope;
        for (tv, id, label, active) in [
            (
                false,
                "studio-prev-desktop",
                "settings.addons.target.desktop",
                scope.desktop(),
            ),
            (
                true,
                "studio-prev-tv",
                "settings.addons.target.bigpicture",
                scope.screen(),
            ),
        ] {
            if active {
                let v = cx.entity();
                line = line.child(
                    button(id, t(label), s.tv == tv)
                        .off(self.busy || s.tv == tv)
                        .on_press(move |_, w, cx| v.update(cx, |ed, cx| ed.compare(tv, w, cx))),
                );
            }
        }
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
        v_flex()
            .gap_2()
            .w_full()
            .child(line)
            .child(row)
            .child(muted(cx, t("addons.share.privacy")))
            .into_any_element()
    }
}
