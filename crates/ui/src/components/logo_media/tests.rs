use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{
    Bounds, Image, ImageFormat, IntoElement, ParentElement as _, Pixels, Render, Styled as _, div,
    img, px, rems,
};

use super::*;

fn test_svg(w: u32, h: u32, fill: &str) -> Arc<Image> {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><rect width="{w}" height="{h}" fill="{fill}"/></svg>"#
    );
    Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
}

#[test]
fn logo_backdrop_for_picks_adaptive_scrim_only_on_clash() {
    assert_eq!(
        logo_backdrop_for(Some(LogoTone::Dark), true),
        LogoBackdrop::LightHalo
    );
    assert_eq!(
        logo_backdrop_for(Some(LogoTone::Light), true),
        LogoBackdrop::None
    );
    assert_eq!(
        logo_backdrop_for(Some(LogoTone::Light), false),
        LogoBackdrop::DarkScrim
    );
    assert_eq!(
        logo_backdrop_for(Some(LogoTone::Dark), false),
        LogoBackdrop::None
    );
    assert_eq!(
        logo_backdrop_for(Some(LogoTone::Mixed), false),
        LogoBackdrop::None
    );
    assert_eq!(
        logo_backdrop_for(Some(LogoTone::Mixed), true),
        LogoBackdrop::None
    );
    assert_eq!(logo_backdrop_for(None, false), LogoBackdrop::None);
}

#[gpui_kit::test]
fn logo_with_media_overlaps_behind_right_edge_and_honors_alignment(
    cx: &mut gpui_kit::TestAppContext,
) {
    struct Harness {
        logo: Arc<Image>,
        media: Arc<Image>,
        centered: bool,
        outer_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
        logo_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
        media_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    }

    impl Render for Harness {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let outer = Rc::clone(&self.outer_bounds);
            let logo_b = Rc::clone(&self.logo_bounds);
            let media_b = Rc::clone(&self.media_bounds);
            let el = logo_with_media_custom(
                img(self.logo.clone()),
                Some(img(self.media.clone())),
                5.0,
                24.0,
                self.centered,
                None,
                LogoMediaHooks {
                    on_logo_bounds: Some(Box::new(move |b| logo_b.set(b))),
                    media_transform: Some(Box::new(move |m| {
                        div()
                            .on_children_prepainted(move |children, _, _| {
                                media_b.set(children.first().copied());
                            })
                            .child(m)
                            .into_any_element()
                    })),
                    backdrop: LogoBackdrop::None,
                },
            );
            div()
                .w(px(640.0))
                .h(px(160.0))
                .on_children_prepainted(move |children, _, _| {
                    outer.set(children.first().copied());
                })
                .child(el)
        }
    }

    let logo = test_svg(240, 80, "#ffffff");
    let media = test_svg(100, 100, "#ff0000");

    for centered in [false, true] {
        let outer_bounds = Rc::new(Cell::new(None));
        let logo_bounds = Rc::new(Cell::new(None));
        let media_bounds = Rc::new(Cell::new(None));
        let ob = Rc::clone(&outer_bounds);
        let lb = Rc::clone(&logo_bounds);
        let mb = Rc::clone(&media_bounds);
        let (l, m) = (logo.clone(), media.clone());

        let (_view, vcx) = cx.add_window_view(move |_, _| Harness {
            logo: l,
            media: m,
            centered,
            outer_bounds: ob,
            logo_bounds: lb,
            media_bounds: mb,
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });

        let outer = outer_bounds.get().expect("outer bounds measured");
        let logo_rect = logo_bounds.get().expect("logo bounds measured");
        let media_rect = media_bounds.get().expect("media bounds measured");

        assert!(
            logo_rect.left() < media_rect.left(),
            "logo must sit left of media (centered={centered}): logo={logo_rect:?}, media={media_rect:?}"
        );
        assert!(
            media_rect.left() < logo_rect.right(),
            "media must overlap behind logo right edge (centered={centered}): logo={logo_rect:?}, media={media_rect:?}"
        );
        assert!(
            media_rect.right() <= outer.right() + px(1.0),
            "media must stay inside outer bounds (centered={centered}): outer={outer:?}, media={media_rect:?}"
        );
        if centered {
            let left_margin = f32::from(logo_rect.left() - outer.left());
            let right_margin = f32::from(outer.right() - media_rect.right());
            assert!(
                left_margin > 20.0 && (left_margin - right_margin).abs() < 4.0,
                "centered composite should sit centered: left={left_margin}, right={right_margin}"
            );
        } else {
            let left_offset = f32::from(logo_rect.left() - outer.left());
            assert!(
                left_offset.abs() < 2.0,
                "left-aligned composite must stay at left edge, got offset {left_offset}"
            );
        }
    }
}

#[gpui_kit::test]
fn logo_with_media_renders_async_file_pngs_with_nonzero_bounds(cx: &mut gpui_kit::TestAppContext) {
    use std::path::Path;
    use std::time::{Duration, Instant};

    struct FileHarness {
        logo_path: Arc<Path>,
        media_path: Arc<Path>,
        cache: Entity<LruImageCache>,
        logo_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
        media_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    }

    impl Render for FileHarness {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let lb = Rc::clone(&self.logo_bounds);
            let mb = Rc::clone(&self.media_bounds);
            let el = logo_with_media_custom(
                img(self.logo_path.clone()),
                Some(img(self.media_path.clone())),
                5.25,
                24.0,
                false,
                Some(&self.cache),
                LogoMediaHooks {
                    on_logo_bounds: Some(Box::new(move |b| lb.set(b))),
                    media_transform: None,
                    backdrop: LogoBackdrop::None,
                },
            );
            let measured = div()
                .on_children_prepainted(move |children, _, _| {
                    mb.set(children.first().copied());
                })
                .child(el);
            gpui_kit::component::h_flex()
                .w(px(1200.0))
                .h(px(300.0))
                .items_end()
                .gap(rems(1.5))
                .child(div().w(rems(8.75)).h(rems(13.0)).flex_shrink_0())
                .child(
                    gpui_kit::component::v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2p5()
                        .child(measured),
                )
        }
    }

    cx.executor().allow_parking();
    let dir = tempfile::tempdir().expect("tempdir");
    let logo_file = dir.path().join("logo.png");
    let media_file = dir.path().join("cart.png");
    image::RgbaImage::from_pixel(320, 120, image::Rgba([255, 220, 120, 255]))
        .save(&logo_file)
        .expect("save logo png");
    image::RgbaImage::from_pixel(200, 160, image::Rgba([180, 180, 190, 255]))
        .save(&media_file)
        .expect("save media png");

    let logo_bounds = Rc::new(Cell::new(None));
    let media_bounds = Rc::new(Cell::new(None));
    let lb = Rc::clone(&logo_bounds);
    let mb = Rc::clone(&media_bounds);
    let lp: Arc<Path> = logo_file.into();
    let mp: Arc<Path> = media_file.into();
    let (_view, vcx) = cx.add_window_view(move |_, cx| FileHarness {
        logo_path: lp,
        media_path: mp,
        cache: LruImageCache::new(16, cx),
        logo_bounds: lb,
        media_bounds: mb,
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        if let (Some(l), Some(m)) = (logo_bounds.get(), media_bounds.get())
            && l.size.width > px(10.)
            && m.size.width > px(10.)
        {
            break;
        }
        if Instant::now() >= deadline {
            panic!(
                "async PNGs never got non-zero width: logo={:?}, media={:?}",
                logo_bounds.get(),
                media_bounds.get()
            );
        }
        std::thread::sleep(Duration::from_millis(15));
    }

    let logo_rect = logo_bounds.get().unwrap();
    let outer_rect = media_bounds.get().unwrap();
    assert!(logo_rect.size.width > px(40.), "logo_rect={logo_rect:?}");
    assert!(
        (logo_rect.left() - outer_rect.left()).abs() < px(2.),
        "left-aligned logo must align with hero column left edge: logo={logo_rect:?}, outer={outer_rect:?}"
    );
    assert!(
        logo_rect.right() <= outer_rect.right() + px(1.),
        "logo must stay inside hero column: logo={logo_rect:?}, outer={outer_rect:?}"
    );
}

#[gpui_kit::test]
fn logo_backdrop_renders_scrim_and_halo_selectors(cx: &mut gpui_kit::TestAppContext) {
    struct ScrimHarness {
        logo: Arc<Image>,
        backdrop: LogoBackdrop,
    }

    impl Render for ScrimHarness {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            div()
                .w(px(500.0))
                .h(px(140.0))
                .child(logo_with_media_custom(
                    img(self.logo.clone()),
                    None,
                    4.5,
                    24.0,
                    false,
                    None,
                    LogoMediaHooks {
                        backdrop: self.backdrop,
                        ..Default::default()
                    },
                ))
        }
    }

    let logo = test_svg(240, 80, "#ffffff");
    for (backdrop, selector) in [
        (LogoBackdrop::DarkScrim, Some("logo-backdrop-dark-scrim")),
        (LogoBackdrop::LightHalo, Some("logo-backdrop-light-halo")),
        (LogoBackdrop::None, None),
    ] {
        let l = logo.clone();
        let (_view, vcx) = cx.add_window_view(move |_, _| ScrimHarness { logo: l, backdrop });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        match selector {
            Some(sel) => assert!(
                vcx.debug_bounds(sel).is_some(),
                "expected selector {sel} for {backdrop:?}"
            ),
            None => {
                assert!(vcx.debug_bounds("logo-backdrop-dark-scrim").is_none());
                assert!(vcx.debug_bounds("logo-backdrop-light-halo").is_none());
            }
        }
    }
}
