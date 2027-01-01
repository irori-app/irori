use super::*;
use gpui_kit::{AppContext as _, TestAppContext};

#[derive(Default)]
struct Owner {
    history: BackdropHistory,
    expired: u32,
}
impl Owner {
    fn expire(&mut self, _: &mut Context<Self>) {
        self.history.clear_previous();
        self.expired += 1;
    }
}

#[gpui_kit::test]
fn reducing_motion_without_changing_art_drops_the_layer_and_its_deadline(cx: &mut TestAppContext) {
    let owner = cx.update(|cx| cx.new(|_| Owner::default()));
    cx.update(|cx| {
        cx.set_reduce_motion(false);
        owner.update(cx, |view, cx| {
            assert_eq!(view.history.sync(Some("a"), cx, Owner::expire), None);
            assert_eq!(
                view.history.sync(Some("b"), cx, Owner::expire).as_deref(),
                Some("a")
            );
        });
    });
    cx.run_until_parked();
    for reduced in [true, false] {
        cx.update(|cx| {
            cx.set_reduce_motion(reduced);
            owner.update(cx, |view, cx| {
                assert_eq!(view.history.sync(Some("b"), cx, Owner::expire), None);
            });
        });
    }
    cx.executor().advance_clock(STANDARD * 2);
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(owner.read(cx).expired, 0));
}

#[gpui_kit::test]
fn switch_is_resolved_once_and_never_queues_or_replays_late_art(cx: &mut TestAppContext) {
    let owner = cx.update(|cx| cx.new(|_| Owner::default()));
    cx.update(|cx| {
        cx.set_reduce_motion(false);
        owner.update(cx, |view, cx| {
            let now = std::time::Instant::now();
            let mut resolutions = 0;
            let mut draw = |ms, key, immediate| {
                view.history.transition(
                    Some(key),
                    now + Duration::from_millis(ms),
                    immediate,
                    cx,
                    |_| {
                        resolutions += 1;
                        Some(BackdropCurve::new(Duration::from_millis(200), |dt| {
                            dt.as_secs_f32() * 5.
                        }))
                    },
                    Owner::expire,
                )
            };
            assert!(draw(0, "a", false).previous.is_none());
            assert_eq!(draw(1, "b", false).opacity, 0.);
            assert!((draw(101, "b", false).opacity - 0.5).abs() < 0.001);
            assert_eq!(draw(102, "c", false).previous.as_deref(), Some("b"));
            for (ms, key) in [(120, "b"), (150, "c"), (205, "b")] {
                assert_eq!(draw(ms, key, false).opacity, 1.);
            }
            assert!(draw(306, "b", false).previous.is_none());
            assert_eq!(draw(402, "d", false).previous.as_deref(), Some("b"));
            assert!(draw(602, "d", false).previous.is_none());
            assert!(draw(603, "e", true).previous.is_none());
            assert!(draw(604, "e", false).previous.is_none());
            assert_eq!(resolutions, 3);
        });
    });
    cx.run_until_parked();
    cx.executor().advance_clock(STANDARD * 4);
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(owner.read(cx).expired, 0));
}

#[gpui_kit::test]
fn missing_art_expires_once_even_without_redraws(cx: &mut TestAppContext) {
    let owner = cx.update(|cx| cx.new(|_| Owner::default()));
    let start = std::time::Instant::now();
    for (i, key) in ["a", "b", "c"].into_iter().enumerate() {
        cx.update(|cx| {
            cx.set_reduce_motion(false);
            owner.update(cx, |v, cx| {
                v.history.transition(
                    Some(key),
                    start + Duration::from_millis(i as u64 * 100),
                    false,
                    cx,
                    |_| Some(BackdropCurve::native()),
                    Owner::expire,
                );
            });
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
    }
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(owner.read(cx).expired, 0, "the old deadline fired"));
    cx.executor().advance_clock(Duration::from_millis(41));
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(owner.read(cx).expired, 1));
    cx.update(|cx| {
        owner.update(cx, |v, cx| {
            assert!(v.history.sync(Some("c"), cx, Owner::expire).is_none())
        })
    });
}
