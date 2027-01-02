//! How Big Picture's top bar shares its width. Every piece is measured with
//! the real font, language and interface size, and the bar gives up detail in
//! a fixed order until all of it fits, so no piece ever covers another. A
//! game's tabs move to a row of their own when the bar is too narrow.

use gpui_kit::component::{StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Div, ElementId, FontWeight, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    Window, div, px, rems,
};

use crate::colors::Colors;

/// Height of the pills and tabs in the bar, in rem.
pub const ITEM_H: f32 = 2.4;
/// Space between the bar's three groups, and between pieces of a group.
pub const GROUP_GAP: f32 = 1.5;
pub const PIECE_GAP: f32 = 0.75;
/// Space between the readings inside the system capsule.
pub const READING_GAP: f32 = 1.0;
/// Widest a game's title, a running game and the readings get, in rem.
pub const TITLE_MAX: f32 = 26.0;
pub const RUNNING_MAX: f32 = 16.0;
pub const DOWNLOADS_MAX: f32 = 13.0;
pub const OUTPUT_MAX: f32 = 14.0;
pub const MEDIA_MAX: f32 = 13.0;

const TITLE_MIN: f32 = 8.0;
const MARK: f32 = 2.7;
const BACK: f32 = 2.8;
const ICON: f32 = 1.25;
const OFFLINE_COMPACT: f32 = 2.5;
const RUNNING_COMPACT: f32 = 3.9;
const MEDIA_COMPACT: f32 = 4.2;
const CAPSULE_PAD: f32 = 1.8;
const GLYPH: f32 = 3.1;
const TAB_GAP: f32 = 0.375;
/// Measured text may round up by a fraction of a pixel per piece.
const SLACK: f32 = 0.5;

/// What the bar has to show, as widths in rem. `0` leaves a piece out.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TopBarNeeds {
    /// Room between the gutters.
    pub width: f32,
    pub wordmark: f32,
    /// The open page's title.
    pub title: f32,
    /// The tabs' labels with their padding, their counts, and how many.
    pub tabs: f32,
    pub badges: f32,
    pub tab_count: usize,
    /// Whether the tabs may take a row of their own.
    pub tabs_may_drop: bool,
    pub running: f32,
    pub offline: f32,
    pub media: f32,
    pub downloads: f32,
    pub output: f32,
    pub battery: f32,
    pub clock: f32,
}

/// Which form each piece of the bar takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TopBarPlan {
    /// The tabs sit below the bar instead of in it.
    pub tabs_below: bool,
    /// Both sides take the same width, so the tabs sit mid-screen.
    pub centred: bool,
    pub wordmark: bool,
    /// Width for the page's title, `0` to leave it out.
    pub title: f32,
    pub glyphs: bool,
    pub badges: bool,
    pub running_label: bool,
    pub offline_label: bool,
    pub media_label: bool,
    pub media: bool,
    pub downloads_label: bool,
    pub output_label: bool,
    pub output: bool,
    pub battery_controller: bool,
}

fn join(widths: &[f32], gap: f32) -> f32 {
    let shown = widths.iter().filter(|w| **w > 0.0);
    let count = shown.clone().count();
    shown.sum::<f32>() + count.saturating_sub(1) as f32 * gap
}

fn either(full: f32, labelled: bool, compact: f32) -> f32 {
    if labelled { full } else { full.min(compact) }
}

impl TopBarNeeds {
    fn full(&self) -> TopBarPlan {
        TopBarPlan {
            tabs_below: false,
            centred: false,
            wordmark: true,
            title: self.title.min(TITLE_MAX),
            glyphs: true,
            badges: true,
            running_label: true,
            offline_label: true,
            media_label: true,
            media: true,
            downloads_label: true,
            output_label: true,
            output: true,
            battery_controller: true,
        }
    }

    fn left(&self, p: &TopBarPlan) -> f32 {
        let brand = MARK + if p.wordmark { self.wordmark } else { 0.0 };
        let page = if self.title > 0.0 {
            BACK + p.title
        } else {
            0.0
        };
        let running = either(self.running, p.running_label, RUNNING_COMPACT);
        join(&[brand, page, running], PIECE_GAP)
    }

    fn right(&self, p: &TopBarPlan) -> f32 {
        let output = if p.output {
            either(self.output, p.output_label, ICON)
        } else {
            0.0
        };
        let battery = if p.battery_controller {
            self.battery
        } else {
            (self.battery - ICON - 0.5).max(0.0)
        };
        let readings = join(
            &[
                either(self.downloads, p.downloads_label, ICON),
                output,
                battery,
                self.clock,
            ],
            READING_GAP,
        );
        let media = if p.media {
            either(self.media, p.media_label, MEDIA_COMPACT)
        } else {
            0.0
        };
        join(
            &[
                either(self.offline, p.offline_label, OFFLINE_COMPACT),
                media,
                CAPSULE_PAD + readings,
            ],
            PIECE_GAP,
        )
    }

    fn strip(&self, p: &TopBarPlan) -> f32 {
        if self.tab_count == 0 {
            return 0.0;
        }
        self.tabs
            + if p.badges { self.badges } else { 0.0 }
            + if p.glyphs { 2.0 * GLYPH } else { 0.0 }
            + (self.tab_count + 1) as f32 * TAB_GAP
    }

    /// Room left over, negative when the pieces don't fit.
    fn spare(&self, p: &TopBarPlan) -> f32 {
        let tabs = if p.tabs_below { 0.0 } else { self.strip(p) };
        self.width - SLACK - join(&[self.left(p), tabs, self.right(p)], GROUP_GAP)
    }

    /// Whether the tabs fit in the exact middle, between both sides.
    fn centres(&self, p: &TopBarPlan) -> bool {
        let side = self.left(p).max(self.right(p));
        2.0 * (side + GROUP_GAP) + self.strip(p) <= self.width - SLACK
    }

    fn squeeze(&self, mut p: TopBarPlan) -> (TopBarPlan, bool) {
        const STEPS: [fn(&mut TopBarPlan); 12] = [
            |p| p.output_label = false,
            |p| p.wordmark = false,
            |p| p.downloads_label = false,
            |p| p.title = p.title.min(TITLE_MIN),
            |p| p.media_label = false,
            |p| p.battery_controller = false,
            |p| p.offline_label = false,
            |p| p.running_label = false,
            |p| {
                if !p.tabs_below {
                    p.badges = false;
                }
            },
            |p| p.title = 0.0,
            |p| p.output = false,
            |p| p.media = false,
        ];
        for step in STEPS {
            if self.spare(&p) >= 0.0 {
                break;
            }
            step(&mut p);
        }
        // What the last step freed goes back to a shortened title.
        let spare = self.spare(&p);
        if p.title > 0.0 && spare > 0.0 {
            p.title = (p.title + spare).min(self.title).min(TITLE_MAX);
        }
        (p, spare >= 0.0)
    }

    /// The form each piece takes at this width.
    pub fn plan(&self) -> TopBarPlan {
        let (mut p, _) = if self.tabs_may_drop {
            let (inline, fits) = self.squeeze(self.full());
            // Tabs never cost the page its title or their own counts.
            if fits && inline.badges && inline.title >= self.title.min(TITLE_MIN) {
                (inline, true)
            } else {
                self.squeeze(TopBarPlan {
                    tabs_below: true,
                    ..self.full()
                })
            }
        } else {
            let (p, fits) = self.squeeze(self.full());
            if fits {
                (p, true)
            } else {
                self.squeeze(TopBarPlan {
                    glyphs: false,
                    ..self.full()
                })
            }
        };
        if p.tabs_below {
            p.badges = self.strip(&p) <= self.width - SLACK;
            p.glyphs = self.strip(&p) <= self.width - SLACK;
        } else if self.tab_count > 0 {
            // Tabs in the middle of the screen beat the output's name.
            let short = TopBarPlan {
                output_label: false,
                ..p
            };
            if self.centres(&p) {
                p.centred = true;
            } else if self.centres(&short) {
                p = TopBarPlan {
                    centred: true,
                    ..short
                };
            }
        }
        p
    }
}

/// Measures the bar's text in the font Big Picture draws with.
pub struct BarText<'a> {
    pub window: &'a Window,
    pub family: SharedString,
}

impl BarText<'_> {
    /// Width in rem of `text` at `size` rem.
    pub fn width(&self, text: &SharedString, size: f32, weight: FontWeight) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        // Shaping takes a single line.
        let line = if text.contains('\n') {
            SharedString::from(text.replace('\n', " "))
        } else {
            text.clone()
        };
        let mut style = self.window.text_style();
        style.font_family = self.family.clone();
        style.font_weight = weight;
        let run = style.to_run(line.len());
        let rem = self.window.rem_size();
        self.window
            .text_system()
            .shape_line(line, rem * size, &[run], None)
            .width
            / rem
    }
}

/// Horizontal padding of a tab, both sides, in rem.
pub const TAB_PAD: f32 = 1.5;

/// Width in rem a tab's count adds to it.
pub fn badge_width(text: &BarText, badge: &SharedString) -> f32 {
    text.width(badge, 0.75, FontWeight::BOLD) + 0.75 + 0.375
}

/// One tab, in the bar or below it. The label sits on the bar's centre line
/// and the marker under it, so tabs line up with everything beside them.
pub fn top_tab(
    id: impl Into<ElementId>,
    label: SharedString,
    badge: Option<SharedString>,
    (selected, focused): (bool, bool),
    c: Colors,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .role(Role::Tab)
        .aria_label(label.clone())
        .aria_selected(selected)
        .relative()
        .min_w_0()
        .h(rems(ITEM_H))
        .px(rems(TAB_PAD / 2.0))
        .gap_1p5()
        .items_center()
        .justify_center()
        .rounded_lg()
        .border_1()
        .border_color(if focused {
            c.primary.opacity(0.65)
        } else {
            gpui_kit::transparent_black()
        })
        .cursor_pointer()
        .text_base()
        .when(focused, |d| d.bg(c.primary.opacity(0.16)))
        .map(|d| {
            if selected {
                d.font_bold().text_color(c.foreground)
            } else {
                d.font_semibold()
                    .text_color(c.foreground.opacity(0.72))
                    .hover(|s| s.text_color(c.foreground))
            }
        })
        .child(div().min_w_0().truncate().child(label))
        .when_some(badge, |d, badge| {
            d.child(
                div()
                    .flex_shrink_0()
                    .px_1p5()
                    .py_0p5()
                    .rounded_full()
                    .bg(if selected {
                        c.primary.opacity(0.24)
                    } else {
                        c.foreground.opacity(0.10)
                    })
                    .text_xs()
                    .font_bold()
                    .text_color(if selected {
                        c.foreground
                    } else {
                        c.foreground.opacity(0.72)
                    })
                    .child(badge),
            )
        })
        .when(selected, |d| {
            d.child(
                h_flex()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .w_full()
                    .justify_center()
                    .child(div().w(rems(1.5)).h(px(3.)).rounded_full().bg(c.primary)),
            )
        })
}

/// A clickable frosted pill of the bar.
pub fn top_pill(
    id: &'static str,
    aria: SharedString,
    (bg, border, fg): (gpui_kit::Hsla, gpui_kit::Hsla, gpui_kit::Hsla),
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .role(Role::Button)
        .aria_label(aria)
        .flex_shrink_0()
        .h(rems(ITEM_H))
        .px_3()
        .gap_2()
        .items_center()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
        .cursor_pointer()
        .text_sm()
        .text_color(fg)
}

/// The row of tabs between the shoulder buttons' glyphs.
pub fn tab_strip(
    id: &'static str,
    prev: Option<AnyElement>,
    tabs: Vec<AnyElement>,
    next: Option<AnyElement>,
) -> AnyElement {
    h_flex()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::TabList)
        .min_w_0()
        .h(rems(ITEM_H))
        .gap(rems(TAB_GAP))
        .items_center()
        .children(prev)
        .children(tabs)
        .children(next)
        .into_any_element()
}

#[cfg(test)]
#[path = "top_bar_tests.rs"]
mod tests;
