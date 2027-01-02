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
const ART_REM: f32 = 8.5;
/// A tile without art: the name, then its sizes beside the buttons.
const FLAT_REM: f32 = 6.;

/// How much room a tile gives its picture, by the window's height: a low
/// window would otherwise show no more than a strip of art per list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TileArt {
    Full,
    Small,
    None,
}

impl TileArt {
    /// `height` is the window's height in rems.
    pub(super) fn for_height(height: f32) -> Self {
        match height {
            h if h < 42. => Self::None,
            h if h < 52. => Self::Small,
            _ => Self::Full,
        }
    }

    fn rems(self) -> Option<f32> {
        match self {
            Self::Full => Some(ART_REM),
            Self::Small => Some(5.),
            Self::None => None,
        }
    }

    fn card_rems(self) -> f32 {
        self.rems().map_or(FLAT_REM, |art| CARD_REM - ART_REM + art)
    }
}

pub(super) struct ListCard<'a> {
    pub id: ElementId,
    pub list: &'a Modlist,
    pub installed: bool,
    pub actions: Vec<AnyElement>,
    pub art: TileArt,
}

/// The tile; the caller adds the click handler.
pub(super) fn list_card(tile: ListCard<'_>, cx: &mut App) -> Stateful<Div> {
    let list = tile.list;
    let c = UiColors::of(cx);
    let radius = cx.theme().radius;
    let picture = tile.art.rems().map(|height| {
        let art = list
            .image
            .as_deref()
            .and_then(|url| art_img(url, 320, false, cx));
        let picture = div()
            .w_full()
            .h(rems(height))
            .flex_shrink_0()
            .rounded(radius)
            .overflow_hidden()
            .bg(c.muted_bg);
        match art {
            Some(img) => picture.child(img.size_full().object_fit(ObjectFit::Cover)),
            None => picture
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(IconName::Package).text_color(c.muted)),
        }
    });
    let sizes = t_args(
        "game.mods.wj_sizes",
        &[
            ("download", &format_bytes(list.download_bytes)),
            ("installed", &format_bytes(list.installed_bytes)),
        ],
    );
    let flat = tile.art == TileArt::None;
    let title = div()
        .min_w_0()
        .text_sm()
        .font_semibold()
        .truncate()
        .child(list.title.clone());
    let author = muted_xs(list.author.clone(), cx).truncate();
    // Without art there is height for two lines only.
    let name = if flat {
        h_flex().gap_2().child(title).child(author)
    } else {
        v_flex().gap_0p5().child(title).child(author)
    };
    let sizes = muted_xs(sizes, cx).min_w_0().truncate();
    let (above, beside) = if flat {
        (None, Some(sizes))
    } else {
        (Some(sizes), None)
    };
    let footer = h_flex()
        .h(rems(1.75))
        .items_center()
        .justify_end()
        .gap_2()
        .children(beside)
        .children(
            tile.installed
                .then(|| Pill::tonal(t("game.mods.wj_installed"), PillTone::Success)),
        )
        .children(
            (!list.official).then(|| Pill::tonal(t("game.mods.wj_unofficial"), PillTone::Info)),
        )
        .children(
            list.nsfw
                .then(|| Pill::tonal("NSFW".into(), PillTone::Warning)),
        )
        .child(div().flex_1())
        .children(tile.actions);
    let selector = tile.id.to_string();
    surface_card(cx)
        .debug_selector(move || selector)
        .id(tile.id)
        .w_full()
        // Virtualized rows measure the tile: it must not collapse.
        .h(rems(tile.art.card_rems()))
        .flex_shrink_0()
        .overflow_hidden()
        .gap_2()
        .cursor_pointer()
        .children(picture)
        .child(name)
        .children(above)
        .child(footer)
}
