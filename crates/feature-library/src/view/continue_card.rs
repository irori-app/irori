//! Spotlight "Continue playing" landscape card for the library top row.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, BoxShadow, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, linear_color_stop, linear_gradient, point, px, rems,
};
use irori_core::GameInfo;
use irori_ui::components::{
    ArtImage, art_image_cover, art_img, art_loading, art_missing, physical_width,
};
use irori_ui::i18n::t_args;
use irori_ui::style::{KeyboardFocusable as _, art_tint};
use irori_ui::{Route, models, navigate};

use super::menus::game_menu;
use super::{LibraryView, status_text};
use crate::commands::{self, GameCommand};

/// Height of the logo art on a "Continue playing" card, in rem.
const CARD_LOGO_REM: f32 = 2.75;
/// Maximum layout width of a "Continue playing" card logo, in rem.
const CARD_LOGO_MAX_REM: f32 = 16.0;

/// Physical decode target width (in rem) for a card logo whose layout max width
/// is `logo_max_rem`. Requests 1.5x supersampling on narrow cards (clamped to
/// [`CARD_LOGO_MAX_REM`]) so fine lettering avoids collapsing into the `160 px`
/// bucket while staying within 2x bilinear minification.
fn logo_decode_width_rem(logo_max_rem: f32) -> f32 {
    (logo_max_rem * 1.5).min(CARD_LOGO_MAX_REM)
}

impl LibraryView {
    /// A landscape "Continue playing" card with one-click Play, sized
    /// dynamically by [`crate::grid::top_card_widths`].
    pub(super) fn render_card(
        &mut self,
        game: &Arc<GameInfo>,
        featured: bool,
        width_rem: f32,
        height_rem: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = game.id();
        let key = id.key();
        let state = self.state_for(game, true, cx);
        let status = models(cx).statuses.read(cx).get(&id).cloned();
        let (minutes, last) = {
            let lib = models(cx).library.read(cx);
            (
                lib.playtime_minutes(&id),
                lib.last_played(&id).map(str::to_string),
            )
        };
        let width = rems(width_rem);
        let height = rems(height_rem);
        let image = match game.hero_art() {
            Some(url) => art_image_cover(
                url,
                physical_width(width, window),
                physical_width(height, window),
                false,
                cx,
            ),
            None => ArtImage::Missing,
        };
        // Store logos are drawn for dark backgrounds (often white lettering);
        // the card's fade is the theme's background, so light themes show
        // the title as text, as the game page does.
        let logo_max_rem = (width_rem * 0.55).min(CARD_LOGO_MAX_REM);
        let logo_decode_rem = logo_decode_width_rem(logo_max_rem);
        let logo = game
            .art_logo
            .clone()
            .filter(|l| !l.is_empty() && cx.theme().mode.is_dark())
            .and_then(|url| {
                let px = physical_width(rems(logo_decode_rem), window);
                art_img(&url, px, true, cx)
            });
        // Hovered cards glow softly in their art's colour.
        let glow = game
            .hero_art()
            .map(str::to_owned)
            .and_then(|url| irori_ui::art::ambient(&url, cx))
            .map(|a| BoxShadow {
                color: art_tint(a.rgb, cx).opacity(0.46),
                offset: point(px(0.), px(10.)),
                blur_radius: px(32.),
                spread_radius: px(-4.),
                inset: false,
            });
        let theme = cx.theme();
        let is_dark = theme.mode.is_dark();
        let radius = rems(0.9);
        let muted_bg = theme.muted;
        let muted = theme.muted_foreground;
        let mono = theme.mono_font_family.clone();
        let bg = theme.background;
        let primary_color = theme.primary;
        let rest_edge = if is_dark {
            gpui_kit::white().opacity(0.11)
        } else {
            gpui_kit::black().opacity(0.08)
        };
        let top_sheen = if is_dark {
            gpui_kit::white().opacity(0.14)
        } else {
            gpui_kit::white().opacity(0.45)
        };

        let now = crate::format::now();
        let meta: Vec<String> = [
            status
                .as_ref()
                .filter(|s| s.kind.is_busy())
                .map(status_text),
            crate::format::last_played(last.as_deref(), now)
                .map(|when| t_args("library.card.last_played", &[("when", &when)]).to_string()),
            crate::format::playtime(minutes),
        ]
        .into_iter()
        .flatten()
        .collect();

        // Two-layer cinematic fade: deeper lower scrim for crisp foreground legibility.
        let fade_bottom = linear_gradient(
            180.,
            linear_color_stop(bg.opacity(0.), 0.25),
            linear_color_stop(bg.opacity(0.95), 1.),
        );
        let fade_side = linear_gradient(
            90.,
            linear_color_stop(bg.opacity(0.55), 0.),
            linear_color_stop(bg.opacity(0.), 0.65),
        );

        let compact_card = !featured;
        let primary = commands::primary(&state).map(|command| {
            let id = id.clone();
            let playing = command == GameCommand::Stop;
            let button = Button::new(ElementId::Name(format!("card-primary:{key}").into()))
                .rounded_full()
                .when(compact_card, |b| b.small())
                .icon(command.icon(&state))
                .when(!compact_card, |b| b.label(command.label(&state)))
                .when(compact_card, |b| b.tooltip(command.label(&state)))
                .loading(state.launching)
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.run_command(&id, command.clone(), window, cx)
                }));
            let styled = if playing { button } else { button.primary() };
            div()
                .rounded_full()
                .when(!playing && featured, |d| {
                    d.shadow(vec![BoxShadow {
                        color: primary_color.opacity(0.38),
                        offset: point(px(0.), px(4.)),
                        blur_radius: px(16.),
                        spread_radius: px(-1.),
                        inset: false,
                    }])
                })
                .child(styled)
        });

        let meta_line = (!meta.is_empty()).then(|| {
            let joined = meta.join(" · ");
            if featured {
                div()
                    .mt_1()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .bg(bg.opacity(0.62))
                    .border_1()
                    .border_color(rest_edge)
                    .font_family(mono)
                    .text_xs()
                    .text_color(theme.foreground.opacity(0.84))
                    .max_w_full()
                    .truncate()
                    .child(joined)
                    .into_any_element()
            } else {
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(muted)
                    .truncate()
                    .child(joined)
                    .into_any_element()
            }
        });

        let group = SharedString::from(format!("card-group:{key}"));
        let art = div()
            .relative()
            .w(width)
            .h(height)
            .rounded(radius)
            .overflow_hidden()
            .bg(muted_bg)
            .child(match image {
                ArtImage::Ready(img) => img
                    .size_full()
                    .rounded(radius)
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                ArtImage::Loading => art_loading(),
                ArtImage::Missing => art_missing(cx),
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded(radius)
                    .bg(fade_side),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded(radius)
                    .bg(fade_bottom),
            )
            // Subtle 1px specular sheen inset from the rounded top corners.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(radius)
                    .right(radius)
                    .h(px(1.))
                    .bg(top_sheen),
            )
            .child(
                h_flex()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .p_3p5()
                    .gap_3()
                    .items_end()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .items_start()
                            .child(match logo {
                                Some(logo) => div()
                                    .h(rems(CARD_LOGO_REM))
                                    .max_w_full()
                                    .mb_0p5()
                                    .overflow_hidden()
                                    .child(
                                        logo.h(rems(CARD_LOGO_REM))
                                            .max_w(rems(logo_max_rem))
                                            .object_fit(ObjectFit::Contain),
                                    )
                                    .into_any_element(),
                                None => div()
                                    .w_full()
                                    .when(featured, |el| el.text_xl())
                                    .when(!featured, |el| el.text_base())
                                    .font_extrabold()
                                    .truncate()
                                    .child(game.title.clone())
                                    .into_any_element(),
                            })
                            .children(meta_line),
                    )
                    .children(primary)
                    .child(self.more_button(game, true, cx)),
            )
            // Rest glass hairline edge; upgrades to glowing accent ring on hover.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded(radius)
                    .border_1()
                    .border_color(rest_edge)
                    .group_hover(group.clone(), |s| {
                        s.border_2().border_color(primary_color.opacity(0.88))
                    }),
            );

        let view = cx.entity().downgrade();
        let menu_game = game.clone();
        let click_id = id.clone();
        let debug_key = key.clone();
        div()
            .id(ElementId::Name(format!("card:{key}").into()))
            .debug_selector(move || format!("top-card:{debug_key}"))
            .keyboard_focusable(cx)
            .group(group)
            .w(width)
            .flex_shrink_0()
            .rounded(radius)
            .shadow(irori_ui::surface::elevation_shadow(cx))
            .hover(move |s| match glow {
                Some(glow) => s.shadow(vec![glow]),
                None => s.shadow_lg(),
            })
            .on_click(move |_, _, cx| navigate(Route::Game(click_id.clone()), cx))
            .child(art)
            .context_menu(move |menu, window, cx| {
                game_menu(menu, &view, &menu_game, true, window, cx)
            })
            .into_any_element()
    }

    pub(super) fn render_top_collapse_trigger(
        &self,
        title: SharedString,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hover_bg = irori_ui::surface::hover_wash(cx);
        let muted = cx.theme().muted_foreground;
        h_flex()
            .id("library-top-collapse")
            .debug_selector(|| "library-top-collapse".into())
            .items_center()
            .gap_1()
            .px_1p5()
            .py_0p5()
            .ml(rems(-0.375))
            .rounded(cx.theme().radius)
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_click(cx.listener(move |this, _, _, cx| {
                let next = !this.ui_prefs.library_top_collapsed;
                this.ui_prefs.library_top_collapsed = next;
                super::persist_ui(cx, move |u| u.library_top_collapsed = next);
                cx.notify();
            }))
            .child(
                Icon::new(if collapsed {
                    IconName::ChevronRight
                } else {
                    IconName::ChevronDown
                })
                .xsmall()
                .text_color(muted),
            )
            .child(irori_ui::style::caption(title, cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_card_logo_decode_width_supersamples_without_exceeding_max() {
        // Default 1440px window secondary card (~13.11 rem): layout max is 7.21 rem
        // (~130 px), decode target lifts to 10.8 rem (~195 px -> 240 bucket).
        let narrow_max = (13.11_f32 * 0.55).min(CARD_LOGO_MAX_REM);
        let narrow_decode = logo_decode_width_rem(narrow_max);
        assert!(narrow_decode > 10.5 && narrow_decode < 11.0);
        assert!(narrow_decode / narrow_max <= 1.5 + f32::EPSILON);

        // Wide cards cap cleanly at CARD_LOGO_MAX_REM (16.0 rem).
        assert_eq!(logo_decode_width_rem(14.0), CARD_LOGO_MAX_REM);
        assert_eq!(logo_decode_width_rem(CARD_LOGO_MAX_REM), CARD_LOGO_MAX_REM);
    }
}
