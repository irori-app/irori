//! The tile of a Nexus Mods collection, in the mod store and the game page's
//! collections dialog.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, ObjectFit, ParentElement as _,
    Stateful, Styled as _, StyledImage as _, div, rems,
};
use irori_services_mods::CollectionSummary;
use irori_ui::components::{ArtImage, Pill, PillTone, art_image};
use irori_ui::i18n::t_args;
use irori_ui::theme::UiColors;

use crate::common::{card as surface_card, muted_xs};

/// The tile with `footer` (the installed mark and its buttons) at the bottom;
/// the caller adds the click handler.
pub(crate) fn collection_tile(
    id: (&'static str, usize),
    item: &CollectionSummary,
    footer: Option<AnyElement>,
    cx: &mut App,
) -> Stateful<Div> {
    let c = UiColors::of(cx);
    let radius = cx.theme().radius;
    let picture = div()
        .w_full()
        .h(rems(8.5))
        .flex_shrink_0()
        .rounded(radius)
        .overflow_hidden()
        .bg(c.muted_bg);
    let art = item
        .image
        .as_deref()
        .map_or(ArtImage::Missing, |url| art_image(url, 320, false, cx));
    let compact = matches!(art, ArtImage::Missing);
    let picture = match art {
        ArtImage::Ready(img) => {
            picture.child(img.size_full().rounded(radius).object_fit(ObjectFit::Cover))
        }
        ArtImage::Loading => picture,
        ArtImage::Missing => div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(mods_emblem(IconName::Package, cx)),
    };
    let stats = t_args(
        "manage.mod_store.collections.card_stats",
        &[
            ("mods", &item.mods.to_string()),
            ("size", &irori_core::util::format_bytes(item.size_bytes)),
        ],
    );
    let selector = ElementId::from(id).to_string();
    surface_card(cx)
        .debug_selector(move || selector)
        .id(id)
        .w_full()
        .flex_shrink_0()
        .gap_2()
        .cursor_pointer()
        .child(
            if compact {
                h_flex().items_center().gap_3()
            } else {
                v_flex().gap_2()
            }
            .w_full()
            .child(picture)
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .when(!compact, |d| d.flex_none().w_full())
                    .flex_shrink_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .truncate()
                            .child(item.name.clone()),
                    )
                    .child(muted_xs(item.author.clone(), cx).truncate()),
            ),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .justify_between()
                .gap_2()
                .child(muted_xs(stats, cx))
                .when(item.adult, |r| {
                    r.child(Pill::tonal("18+".into(), PillTone::Warning))
                }),
        )
        .children(footer)
}

pub(crate) fn mods_emblem(icon: IconName, cx: &App) -> Div {
    let c = UiColors::of(cx);
    div()
        .size(rems(3.5))
        .rounded_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(c.primary.opacity(0.1))
        .child(Icon::new(icon).large().text_color(c.primary))
}
