//! Drawer hero banner (store SVG logo, ProtonDB tier, score pill, star-only
//! rating), centered circular SVG external links, and sticky bottom footer.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement, Role,
    SharedString, StatefulInteractiveElement as _, Styled, StyledImage as _, div,
    linear_color_stop, linear_gradient, rems,
};
use irori_core::GameInfo;
use irori_ui::components::{
    ArtImage, GameCover, StoreLogo, art_image, art_loading, art_missing, protondb_icon,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};

use super::super::GamePage;
use super::super::details::{gog_product_id, install_size_text, known_links};

/// Pixel width the hero art is decoded at: drawers stay narrow.
const HERO_WIDTH: u32 = 720;
/// Width of the overlapping vertical cover in the drawer header, in rem.
const DRAWER_COVER_REM: f32 = 4.5;
/// Outer corner radius of the library drawer frame, in rem.
const DRAWER_RADIUS_REM: f32 = 0.85;

impl GamePage {
    /// The hero art across the drawer fading into the background: top bar with
    /// circular store SVG logo, ProtonDB SVG tier, numeric score pill, and
    /// star-only rating on the right; overlapping cover + title + metadata below.
    pub(super) fn render_drawer_hero(
        &self,
        game: &Arc<GameInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let image = match game.hero_art() {
            Some(url) => art_image(url, HERO_WIDTH, false, cx),
            None => ArtImage::Missing,
        };
        let store: SharedString = game
            .system
            .as_deref()
            .and_then(irori_engines::systems::get)
            .map_or(game.runner().store_name(), |s| s.name.as_str())
            .to_owned()
            .into();
        let theme = cx.theme();
        let bg = theme.background;
        let is_dark = theme.mode.is_dark();
        let (ok, warn, bad, mono) = (
            theme.success,
            theme.warning,
            theme.danger,
            theme.mono_font_family.clone(),
        );
        let hairline = irori_ui::surface::hairline_color(cx);
        let hover = irori_ui::surface::hover_wash(cx);

        let store_tip = store.clone();
        let store_pill: AnyElement = match StoreLogo::of_runner(game.runner()) {
            Some(logo) => div()
                .id("drawer-hero-store")
                .size(rems(1.65))
                .flex_shrink_0()
                .rounded_full()
                .bg(self.ink.panel)
                .border_1()
                .border_color(hairline)
                .flex()
                .items_center()
                .justify_center()
                .text_color(self.ink.text)
                .aria_label(store_tip.clone())
                .tooltip(move |w, cx| Tooltip::new(store_tip.clone()).build(w, cx))
                .child(logo.icon().xsmall())
                .into_any_element(),
            None => h_flex()
                .id("drawer-hero-store")
                .items_center()
                .px_2p5()
                .py_0p5()
                .rounded_full()
                .bg(self.ink.panel)
                .border_1()
                .border_color(hairline)
                .text_xs()
                .font_bold()
                .text_color(self.ink.text)
                .child(SharedString::from(store.to_uppercase()))
                .into_any_element(),
        };

        let hc = self.hero_compat();
        let proton_pill: Option<AnyElement> = hc.protondb_tier.map(|tier| {
            let accent = super::super::compat::protondb_tier_accent(tier, cx);
            let fg = legible(accent, &[self.ink.panel], TEXT_CONTRAST, cx);
            let lbl = super::super::compat::tier_label(tier);
            let tip = t_args("game.header.protondb", &[("tier", &lbl)]);
            let url = hc.protondb_url.and_then(irori_ui::web_url);
            let tip_for_tooltip = tip.clone();
            let mut el = h_flex()
                .id("drawer-hero-protondb")
                .items_center()
                .gap_1()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(self.ink.panel)
                .border_1()
                .border_color(accent.opacity(0.45))
                .text_xs()
                .font_semibold()
                .text_color(fg)
                .tooltip(move |w, cx| Tooltip::new(tip_for_tooltip.clone()).build(w, cx))
                .child(protondb_icon().size(rems(0.75)).text_color(fg))
                .child(lbl);
            if let Some(url) = url {
                el = el
                    .role(Role::Button)
                    .aria_label(tip)
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(move |_, _, cx| cx.open_url(&url));
            }
            el.into_any_element()
        });

        let extra_score = self
            .extra
            .ready()
            .and_then(|e| e.score.as_ref())
            .map(|s| s.score);
        let score_pill: Option<AnyElement> = hc
            .score
            .map(|(v, _)| v)
            .or(extra_score)
            .or(game.rating)
            .map(|score| {
                let acc = match score {
                    75.. => ok,
                    50..75 => warn,
                    _ => bad,
                };
                let fg = legible(acc, &[self.ink.panel], TEXT_CONTRAST, cx);
                let tip = t("game.compat.scores");
                let tip_for_tooltip = tip.clone();
                let url = hc.score.and_then(|(_, u)| u).and_then(irori_ui::web_url);
                let mut el = h_flex()
                    .id("drawer-hero-score")
                    .items_center()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .bg(self.ink.panel)
                    .border_1()
                    .border_color(acc.opacity(0.45))
                    .text_xs()
                    .font_bold()
                    .font_family(mono)
                    .text_color(fg)
                    .tooltip(move |w, cx| Tooltip::new(tip_for_tooltip.clone()).build(w, cx))
                    .child(score.to_string());
                if let Some(url) = url {
                    el = el
                        .role(Role::Button)
                        .aria_label(tip)
                        .keyboard_focusable(cx)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(move |_, _, cx| cx.open_url(&url));
                }
                el.into_any_element()
            });

        let (_, stars) = self.rating_stars("game-rating", &[self.ink.panel], cx);
        let rating_pill = h_flex()
            .id("drawer-rating-pill")
            .debug_selector(|| "drawer-rating-pill".into())
            .aria_label(t("game.rating.label"))
            .flex_shrink_0()
            .items_center()
            .px_2()
            .py_0p5()
            .rounded_full()
            .bg(self.ink.panel)
            .border_1()
            .border_color(hairline)
            .child(stars);

        // Leave room on the right for the library drawer's overlaid close ("X") button.
        let top_bar = h_flex()
            .w_full()
            .pr(rems(1.75))
            .items_center()
            .justify_between()
            .gap_2()
            .flex_wrap()
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .flex_wrap()
                    .child(store_pill)
                    .children(proton_pill)
                    .children(score_pill),
            )
            .child(rating_pill);

        let cover_edge = if is_dark {
            gpui_kit::white().opacity(0.18)
        } else {
            gpui_kit::black().opacity(0.1)
        };
        let cover = div()
            .w(rems(DRAWER_COVER_REM))
            .flex_shrink_0()
            .rounded(theme.radius_lg)
            .overflow_hidden()
            .shadow_lg()
            .border_1()
            .border_color(cover_edge)
            .child(GameCover::new(game.clone()).width(rems(DRAWER_COVER_REM)));
        let meta = self.render_meta_line(game, cx);
        let identity = h_flex().w_full().items_end().gap_3().child(cover).child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .pb_0p5()
                .child(
                    div()
                        .text_lg()
                        .font_extrabold()
                        .text_color(self.ink.text)
                        .line_clamp(2)
                        .child(game.title.clone()),
                )
                .children(meta.map(|m| {
                    div()
                        .text_xs()
                        .text_color(self.ink.muted)
                        .line_clamp(1)
                        .child(m)
                })),
        );
        let top_radius = rems(DRAWER_RADIUS_REM);
        div()
            .relative()
            .w_full()
            .flex_shrink_0()
            .min_h(rems(11.5))
            .rounded_t(top_radius)
            .overflow_hidden()
            .bg(theme.muted)
            .child(match image {
                ArtImage::Ready(img) => img
                    .image_cache(&self.image_cache)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded_t(top_radius)
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                ArtImage::Loading => div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded_t(top_radius)
                    .overflow_hidden()
                    .child(art_loading())
                    .into_any_element(),
                ArtImage::Missing => div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded_t(top_radius)
                    .overflow_hidden()
                    .child(art_missing(cx))
                    .into_any_element(),
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded_t(top_radius)
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(bg.opacity(0.16), 0.),
                        linear_color_stop(bg, 1.),
                    )),
            )
            .child(
                v_flex()
                    .relative()
                    .w_full()
                    .px_4()
                    .pt_2p5()
                    .pb_2()
                    .gap_6()
                    .child(top_bar)
                    .child(identity),
            )
            .into_any_element()
    }

    /// Centered circular SVG icon links for store page, ProtonDB, SteamDB /
    /// GOGDB, PCGamingWiki, HowLongToBeat, IGDB, and user custom links.
    pub(super) fn render_drawer_links(
        &self,
        game: &GameInfo,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let hairline = irori_ui::surface::hairline_color(cx);
        let hover = irori_ui::surface::hover_wash(cx);
        let (panel_bg, text_fg) = (self.ink.panel, self.ink.text);

        let circle = |id: (&'static str, usize), tip: SharedString, icon: AnyElement| {
            let tip_tt = tip.clone();
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(tip)
                .keyboard_focusable(cx)
                .cursor_pointer()
                .size(rems(2.15))
                .rounded_full()
                .bg(panel_bg)
                .border_1()
                .border_color(hairline)
                .flex()
                .items_center()
                .justify_center()
                .text_color(text_fg)
                .hover(move |s| s.bg(hover))
                .tooltip(move |w, cx| Tooltip::new(tip_tt.clone()).build(w, cx))
                .child(icon)
        };

        let mut buttons: Vec<AnyElement> = Vec::new();
        let store_url = game
            .store_url
            .clone()
            .or_else(|| self.extra.ready().and_then(|e| e.store_url.clone()))
            .filter(|u| !u.is_empty());
        if let Some(url) = store_url {
            let runner = self.id.runner;
            let icon: AnyElement = match StoreLogo::of_runner(runner) {
                Some(logo) => logo.icon().small().into_any_element(),
                None => Icon::new(IconName::Store).small().into_any_element(),
            };
            let tip: SharedString =
                format!("{} · {}", t("game.menu.store_page"), runner.store_name()).into();
            buttons.push(
                circle(("drawer-link-store", 0), tip, icon)
                    .on_click(move |_, window, cx| {
                        irori_ui::hooks::open_store_page(runner, url.clone(), window, cx)
                    })
                    .into_any_element(),
            );
        }

        let own = crate::links::of(&self.id, cx);
        let pages = known_links(
            gog_product_id(&self.id),
            self.steam_link.app_id(),
            self.compat.ready(),
        )
        .into_iter()
        .chain(own.iter().map(|l| (l.label(), l.url.clone())));

        for (i, (name, raw_url)) in pages.enumerate() {
            let Some(url) = irori_ui::web_url(&raw_url) else {
                continue;
            };
            let icon: AnyElement = match name.as_str() {
                "ProtonDB" => protondb_icon().size(rems(0.95)).into_any_element(),
                "SteamDB" | "GOGDB" => Icon::new(IconName::ChartColumn).small().into_any_element(),
                "PCGamingWiki" => Icon::new(IconName::BookOpen).small().into_any_element(),
                "HowLongToBeat" => Icon::new(IconName::Hourglass).small().into_any_element(),
                "IGDB" => Icon::new(IconName::Gamepad2).small().into_any_element(),
                _ => Icon::new(IconName::Globe).small().into_any_element(),
            };
            let tip: SharedString = name.into();
            buttons.push(
                circle(("drawer-link", i), tip, icon)
                    .on_click(move |_, _, cx| cx.open_url(&url))
                    .into_any_element(),
            );
        }

        if buttons.is_empty() {
            return None;
        }
        Some(
            h_flex()
                .id("drawer-links-row")
                .w_full()
                .pt_1()
                .gap_2()
                .flex_wrap()
                .items_center()
                .justify_center()
                .children(buttons)
                .into_any_element(),
        )
    }

    /// Sticky bottom footer: installed disk size in mono on the left (when
    /// known) and the Open game page button on the right.
    pub(super) fn render_drawer_footer(&self, game: &GameInfo, cx: &Context<Self>) -> AnyElement {
        let hairline = irori_ui::surface::hairline_color(cx);
        let theme = cx.theme();
        let size_text = game
            .install
            .as_ref()
            .filter(|_| game.is_installed)
            .map(|i| install_size_text(i.install_size_bytes, &i.install_size, self.measured_size))
            .filter(|s| !s.is_empty());

        let mut bar = h_flex()
            .id("drawer-sticky-footer")
            .debug_selector(|| "drawer-sticky-footer".into())
            .flex_shrink_0()
            .w_full()
            .px_4()
            .py_2p5()
            .gap_3()
            .items_center()
            .justify_between()
            .rounded_b(rems(DRAWER_RADIUS_REM))
            .bg(self.ink.panel)
            .border_t_1()
            .border_color(hairline);

        if let Some(size) = size_text {
            bar = bar
                .child(
                    h_flex()
                        .min_w_0()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .font_family(theme.mono_font_family.clone())
                        .font_semibold()
                        .text_color(self.ink.panel_muted)
                        .child(Icon::new(IconName::HardDrive).xsmall())
                        .child(div().min_w_0().truncate().child(size)),
                )
                .child(super::super::hero::open_page_button(&self.id));
        } else {
            bar = bar.child(super::super::hero::open_page_button(&self.id).w_full());
        }
        bar.into_any_element()
    }
}
