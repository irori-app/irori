//! The header and tabs of a modlist's page: its picture, numbers and buttons.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, IntoElement as _, ObjectFit, ParentElement as _, SharedString,
    Styled as _, StyledImage as _, Window, div, rems,
};
use irori_ui::components::{Pill, art_img_cover, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use crate::game_mods::{btn_ghost, btn_outline, muted_xs};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum PackTab {
    #[default]
    Overview,
    Mods,
}

impl PackTab {
    pub(super) fn render_tabs<V: 'static>(
        self,
        mods: Option<usize>,
        cx: &mut Context<V>,
        pick: fn(&mut V, PackTab, &mut Context<V>),
    ) -> AnyElement {
        let mods_label = match mods {
            Some(n) => t_args(
                "game.mods.pack_tab_mods_count",
                &[("count", &n.to_string())],
            ),
            None => t("game.mods.pack_tab_mods"),
        };
        let tabs = [
            (
                "pack-tab-overview",
                PackTab::Overview,
                t("game.mods.pack_tab_overview"),
            ),
            ("pack-tab-mods", PackTab::Mods, mods_label),
        ];
        h_flex()
            .gap_1p5()
            .children(tabs.into_iter().map(|(id, tab, label)| {
                let button = if self == tab {
                    btn_outline(id, label)
                } else {
                    btn_ghost(id, label)
                };
                button.on_click(cx.listener(move |this, _, _, cx| pick(this, tab, cx)))
            }))
            .into_any_element()
    }
}

pub(super) struct PackHeader {
    pub image: Option<String>,
    pub title: SharedString,
    pub byline: SharedString,
    pub stats: Vec<(IconName, SharedString)>,
    pub tags: Vec<String>,
    /// The first is the install button.
    pub actions: Vec<AnyElement>,
}

pub(super) fn render_header(header: PackHeader, window: &Window, cx: &mut App) -> AnyElement {
    let (width, height) = (rems(16.0), rems(9.0));
    let art = header.image.as_deref().and_then(|url| {
        let w = physical_width(width, window).min(768);
        let h = physical_width(height, window).min(432);
        art_img_cover(url, w, h, false, cx)
    });
    let c = UiColors::of(cx);
    let theme = cx.theme();
    let (radius, mono) = (theme.radius_lg, theme.mono_font_family.clone());
    let picture = div()
        .w(width)
        .h(height)
        .flex_shrink_0()
        .rounded(radius)
        .overflow_hidden()
        .bg(c.muted_bg)
        .child(match art {
            Some(img) => img
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(c.muted)
                .child(Icon::new(IconName::Package).large())
                .into_any_element(),
        });
    let stats = h_flex()
        .flex_wrap()
        .gap_3()
        .text_xs()
        .font_family(mono)
        .text_color(c.muted)
        .children(header.stats.into_iter().map(|(icon, value)| {
            h_flex()
                .gap_1()
                .items_center()
                .child(Icon::new(icon).xsmall())
                .child(value)
        }));
    let info = v_flex()
        .flex_1()
        .min_w(rems(16.0))
        .gap_1p5()
        .child(div().text_xl().font_semibold().child(header.title))
        .child(muted_xs(header.byline, cx))
        .child(stats)
        .child(
            h_flex()
                .flex_wrap()
                .gap_1()
                .children(header.tags.into_iter().map(|tag| Pill::neutral(tag.into()))),
        )
        .child(
            h_flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .pt_1()
                .children(header.actions),
        );
    h_flex()
        .w_full()
        .flex_wrap()
        .items_start()
        .gap_3p5()
        .child(picture)
        .child(info)
        .into_any_element()
}
