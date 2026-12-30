//! Parts of a modpack's page: its description and the virtualized list of
//! the mods it holds.

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement as _, ObjectFit,
    ParentElement as _, SharedString, Styled as _, StyledImage as _, Window, div, rems,
    uniform_list,
};
use irori_ui::components::{art_img_cover, physical_width};
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;

use crate::rich_text::rich_text_keyed;

/// Height of one mod's row, in rems.
pub const ROW_REMS: f32 = 3.9;

/// Height of the description or mod list below the header, in rems.
pub fn body_height(window: &Window) -> f32 {
    let rem = f32::from(window.rem_size()).max(1.0);
    let height = f32::from(irori_ui::style::visible_size(window).height) / rem;
    (height - 28.0).clamp(10.0, 30.0)
}

/// The non-empty parts, joined for one line.
pub fn joined(parts: &[&str]) -> SharedString {
    let text: Vec<&str> = parts
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .collect();
    text.join(" · ").into()
}

/// The description (Markdown), scrolling.
pub fn overview_body(key: String, description: &str, height: f32, cx: &App) -> AnyElement {
    let text = (!description.trim().is_empty()).then(|| rich_text_keyed(key, description));
    surface_box(cx)
        .w_full()
        .h(rems(height))
        .overflow_hidden()
        .child(
            div()
                .size_full()
                .overflow_y_scrollbar()
                .child(v_flex().w_full().gap_3().p_3().text_sm().children(text)),
        )
        .into_any_element()
}

/// One mod of the list.
pub struct ModRow {
    pub image: Option<String>,
    pub name: SharedString,
    pub detail: SharedString,
    pub size: u64,
}

pub fn mod_row(row: ModRow, window: &Window, cx: &mut App) -> AnyElement {
    let art_rems = rems(2.9);
    let px = physical_width(art_rems, window).min(192);
    let art = row
        .image
        .as_deref()
        .and_then(|url| art_img_cover(url, px, px, false, cx));
    let c = UiColors::of(cx);
    let radius = cx.theme().radius;
    h_flex()
        .w_full()
        .h(rems(ROW_REMS))
        .px_3()
        .gap_3()
        .items_center()
        .border_b_1()
        .border_color(c.hairline)
        .child(
            div()
                .w(art_rems)
                .h(art_rems)
                .flex_shrink_0()
                .rounded(radius)
                .overflow_hidden()
                .bg(c.muted_bg)
                .children(art.map(|img| img.size_full().object_fit(ObjectFit::Cover))),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().truncate().text_sm().child(row.name))
                .child(muted_xs(row.detail, cx).truncate()),
        )
        .children(
            (row.size > 0)
                .then(|| muted_xs(irori_core::util::format_bytes(row.size), cx).flex_shrink_0()),
        )
        .into_any_element()
}

/// The virtualized mod list.
pub fn mod_list<V: 'static>(
    id: &'static str,
    count: usize,
    height: f32,
    cx: &mut Context<V>,
    render: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) -> AnyElement + 'static,
) -> AnyElement {
    let list = uniform_list(
        id,
        count,
        cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
            range.map(|ix| render(this, ix, window, cx)).collect()
        }),
    )
    .size_full();
    surface_box(cx)
        .id((id, 0usize))
        .w_full()
        .h(rems(height))
        .overflow_hidden()
        .child(list)
        .into_any_element()
}

fn muted_xs(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(UiColors::of(cx).muted)
        .child(text.into())
}
