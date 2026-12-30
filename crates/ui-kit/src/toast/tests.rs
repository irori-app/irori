use super::{Toast, ToastTone};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, Theme, ThemeMode, WindowExt as _};
use gpui_kit::{Modifiers, TestAppContext, VisualTestContext};

#[test]
fn each_toast_tone_maps_to_expected_semantic_icon() {
    assert_eq!(ToastTone::Info.icon(), IconName::Info);
    assert_eq!(ToastTone::Success.icon(), IconName::CircleCheck);
    assert_eq!(ToastTone::Warning.icon(), IconName::TriangleAlert);
    assert_eq!(ToastTone::Error.icon(), IconName::CircleX);
}

#[gpui_kit::test]
fn toast_supports_multiple_actions_and_disables_autohide_by_default(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::component::init);
    let toast = Toast::success("Enjoying Irori, give a star on GitHub")
        .title("Irori updated to 1.6.7")
        .action(|_, _, _| {
            Button::new("test-star")
                .small()
                .primary()
                .icon(IconName::Star)
                .label("Star on GitHub")
        })
        .action(|_, _, _| {
            Button::new("test-notes")
                .small()
                .outline()
                .label("Release notes")
        });
    assert_eq!(toast.actions.len(), 2);
    assert_eq!(toast.autohide, None);
    cx.read(|cx| {
        let _note = toast.build(cx);
    });
}

fn open(cx: &mut TestAppContext) -> VisualTestContext {
    use gpui_kit::component::Root;
    use gpui_kit::{
        AppContext as _, Bounds, Context, IntoElement, Render, Window, WindowBounds, WindowOptions,
        div, px, size,
    };

    struct Blank;
    impl Render for Blank {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    cx.update(gpui_kit::init);
    cx.update(|cx| Theme::change(ThemeMode::Light, None, cx));

    let (handle, _) = cx.update(|cx| {
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(960.), px(600.)),
                cx,
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(opts, cx, |w, cx| {
            let body = cx.new(|_| Blank);
            cx.new(|cx| Root::new(body, w, cx))
        })
        .expect("open toast test window")
    });

    VisualTestContext::from_window(handle, cx)
}

#[gpui_kit::test]
fn toast_built_before_dark_theme_does_not_freeze_light_background(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut vcx = open(cx);
    vcx.update(|w, cx| {
        let mut note = Toast::warning("Dev extensions are disabled in safe mode.").build(cx);
        let outer_bg = gpui_kit::Styled::style(&mut note).background.clone();
        assert_eq!(
            outer_bg,
            Some(gpui_kit::Fill::Color(gpui_kit::transparent_black().into())),
            "outer Notification style must not eagerly freeze light-theme popover background"
        );
        w.push_notification(note, cx);
        Theme::change(ThemeMode::Dark, Some(w), cx);
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        vcx.debug_bounds("toast-surface").is_some(),
        "lazy-themed toast surface should render after switching to Dark theme"
    );
}

#[gpui_kit::test]
fn long_details_stay_bounded_and_never_activate_the_surface(cx: &mut TestAppContext) {
    use gpui_kit::InteractiveElement as _;
    use std::{cell::Cell, rc::Rc};
    let mut vcx = open(cx);
    let opened = Rc::new(Cell::new(false));
    let flag = opened.clone();
    vcx.update(|w, cx| {
        Toast::error("Update failed")
            .details(
                "Details".into(),
                Some("A long message with context. ".repeat(100)),
            )
            .on_click(move |_, _, _| flag.set(true))
            .action(|_, _, _| {
                Button::new("retry")
                    .primary()
                    .label("Try again")
                    .debug_selector(|| "retry".into())
            })
            .push(w, cx);
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    for expanded in [true, false] {
        let toggle = vcx.debug_bounds("toast-toggle").expect("details control");
        vcx.simulate_click(toggle.center(), Modifiers::default());
        vcx.run_until_parked();
        assert!(!opened.get());
        let surface = vcx
            .debug_bounds("toast-surface")
            .expect("toast remains open");
        let retry = vcx.debug_bounds("retry").expect("retry remains visible");
        assert_eq!(vcx.debug_bounds("toast-details").is_some(), expanded);
        assert!(surface.contains(&retry.center()));
        assert!(surface.size.height < gpui_kit::px(450.));
    }
}

#[test]
fn no_disclosure_for_missing_or_blank_notes() {
    for notes in [None, Some("   ".into())] {
        assert!(
            Toast::info("Ready")
                .details("Details".into(), notes)
                .details
                .is_none()
        );
    }
}

#[gpui_kit::test]
fn multiple_actions_wrap_without_firing_a_surface_click(cx: &mut TestAppContext) {
    use std::{cell::Cell, rc::Rc};
    let mut vcx = open(cx);
    let clicks = Rc::new(Cell::new(0));
    let counter = clicks.clone();
    vcx.update(|w, cx| {
        w.push_notification(
            Toast::info("Update available")
                .title("A new release of Irori")
                .on_click(|_, _, _| panic!("button activated the notification"))
                .dismiss_action(
                    "skip",
                    |b| b.ghost().label("Ignorar esta versão"),
                    |_, _| {},
                )
                .dismiss_action("notes", |b| b.outline().label("Notas da versão"), |_, _| {})
                .dismiss_action(
                    "update",
                    |b| b.primary().label("Atualizar no terminal"),
                    move |_, _| counter.set(counter.get() + 1),
                ),
            cx,
        );
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    let footer = vcx.debug_bounds("toast-actions").expect("action row");
    for id in ["skip", "notes", "update"] {
        let b = vcx.debug_bounds(id).expect("action");
        assert!(footer.contains(&b.center()));
        assert!(b.size.width > gpui_kit::px(30.));
    }
    let install = vcx.debug_bounds("update").expect("main action");
    vcx.simulate_click(install.center(), Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(clicks.get(), 1);
}

#[gpui_kit::test]
fn timer_respects_reading_pauses_and_reduced_motion(cx: &mut TestAppContext) {
    use gpui_kit::{point, px};
    use std::time::Duration;
    let mut vcx = open(cx);
    vcx.update(|w, cx| {
        cx.set_reduce_motion(false);
        Toast::info("Source file not found. ".repeat(32)).push(w, cx);
        w.refresh();
        let _ = w.draw(cx);
    });
    let tick = |vcx: &mut VisualTestContext, millis| {
        vcx.background_executor
            .advance_clock(Duration::from_millis(millis));
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
    };
    tick(&mut vcx, 450);
    let track = vcx.debug_bounds("toast-time").expect("timed notification");
    let remaining =
        |v: &mut VisualTestContext| v.debug_bounds("toast-remaining").expect("meter").size.width;
    tick(&mut vcx, 1200);
    let part = remaining(&mut vcx);
    assert!(part < track.size.width && part > track.size.width * 0.5);
    // The GPUI test clock advances the session, while the entry slide runs
    // on wall time. Hit a point inside both the sliding card and its stack.
    let surface = vcx.debug_bounds("toast-surface").expect("card");
    let top = vcx.update(|_, cx| {
        use gpui_kit::component::ActiveTheme as _;
        cx.theme().notification.margins.top
    });
    vcx.simulate_mouse_move(
        point(surface.center().x, top + px(10.)),
        None,
        Modifiers::default(),
    );
    tick(&mut vcx, 1);
    let held = remaining(&mut vcx);
    tick(&mut vcx, 6100);
    assert_eq!(remaining(&mut vcx), held);
    vcx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
    tick(&mut vcx, 1);
    tick(&mut vcx, 550);
    assert!(remaining(&mut vcx) < held);
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    tick(&mut vcx, 1);
    assert!(vcx.debug_bounds("toast-time").is_none());
    assert!(vcx.debug_bounds("toast-surface").is_some());
    tick(&mut vcx, 5300);
    tick(&mut vcx, 300);
    assert!(vcx.debug_bounds("toast-surface").is_none());
}

#[gpui_kit::test]
fn persistent_actions_do_not_show_a_deadline(cx: &mut TestAppContext) {
    let mut vcx = open(cx);
    vcx.update(|w, cx| {
        Toast::error("Download interrupted")
            .dismiss_action("retry", |b| b.primary().label("Retry"), |_, _| {})
            .push(w, cx);
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("toast-actions").is_some());
    assert!(vcx.debug_bounds("toast-time").is_none());
}

#[gpui_kit::test]
fn all_four_tones_keep_legible_secondary_text_and_symbols(cx: &mut TestAppContext) {
    use crate::style::{ICON_CONTRAST, TEXT_CONTRAST, contrast};
    let mut vcx = open(cx);
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        vcx.update(|w, cx| {
            Theme::change(mode, Some(w), cx);
            for kind in [
                ToastTone::Info,
                ToastTone::Success,
                ToastTone::Warning,
                ToastTone::Error,
            ] {
                let palette = super::Palette::new(kind, cx);
                for bg in [palette.base, palette.tinted] {
                    for ink in [palette.link, palette.muted, palette.ink] {
                        assert!(contrast(ink, bg) >= TEXT_CONTRAST);
                    }
                    assert!(
                        contrast(palette.symbol, bg.blend(palette.tone.opacity(0.19)))
                            >= ICON_CONTRAST
                    );
                }
            }
        });
    }
}

#[gpui_kit::test]
fn a_short_front_card_conceals_rear_actions_until_the_stack_opens(cx: &mut TestAppContext) {
    use gpui_kit::{point, px};
    let mut vcx = open(cx);
    vcx.update(|w, cx| {
        cx.set_reduce_motion(true);
        Toast::success("A much taller notification")
            .title("Download complete")
            .dismiss_action("history", |b| b.outline().label("History"), |_, _| {})
            .push(w, cx);
        Toast::info("Sync complete").push(w, cx);
    });
    let settle = |vcx: &mut VisualTestContext| {
        vcx.run_until_parked();
        for _ in 0..3 {
            vcx.update(|w, cx| {
                w.refresh();
                let _ = w.draw(cx);
            });
        }
    };
    settle(&mut vcx);
    assert!(vcx.debug_bounds("history").is_none());
    let front = vcx.debug_bounds("toast-heading").expect("top card");
    vcx.simulate_mouse_move(front.center(), None, Modifiers::default());
    settle(&mut vcx);
    let history = vcx.debug_bounds("history").expect("expanded actions");
    assert!(history.top() > front.bottom());
    vcx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
    settle(&mut vcx);
    assert!(vcx.debug_bounds("history").is_none());
    vcx.update(|w, cx| w.focus_next(cx));
    settle(&mut vcx);
    assert!(vcx.debug_bounds("history").is_some());
}
