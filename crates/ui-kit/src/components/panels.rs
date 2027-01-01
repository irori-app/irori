//! Native panel elements shared with read-only Studio samples. No feature
//! model, callbacks, paths or account data are retained by these builders.
use crate::components::{CapsuleTab, CapsuleTabs};
use gpui_kit::{
    AnyElement, Div, Hsla, ParentElement as _, SharedString, Styled as _,
    component::{StyledExt as _, h_flex},
    div, px, relative, rems,
};

pub fn emulator_tabs(
    platforms: SharedString,
    catalog: SharedString,
    selected: usize,
    tab_badge: Option<SharedString>,
) -> CapsuleTabs {
    CapsuleTabs::new("emulators-view-tabs")
        .selected_index(selected)
        .child(
            CapsuleTab::new(platforms)
                .icon(gpui_kit::assets::IconName::LayoutGrid)
                .debug_selector("emulators-tab-platforms"),
        )
        .child(
            CapsuleTab::new(catalog)
                .icon(gpui_kit::assets::IconName::Package)
                .opt_badge(tab_badge)
                .debug_selector("emulators-tab-catalog"),
        )
}

pub fn section_title(title: SharedString) -> Div {
    div().text_sm().font_semibold().child(title)
}
pub fn progress_bar(fraction: f32, height_rem: f32, min_frac: f32, fill: Hsla, track: Hsla) -> Div {
    div()
        .w_full()
        .h(rems(height_rem))
        .rounded_full()
        .bg(track)
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(fraction.clamp(0., 1.).max(min_frac)))
                .rounded_full()
                .bg(fill),
        )
}
/// Progressive bar opacity brightening from the oldest visible bar (`0.22`)
/// to the newest bar (`1.0`).
pub fn bar_opacity(index: usize, count: usize) -> f32 {
    if count <= 1 {
        1.0
    } else {
        0.22 + (index as f32 / (count - 1) as f32) * 0.78
    }
}

pub const TELEMETRY_BARS: usize = 32;
pub fn rate_chart(bars: &[u64], ceil: u64, primary: Hsla, inset: f32) -> Div {
    let count = bars.len();
    let leading_empty = TELEMETRY_BARS.saturating_sub(count);
    h_flex()
        .relative()
        .size_full()
        .items_end()
        .gap_1()
        .pr(rems(inset))
        .children((0..leading_empty).map(|_| div().flex_1().h(px(0.))))
        .children(bars.iter().enumerate().map(|(ix, &sample)| {
            let frac = (sample as f64 / ceil.max(1) as f64).clamp(0.04, 1.) as f32;
            div()
                .flex_1()
                .h(relative(frac))
                .rounded_t(rems(0.2))
                .bg(primary.opacity(bar_opacity(ix, count)))
        }))
}

/// Place native controls in flow. Never shrink their height or clip focus.
/// The host can keep its original layout if no preference is active.
pub fn panel_pair(
    rows_first: bool,
    gap: f32,
    split: bool,
    summary: AnyElement,
    rows: AnyElement,
) -> Div {
    let pair = if rows_first {
        [rows, summary]
    } else {
        [summary, rows]
    };
    let body = div().flex().w_full().min_w_0().gap(rems(gap));
    if split {
        body.flex_row()
            .items_start()
            .children(pair.map(|v| div().min_w_0().flex_1().child(v)))
    } else {
        body.flex_col().children(pair)
    }
}
