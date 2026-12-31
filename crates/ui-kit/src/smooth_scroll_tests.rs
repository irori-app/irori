use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::v_virtual_list;
use gpui_kit::{
    AppContext as _, Bounds, Context, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, ParentElement as _, Render, ScrollDelta, ScrollWheelEvent, Styled as _,
    TestAppContext, TouchPhase, VisualTestContext, Window, WindowBounds, WindowOptions, div, point,
    px, size,
};

use super::{
    EXTERNAL_DRIFT_PX, MAX_DT_SECS, SETTLE_EPSILON_PX, SmoothScrollCore,
    SmoothVirtualListScrollHandle, StepOutcome,
};

#[test]
fn exponential_decay_is_frame_rate_independent_and_monotonic() {
    let run = |steps: usize, total_secs: f32| {
        let mut core = SmoothScrollCore::default();
        let now = Instant::now();
        assert!(core.add_wheel_delta(0.0, 1000.0, -120.0, now));
        let dt = total_secs / steps as f32;
        let mut prev = 0.0_f32;
        for _ in 0..steps {
            match core.step(dt, 1000.0) {
                StepOutcome::Moved(y) | StepOutcome::Settled(y) => {
                    assert!(
                        y <= prev + 1e-4 && y >= -120.0 - 1e-4,
                        "must move monotonically without overshoot: prev={prev} next={y}"
                    );
                    prev = y;
                }
                StepOutcome::Idle | StepOutcome::Waiting => {}
            }
        }
        prev
    };

    let y_60 = run(6, 0.1);
    let y_120 = run(12, 0.1);
    let y_240 = run(24, 0.1);
    assert!(
        (y_60 - y_120).abs() < 0.5 && (y_120 - y_240).abs() < 0.5,
        "frame-rate divergence: 60Hz={y_60}, 120Hz={y_120}, 240Hz={y_240}"
    );
    assert!(
        y_60 < -90.0 && y_60 > -115.0,
        "expected ~84% travel in 100ms, got {y_60}"
    );
}

#[test]
fn settles_cleanly_and_terminates_without_overshoot() {
    let mut core = SmoothScrollCore::default();
    let now = Instant::now();
    assert!(core.add_wheel_delta(0.0, 1000.0, -60.0, now));
    let mut settled_at = None;
    for frame in 1..=60 {
        match core.step(1.0 / 60.0, 1000.0) {
            StepOutcome::Settled(y) => {
                assert_eq!(y, -60.0);
                settled_at = Some(frame);
                break;
            }
            StepOutcome::Moved(y) => {
                assert!(y < 0.0 && y > -60.0, "frame {frame}: {y}");
            }
            other => panic!("unexpected outcome {other:?} on frame {frame}"),
        }
    }
    let frames = settled_at.expect("must settle within 1 second");
    assert!(frames <= 25, "should settle crisply, took {frames} frames");
    assert!(!core.active);
    assert_eq!(core.step(1.0 / 60.0, 1000.0), StepOutcome::Idle);
}

#[test]
fn rapid_notches_accumulate_and_reversal_pivots_from_current_position() {
    let mut core = SmoothScrollCore::default();
    let now = Instant::now();
    assert!(core.add_wheel_delta(0.0, 1000.0, -60.0, now));
    assert!(core.add_wheel_delta(0.0, 1000.0, -60.0, now));
    assert!(core.add_wheel_delta(0.0, 1000.0, -60.0, now));
    assert_eq!(core.target_y, -180.0);

    // Advance partway down.
    let mid = match core.step(0.03, 1000.0) {
        StepOutcome::Moved(y) => y,
        other => panic!("expected Moved, got {other:?}"),
    };
    assert!(mid < -30.0 && mid > -120.0, "mid={mid}");

    // Immediately flick UP 1 notch (+60 px): must pivot from `mid`, NOT `-180 + 60 = -120`.
    assert!(core.add_wheel_delta(mid, 1000.0, 60.0, now));
    assert!(
        (core.target_y - (mid + 60.0).min(0.0)).abs() < 1e-4,
        "reversal must pivot from current position {mid}: target={}",
        core.target_y
    );
}

#[test]
fn boundary_clamping_and_edge_no_op_schedule_zero_work() {
    let mut core = SmoothScrollCore::default();
    let now = Instant::now();
    // Already at top scrolling up -> no-op.
    assert!(!core.add_wheel_delta(0.0, 500.0, 60.0, now));
    assert!(!core.active);

    // Already at bottom scrolling down -> no-op.
    assert!(!core.add_wheel_delta(-500.0, 500.0, -60.0, now));
    assert!(!core.active);

    // Non-scrollable content (max_y == 0) -> no-op.
    assert!(!core.add_wheel_delta(0.0, 0.0, -60.0, now));
    assert!(!core.active);

    // Oversized delta clamps to -max_y.
    assert!(core.add_wheel_delta(-480.0, 500.0, -200.0, now));
    assert_eq!(core.target_y, -500.0);

    // Shrink max_y mid-glide (window grew taller): step re-clamps target cleanly.
    let outcome = core.step(0.016, 480.0);
    assert_eq!(outcome, StepOutcome::Settled(-480.0));
    assert!(!core.active);
}

#[test]
fn max_dt_clamp_prevents_stall_teleport_and_drift_detects_external_changes() {
    let mut core = SmoothScrollCore::default();
    let now = Instant::now();
    assert!(core.add_wheel_delta(0.0, 1000.0, -200.0, now));

    // A 5-second hitch is clamped to MAX_DT_SECS, not an instant jump to -200.
    let expected_alpha = 1.0 - (-MAX_DT_SECS / super::TAU_SECS).exp();
    let moved = match core.step(5.0, 1000.0) {
        StepOutcome::Moved(y) => y,
        other => panic!("expected clamped Moved, got {other:?}"),
    };
    assert!(
        (moved - (-200.0 * expected_alpha)).abs() < 0.01,
        "moved={moved}"
    );
    assert!(!core.has_external_drift(moved + SETTLE_EPSILON_PX * 0.5));
    assert!(core.has_external_drift(moved - EXTERNAL_DRIFT_PX - 0.5));
}

struct SmoothHarness {
    scroll: SmoothVirtualListScrollHandle,
    sizes: Rc<Vec<gpui_kit::Size<gpui_kit::Pixels>>>,
    wheel_calls: usize,
    show_occluder: bool,
}

impl Render for SmoothHarness {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = v_virtual_list(
            cx.entity(),
            "smooth-harness-list",
            self.sizes.clone(),
            |_, range, _, _| range.map(|_| div().w_full().h(px(40.))).collect::<Vec<_>>(),
        )
        .track_scroll(&self.scroll)
        .size_full();
        let wrapped = self.scroll.wrap(
            true,
            list,
            |this, _, _| {
                this.wheel_calls += 1;
            },
            cx,
        );
        let mut root = div()
            .relative()
            .w(px(300.))
            .h(px(200.))
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.scroll.cancel()))
            .child(wrapped);
        if self.show_occluder {
            root = root.child(
                div()
                    .id("smooth-harness-occluder")
                    .occlude()
                    .absolute()
                    .top(px(20.))
                    .left(px(20.))
                    .w(px(100.))
                    .h(px(100.)),
            );
        }
        root
    }
}

fn open_harness(cx: &mut TestAppContext) -> (gpui_kit::Entity<SmoothHarness>, VisualTestContext) {
    cx.update(gpui_kit::init);
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(300.), px(200.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |_, cx| {
            cx.new(|_| SmoothHarness {
                scroll: SmoothVirtualListScrollHandle::new(),
                sizes: Rc::new(vec![size(px(300.), px(40.)); 40]),
                wheel_calls: 0,
                show_occluder: false,
            })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    (view, vcx)
}

#[gpui_kit::test]
fn idle_pixels_reduce_motion_and_cancellation_schedule_zero_frames(cx: &mut TestAppContext) {
    let (view, mut vcx) = open_harness(cx);

    let tick = |vcx: &mut VisualTestContext| {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.simulate_next_frame(cx))
    };

    // 1. Idle: zero frames scheduled.
    assert_eq!(tick(&mut vcx), 0);

    // 2. Pixel delta (trackpad/MiddleScroll): instant offset, zero scheduled frames.
    vcx.simulate_event(ScrollWheelEvent {
        position: point(px(150.), px(100.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-80.))),
        modifiers: Default::default(),
        touch_phase: TouchPhase::Moved,
    });
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    let after_pixels = vcx.read(|cx| view.read(cx).scroll.offset().y);
    assert_eq!(after_pixels, px(-80.));
    assert_eq!(tick(&mut vcx), 0);

    // 3. Horizontal-only Lines delta: passes through without moving vertically or scheduling a glide.
    vcx.simulate_event(ScrollWheelEvent {
        position: point(px(150.), px(100.)),
        delta: ScrollDelta::Lines(point(-3.0, 0.0)),
        modifiers: Default::default(),
        touch_phase: TouchPhase::Moved,
    });
    assert_eq!(vcx.read(|cx| view.read(cx).scroll.offset().y), px(-80.));
    assert_eq!(tick(&mut vcx), 0);

    // 4. Discrete vertical Lines delta: intercepts native jump and schedules 1 frame.
    vcx.simulate_event(ScrollWheelEvent {
        position: point(px(150.), px(100.)),
        delta: ScrollDelta::Lines(point(0.0, -3.0)),
        modifiers: Default::default(),
        touch_phase: TouchPhase::Moved,
    });
    let immediate = vcx.read(|cx| view.read(cx).scroll.offset().y);
    assert_eq!(
        immediate,
        px(-80.),
        "discrete notch must not teleport before the first animation frame"
    );

    // Backdate `last_tick` by 20ms so stepping is 100% deterministic without sleeping.
    vcx.update(|_, cx| {
        view.update(cx, |v, _| {
            v.scroll.smooth.state.borrow_mut().core.last_tick =
                Instant::now() - Duration::from_millis(20);
        });
    });
    assert_eq!(tick(&mut vcx), 1);
    let mid = vcx.read(|cx| view.read(cx).scroll.offset().y);
    assert!(
        mid < px(-80.) && mid > px(-160.),
        "expected smooth intermediate offset, got {mid:?}"
    );

    // 5. External offset change (raw base_handle mutation, e.g. resize clamp) cancels active glide.
    vcx.update(|_, cx| {
        view.update(cx, |v, _| {
            v.scroll.base_handle().set_offset(point(px(0.), px(-400.)));
        });
    });
    assert_eq!(tick(&mut vcx), 1); // consumes already-scheduled callback and cancels
    assert_eq!(tick(&mut vcx), 0); // zero further frames
    assert_eq!(
        vcx.read(|cx| view.read(cx).scroll.offset().y),
        px(-400.),
        "external offset must not be overwritten"
    );

    // 6. MouseDown cancels an active glide immediately.
    vcx.simulate_event(ScrollWheelEvent {
        position: point(px(150.), px(100.)),
        delta: ScrollDelta::Lines(point(0.0, -3.0)),
        modifiers: Default::default(),
        touch_phase: TouchPhase::Moved,
    });
    vcx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: point(px(150.), px(100.)),
        ..Default::default()
    });
    assert_eq!(tick(&mut vcx), 1); // pending callback sees active == false
    assert_eq!(tick(&mut vcx), 0);
    assert_eq!(vcx.read(|cx| view.read(cx).scroll.offset().y), px(-400.));

    // 7. Pixel delta cancels an active Lines glide immediately.
    vcx.simulate_event(ScrollWheelEvent {
        position: point(px(150.), px(100.)),
        delta: ScrollDelta::Lines(point(0.0, -3.0)),
        modifiers: Default::default(),
        touch_phase: TouchPhase::Moved,
    });
    vcx.simulate_event(ScrollWheelEvent {
        position: point(px(150.), px(100.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-15.))),
        modifiers: Default::default(),
        touch_phase: TouchPhase::Moved,
    });
    assert_eq!(tick(&mut vcx), 1); // pending callback sees active == false
    assert_eq!(tick(&mut vcx), 0);
    assert_eq!(vcx.read(|cx| view.read(cx).scroll.offset().y), px(-415.));

    // 8. Occluded overlay blocks wheel interception cleanly.
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.show_occluder = true;
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    let calls_before = vcx.read(|cx| view.read(cx).wheel_calls);
    vcx.simulate_event(ScrollWheelEvent {
        position: point(px(50.), px(50.)),
        delta: ScrollDelta::Lines(point(0.0, -3.0)),
        modifiers: Default::default(),
        touch_phase: TouchPhase::Moved,
    });
    assert_eq!(vcx.read(|cx| view.read(cx).wheel_calls), calls_before);
    assert_eq!(tick(&mut vcx), 0);

    // 9. reduce_motion(true): instant jump, 0 frames scheduled.
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    vcx.simulate_event(ScrollWheelEvent {
        position: point(px(200.), px(150.)),
        delta: ScrollDelta::Lines(point(0.0, -3.0)),
        modifiers: Default::default(),
        touch_phase: TouchPhase::Moved,
    });
    assert_eq!(tick(&mut vcx), 0);
    assert!(
        vcx.read(|cx| view.read(cx).scroll.offset().y) < px(-415.),
        "reduce_motion must scroll instantaneously via native GPUI handler"
    );
}
