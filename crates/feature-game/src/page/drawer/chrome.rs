//! Drawer hero banner (store SVG logo, ProtonDB tier, score pill, star-only
//! rating), centered circular SVG external links, and sticky bottom footer.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ObjectFit, ParentElement,
    Role, SharedString, StatefulInteractiveElement as _, Styled, StyledImage as _, div,
    linear_color_stop, linear_gradient, rems,
};
use irori_core::GameInfo;
use irori_ui::components::{
    ArtImage, GameCover, StoreLogo, art_image, art_loading, art_missing, protondb_icon,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::super::GamePage;
use super::super::details::install_size_text;
use super::super::ui::{between_row, fill_layer, pill_shell, xs};
use crate::detail_rows::DrawerSection;

pub(super) const HERO_WIDTH: u32 = 720;
const DRAWER_COVER_REM: f32 = 4.5;
const DRAWER_RADIUS_REM: f32 = 0.85;

impl GamePage {
    fn drawer_badge_pill(
        &self,
        (id, tip): (&'static str, SharedString),
        accent: Hsla,
        label: SharedString,
        lead: Option<AnyElement>,
        url: Option<String>,
        cx: &App,
    ) -> AnyElement {
        let fg = legible(accent, &[self.ink.panel], TEXT_CONTRAST, cx);
        let hover = irori_ui::surface::hover_wash(cx);
        let mono_family = cx.theme().mono_font_family.clone();
        let mono = lead.is_none();
        let tip_tt = tip.clone();
        pill_shell(self.ink.panel, accent.opacity(0.45))
            .id(id)
            .debug_selector(move || id.into())
            .gap_1()
            .px_2()
            .py_0p5()
            .text_xs()
            .when_else(
                mono,
                |d| d.font_bold().font_family(mono_family),
                |d| d.font_semibold(),
            )
            .text_color(fg)
            .tooltip(move |w, cx| Tooltip::new(tip_tt.clone()).build(w, cx))
            .children(lead)
            .child(label)
            .when_some(url, |d, url| {
                d.role(Role::Button)
                    .aria_label(tip)
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(move |_, _, cx| cx.open_url(&url))
            })
            .into_any_element()
    }
    /// The hero art across the drawer fading into the background: top bar with
    /// circular store SVG logo, ProtonDB SVG tier, numeric score pill, and
    /// star-only rating on the right; overlapping cover + title + metadata below.
    pub(super) fn render_drawer_hero(
        &self,
        game: &Arc<GameInfo>,
        ui: &irori_settings_schema::settings::UiPrefs,
        hidden: &[String],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let (is_dark, radius_lg) = {
            let t = cx.theme();
            (t.mode.is_dark(), t.radius_lg)
        };
        let banner_style =
            super::super::hero::banner_style::hero_banner_style(is_dark, ui.hero_banner_strength);
        let hero_url = banner_style.and_then(|_| game.hero_art());
        let image = match hero_url {
            Some(url) => art_image(url, HERO_WIDTH, false, cx),
            None => ArtImage::Missing,
        };
        let store: SharedString = super::super::hero::store_display_name(game);
        let shows = |section: DrawerSection| ui.drawer_section_shown(section, hidden);

        let store_tip = store.clone();
        let store_pill = pill_shell(self.ink.panel, c.hairline)
            .id("drawer-hero-store")
            .text_color(self.ink.text);
        let store_pill = match StoreLogo::of_runner(&game.runner()) {
            Some(logo) => store_pill
                .size(rems(1.65))
                .flex_shrink_0()
                .justify_center()
                .aria_label(store_tip.clone())
                .tooltip(move |w, cx| Tooltip::new(store_tip.clone()).build(w, cx))
                .child(logo.icon().xsmall()),
            None => store_pill
                .px_2p5()
                .py_0p5()
                .text_xs()
                .font_bold()
                .child(SharedString::from(store.to_uppercase())),
        };

        let hc = self.hero_compat();
        let proton_pill = shows(DrawerSection::CompatBadges)
            .then_some(hc.protondb_tier)
            .flatten()
            .map(|tier| {
                let accent = super::super::compat::protondb_tier_accent(tier, cx);
                let fg = legible(accent, &[self.ink.panel], TEXT_CONTRAST, cx);
                let lbl = super::super::compat::tier_label(tier);
                let tip = t_args("game.header.protondb", &[("tier", &lbl)]);
                let lead = Some(
                    protondb_icon()
                        .size(rems(0.75))
                        .text_color(fg)
                        .into_any_element(),
                );
                self.drawer_badge_pill(
                    ("drawer-hero-protondb", tip),
                    accent,
                    lbl.into(),
                    lead,
                    hc.protondb_url.and_then(irori_ui::web_url),
                    cx,
                )
            });

        let extra_score = self
            .extra
            .ready()
            .and_then(|e| e.score.as_ref())
            .map(|s| s.score);
        let score_pill = shows(DrawerSection::Score)
            .then(|| hc.score.map(|(v, _)| v).or(extra_score).or(game.rating))
            .flatten()
            .map(|score| {
                let accent = match score {
                    75.. => c.success,
                    50..75 => c.warning,
                    _ => c.danger,
                };
                self.drawer_badge_pill(
                    ("drawer-hero-score", t("game.compat.scores")),
                    accent,
                    score.to_string().into(),
                    None,
                    hc.score.and_then(|(_, u)| u).and_then(irori_ui::web_url),
                    cx,
                )
            });

        let rating_pill = shows(DrawerSection::Rating).then(|| {
            let (_, stars) = self.rating_stars("game-rating", &[self.ink.panel], cx);
            pill_shell(self.ink.panel, c.hairline)
                .id("drawer-rating-pill")
                .debug_selector(|| "drawer-rating-pill".into())
                .aria_label(t("game.rating.label"))
                .flex_shrink_0()
                .px_2()
                .py_0p5()
                .child(stars)
        });

        let top_bar = between_row()
            .pr(rems(1.75))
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
            .children(rating_pill);

        let cover_edge = if is_dark {
            gpui_kit::white().opacity(0.18)
        } else {
            gpui_kit::black().opacity(0.1)
        };
        let (cover_w, cover_h) = irori_ui::components::standalone_cover_size(
            game,
            DRAWER_COVER_REM,
            DRAWER_COVER_REM * 1.48,
            DRAWER_COVER_REM * 1.5,
            cx,
        );
        let cover = div()
            .w(rems(cover_w))
            .flex_shrink_0()
            .rounded(radius_lg)
            .overflow_hidden()
            .shadow_lg()
            .border_1()
            .border_color(cover_edge)
            .child(
                GameCover::new(game.clone())
                    .width(rems(cover_w))
                    .when(game.runner() == irori_core::Runner::Emulation, |c| {
                        c.height(rems(cover_h))
                    })
                    .animated_active(true),
            );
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
                .children(meta.map(|m| xs(m, self.ink.muted).line_clamp(1))),
        );
        let top_radius = rems(DRAWER_RADIUS_REM);
        let has_ready_art = matches!(image, ArtImage::Ready(_));
        let backdrop_layer = banner_style.map(|style| {
            self.render_drawer_backdrop(image, hero_url, top_radius, style.opacity, cx)
        });
        div()
            .relative()
            .w_full()
            .flex_shrink_0()
            .min_h(rems(11.5))
            .rounded_t(top_radius)
            .overflow_hidden()
            .when(!has_ready_art, |d| d.bg(c.muted_bg))
            .children(backdrop_layer)
            .child(fill_layer().rounded_t(top_radius).bg(linear_gradient(
                180.,
                linear_color_stop(c.bg.opacity(0.16), 0.),
                linear_color_stop(c.bg, 1.),
            )))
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

    fn render_drawer_backdrop(
        &self,
        image: ArtImage,
        hero_url: Option<&str>,
        top_radius: gpui_kit::Rems,
        opacity: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match image {
            ArtImage::Ready(img) => {
                let anim = hero_url.and_then(|u| {
                    irori_ui::animated_backdrop::animated_art_overlay(
                        u,
                        (HERO_WIDTH, HERO_WIDTH),
                        true,
                        gpui_kit::Pixels::ZERO,
                        ObjectFit::Cover,
                        opacity,
                        cx,
                    )
                });
                fill_layer()
                    .debug_selector(|| "drawer-hero-backdrop".into())
                    .rounded_t(top_radius)
                    .overflow_hidden()
                    .child(
                        img.image_cache(&self.image_cache)
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .rounded_t(top_radius)
                            .object_fit(ObjectFit::Cover)
                            .opacity(opacity),
                    )
                    .children(anim)
                    .into_any_element()
            }
            other => fill_layer()
                .rounded_t(top_radius)
                .overflow_hidden()
                .child(match other {
                    ArtImage::Loading => art_loading(),
                    _ => art_missing(cx),
                })
                .into_any_element(),
        }
    }

    /// Centered circular SVG icon links for store page, compatibility sources,
    /// and user custom links.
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
            pill_shell(panel_bg, hairline)
                .id(id)
                .role(Role::Button)
                .aria_label(tip)
                .keyboard_focusable(cx)
                .cursor_pointer()
                .size(rems(2.15))
                .justify_center()
                .text_color(text_fg)
                .hover(move |s| s.bg(hover))
                .tooltip(move |w, cx| Tooltip::new(tip_tt.clone()).build(w, cx))
                .child(icon)
        };

        let mut buttons: Vec<AnyElement> = Vec::new();
        if let Some(url) = self.details_store_url(game) {
            let runner = self.id.runner.clone();
            let icon = match StoreLogo::of_runner(&runner) {
                Some(logo) => logo.icon().small().into_any_element(),
                None => Icon::new(IconName::Store).small().into_any_element(),
            };
            let tip: SharedString =
                format!("{} · {}", t("game.menu.store_page"), runner.store_name()).into();
            buttons.push(
                circle(("drawer-link-store", 0), tip, icon)
                    .on_click(move |_, window, cx| {
                        irori_ui::hooks::open_store_page(runner.clone(), url.clone(), window, cx)
                    })
                    .into_any_element(),
            );
        }

        for (i, (name, url)) in self.all_web_links(cx).into_iter().enumerate() {
            let icon = if name == "ProtonDB" {
                protondb_icon().size(rems(0.95)).into_any_element()
            } else {
                let ic = match name.as_str() {
                    "SteamDB" | "GOGDB" => IconName::ChartColumn,
                    "PCGamingWiki" => IconName::BookOpen,
                    "HowLongToBeat" => IconName::Hourglass,
                    "IGDB" => IconName::Gamepad2,
                    _ => IconName::Globe,
                };
                Icon::new(ic).small().into_any_element()
            };
            buttons.push(
                circle(("drawer-link", i), name.into(), icon)
                    .on_click(move |_, _, cx| cx.open_url(&url))
                    .into_any_element(),
            );
        }

        (!buttons.is_empty()).then(|| {
            h_flex()
                .id("drawer-links-row")
                .debug_selector(|| "drawer-links-row".into())
                .w_full()
                .pt_1()
                .gap_2()
                .flex_wrap()
                .items_center()
                .justify_center()
                .children(buttons)
                .into_any_element()
        })
    }

    /// Sticky bottom footer: installed disk size in mono on the left (when
    /// known) and the Open game page button on the right.
    pub(super) fn render_drawer_footer(&self, game: &GameInfo, cx: &Context<Self>) -> AnyElement {
        let hairline = irori_ui::surface::hairline_color(cx);
        let mono = cx.theme().mono_font_family.clone();
        let size_text = game
            .install
            .as_ref()
            .filter(|_| game.is_installed)
            .map(|i| install_size_text(i.install_size_bytes, &i.install_size, self.measured_size))
            .filter(|s| !s.is_empty());

        let bar = between_row()
            .id("drawer-sticky-footer")
            .debug_selector(|| "drawer-sticky-footer".into())
            .flex_shrink_0()
            .px_4()
            .py_2p5()
            .gap_3()
            .rounded_b(rems(DRAWER_RADIUS_REM))
            .bg(self.ink.panel)
            .border_t_1()
            .border_color(hairline);

        let customize = Button::new("drawer-customize-btn")
            .debug_selector(|| "drawer-customize-btn".into())
            .outline()
            .rounded_full()
            .flex_shrink_0()
            .icon(IconName::SlidersHorizontal)
            .accessibility_label(t("game.drawer.customize"))
            .tooltip(t("game.drawer.customize"))
            .on_click(|_, window, cx| crate::detail_rows::open_drawer_sections_dialog(window, cx));

        match size_text {
            Some(size) => bar
                .child(
                    h_flex()
                        .min_w_0()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .font_family(mono)
                        .font_semibold()
                        .text_color(self.ink.panel_muted)
                        .child(Icon::new(IconName::HardDrive).xsmall())
                        .child(div().min_w_0().truncate().child(size)),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_1p5()
                        .child(customize)
                        .child(super::super::hero::open_page_button(&self.id)),
                ),
            None => bar.child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_1p5()
                    .child(customize)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(super::super::hero::open_page_button(&self.id).w_full()),
                    ),
            ),
        }
        .into_any_element()
    }
}
