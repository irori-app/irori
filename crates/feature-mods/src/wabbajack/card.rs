//! The tile of a modlist, shaped like the store's collection cards. Its
//! height is fixed so the grid can be virtualized.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, ObjectFit, ParentElement as _,
    Stateful, Styled as _, StyledImage as _, div, rems,
};
use irori_core::util::format_bytes;
use irori_mods::wabbajack::Modlist;
use irori_ui::components::{Pill, PillTone, art_img};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use crate::common::{card as surface_card, muted_xs};

const CARD_REM: f32 = 17.5;

pub(super) struct ListCard<'a> {
    pub id: ElementId,
    pub list: &'a Modlist,
    pub installed: bool,
    pub actions: Vec<AnyElement>,
}

/// The tile; the caller adds the click handler.
pub(super) fn list_card(tile: ListCard<'_>, cx: &mut App) -> Stateful<Div> {
    let list = tile.list;
    let c = UiColors::of(cx);
    let radius = cx.theme().radius;
    let art = list
        .image
        .as_deref()
        .and_then(|url| art_img(url, 320, false, cx));
    let picture = div()
        .w_full()
        .h(rems(8.5))
        .rounded(radius)
        .overflow_hidden()
        .bg(c.muted_bg);
    let picture = match art {
        Some(img) => picture.child(img.size_full().object_fit(ObjectFit::Cover)),
        None => picture
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(IconName::Package).text_color(c.muted)),
    };
    let sizes = t_args(
        "game.mods.wj_sizes",
        &[
            ("download", &format_bytes(list.download_bytes)),
            ("installed", &format_bytes(list.installed_bytes)),
        ],
    );
    let selector = tile.id.to_string();
    surface_card(cx)
        .debug_selector(move || selector)
        .id(tile.id)
        .w_full()
        // Virtualized rows measure the tile: it must not collapse.
        .h(rems(CARD_REM))
        .flex_shrink_0()
        .overflow_hidden()
        .gap_2()
        .cursor_pointer()
        .child(picture)
        .child(
            v_flex()
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .truncate()
                        .child(list.title.clone()),
                )
                .child(muted_xs(list.author.clone(), cx).truncate()),
        )
        .child(muted_xs(sizes, cx).truncate())
        .child(
            h_flex()
                .h(rems(1.75))
                .items_center()
                .justify_end()
                .gap_2()
                .children(
                    tile.installed
                        .then(|| Pill::tonal(t("game.mods.wj_installed"), PillTone::Success)),
                )
                .children(
                    (!list.official)
                        .then(|| Pill::tonal(t("game.mods.wj_unofficial"), PillTone::Info)),
                )
                .children(
                    list.nsfw
                        .then(|| Pill::tonal("NSFW".into(), PillTone::Warning)),
                )
                .child(div().flex_1())
                .children(tile.actions),
        )
}
