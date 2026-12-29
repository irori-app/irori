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
