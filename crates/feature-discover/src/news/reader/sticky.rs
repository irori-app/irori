//! Reader position tracking and sidebar layout.
use super::*;
pub(in crate::news) use irori_ui::style::pinned_rail as pin;

pub(super) fn track_section(
    press: bool,
    current: Option<usize>,
    scroll: ScrollHandle,
    offsets: Rc<RefCell<HashMap<usize, Pixels>>>,
    cx: &Context<NewsSection>,
) -> impl IntoElement + use<> {
    let view = cx.entity().downgrade();
    // Read after all heading anchors have been measured, including late-loading images.
    gpui_kit::canvas(
        |_, _, _| (),
        move |_, _, _, cx| {
            let y = -scroll.offset().y;
            let max = scroll.max_offset().y;
            let end = max > px(0.) && y >= max - px(1.);
            let next = offsets
                .borrow()
                .iter()
                .filter(|(_, top)| end || **top <= y + px(18.))
                .map(|(&idx, _)| idx)
                .max();
            if current != next {
                let anchors = Rc::clone(&offsets);
                cx.defer(move |cx| {
                    if let Err(error) = view.update(cx, |this, cx| {
                        if next.is_some_and(|idx| !anchors.borrow().contains_key(&idx)) {
                            return;
                        }
                        let active = if press {
                            &mut this.gaming.active_heading
                        } else {
                            &mut this.my_games.active_heading
                        };
                        if *active == current {
                            *active = next;
                            let pos = next.map_or(0, |idx| {
                                anchors.borrow().keys().filter(|&&n| n < idx).count()
                            });
                            let handle = if press {
                                &this.gaming_toc_scroll
                            } else {
                                &this.my_games_toc_scroll
                            };
                            handle.scroll_to_item(pos);
                            cx.notify();
                        }
                    }) {
                        tracing::debug!("Reader closed: {error}");
                    }
                });
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size(px(1.))
}
