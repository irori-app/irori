//! Spotlight landscape cards for the library top row ("Continue playing" and "Favorites").

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, BoxShadow, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, linear_color_stop, linear_gradient, point, px, rems, rgb,
};
use irori_core::GameInfo;
use irori_ui::components::{
    ArtImage, art_image_cover, art_img, art_loading, art_missing, physical_width,
};
use irori_ui::style::{KeyboardFocusable as _, art_tint};
use irori_ui::{Route, models, navigate};

use super::menus::game_menu;
use super::{LibraryView, status_text};
use crate::commands::{self, GameCommand};

/// Height of the logo art on a featured top-row banner, in rem.
const FEATURED_LOGO_REM: f32 = 3.0;
/// Height of the logo art on a secondary/symmetric top-row banner, in rem.
const COMPACT_LOGO_REM: f32 = 2.4;
/// Maximum layout width of a top-row banner logo, in rem.
const CARD_LOGO_MAX_REM: f32 = 16.0;

/// Physical decode target width (in rem) for a card logo whose layout max width
/// is `logo_max_rem`. Requests 1.5x supersampling on narrow cards (clamped to
/// [`CARD_LOGO_MAX_REM`]) so fine lettering avoids collapsing into the `160 px`
/// bucket while staying within 2x bilinear minification.
fn logo_decode_width_rem(logo_max_rem: f32) -> f32 {
    (logo_max_rem * 1.5).min(CARD_LOGO_MAX_REM)
}

impl LibraryView {
    /// A landscape spotlight banner for "Continue playing" or "Favorites", sized
    /// dynamically by [`crate::grid::top_card_widths_for`].
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_card(
        &mut self,
        game: &Arc<GameInfo>,
        featured: bool,
        in_recent: bool,
        width_rem: f32,
        height_rem: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = game.id();
        let key = id.key();
        let state = self.state_for(game, in_recent, cx);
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
        // Banners use a dark cinematic lower scrim in both Night and Day themes
        // so store logos and crisp white foreground text stay legible everywhere.
        let logo_rem = if featured {
            FEATURED_LOGO_REM
        } else {
            COMPACT_LOGO_REM
        };
        let logo_max_rem = (width_rem * 0.55).min(CARD_LOGO_MAX_REM);
        let logo_decode_rem = logo_decode_width_rem(logo_max_rem);
        let logo = game
            .art_logo
            .clone()
            .filter(|l| !l.is_empty())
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
        let mono = theme.mono_font_family.clone();
        let primary_color = theme.primary;
        let primary_fg = theme.primary_foreground;
        let scrim_base: Hsla = rgb(0x0a0c10).into();
        let rest_edge = if is_dark {
            gpui_kit::white().opacity(0.08)
        } else {
            gpui_kit::black().opacity(0.10)
        };

        let now = crate::format::now();
        let store_name = (!self.frame.one_store).then(|| id.runner.store_name().to_string());
        let meta: Vec<String> = [
            status
                .as_ref()
                .filter(|s| s.kind.is_busy())
                .map(status_text),
            featured.then_some(store_name).flatten(),
            crate::format::last_played(last.as_deref(), now),
            crate::format::playtime(minutes),
        ]
        .into_iter()
        .flatten()
        .collect();

        // Dark cinematic scrim concentrated at the bottom so art stays vivid above.
        let fade_bottom = linear_gradient(
            180.,
            linear_color_stop(scrim_base.opacity(0.), 0.28),
            linear_color_stop(scrim_base.opacity(0.92), 1.),
        );
        let fade_side = linear_gradient(
            90.,
            linear_color_stop(scrim_base.opacity(0.44), 0.),
            linear_color_stop(scrim_base.opacity(0.), 0.58),
        );

        let group = SharedString::from(format!("card-group:{key}"));
        let keep_more_visible = featured
            || self.hovered.as_ref() == Some(&id)
            || self.focused.as_ref() == Some(&id)
            || self.menu_open.as_ref() == Some(&id);

        let primary = commands::primary(&state).map(|command| {
            let id = id.clone();
            let playing = command == GameCommand::Stop;
            if featured {
                let button = Button::new(ElementId::Name(format!("card-primary:{key}").into()))
                    .rounded_full()
                    .h(rems(2.35))
                    .px_4()
                    .icon(command.icon(&state))
                    .label(command.label(&state))
                    .loading(state.launching)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.run_command(&id, command.clone(), window, cx)
                    }));
                let styled = if playing { button } else { button.primary() };
                div()
                    .rounded_full()
                    .when(!playing, |d| {
                        d.shadow(vec![BoxShadow {
                            color: primary_color.opacity(0.44),
                            offset: point(px(0.), px(5.)),
                            blur_radius: px(18.),
                            spread_radius: px(-1.),
                            inset: false,
                        }])
                    })
                    .child(styled)
                    .into_any_element()
            } else {
                let button = Button::new(ElementId::Name(format!("card-primary:{key}").into()))
                    .rounded_full()
                    .ghost()
                    .size(rems(2.2))
                    .icon(command.icon(&state))
                    .tooltip(command.label(&state))
                    .loading(state.launching)
                    .bg(if playing {
                        primary_color
                    } else {
                        scrim_base.opacity(0.58)
                    })
                    .border_1()
                    .border_color(if playing {
                        primary_color
                    } else {
                        gpui_kit::white().opacity(0.24)
                    })
                    .text_color(if playing {
                        primary_fg
                    } else {
                        gpui_kit::white()
                    })
                    .group_hover(group.clone(), move |s| {
                        s.bg(primary_color)
                            .border_color(primary_color)
                            .text_color(primary_fg)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.run_command(&id, command.clone(), window, cx)
                    }));
                div().rounded_full().child(button).into_any_element()
            }
        });

        let more = div()
            .flex_shrink_0()
            .when(!keep_more_visible, |el| {
                el.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.))
            })
            .child(self.more_button(game, in_recent, cx));

        let meta_line = (!meta.is_empty()).then(|| {
            div()
                .mt_0p5()
                .font_family(mono)
                .text_xs()
                .font_medium()
                .text_color(gpui_kit::white().opacity(0.76))
                .max_w_full()
                .truncate()
                .child(meta.join(" · "))
                .into_any_element()
        });

        let rem = window.rem_size();
        let w_px = rem * width_rem;
        let h_px = rem * height_rem;
        let r_px = rem * 0.9;
        let image_ready = matches!(image, ArtImage::Ready(_));
        let art = div()
            .relative()
            .w(w_px)
            .h(h_px)
            .rounded(r_px)
            .overflow_hidden()
            .bg(if image_ready { scrim_base } else { muted_bg })
            .child(match image {
                ArtImage::Ready(img) => img
                    .absolute()
                    .top(px(1.))
                    .left(px(1.))
                    .w((w_px - px(2.)).max(px(0.)))
                    .h((h_px - px(2.)).max(px(0.)))
                    .rounded((r_px - px(1.)).max(px(0.)))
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
                                    .h(rems(logo_rem))
                                    .max_w_full()
                                    .mb_0p5()
                                    .overflow_hidden()
                                    .child(
                                        logo.h(rems(logo_rem))
                                            .max_w(rems(logo_max_rem))
                                            .object_fit(ObjectFit::Contain),
                                    )
                                    .into_any_element(),
                                None => div()
                                    .w_full()
                                    .when(featured, |el| el.text_xl())
                                    .when(!featured, |el| el.text_base())
                                    .font_extrabold()
                                    .text_color(gpui_kit::white())
                                    .truncate()
                                    .child(game.title.clone())
                                    .into_any_element(),
                            })
                            .children(meta_line),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1p5()
                            .map(|row| {
                                if featured {
                                    row.children(primary).child(more)
                                } else {
                                    row.child(more).children(primary)
                                }
                            }),
                    ),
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
                game_menu(menu, &view, &menu_game, in_recent, window, cx)
            })
            .into_any_element()
    }

    pub(super) fn render_top_collapse_trigger(
        &self,
        title: SharedString,
        collapsed_hint: Option<SharedString>,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let hover_bg = irori_ui::surface::hover_wash(cx);
        let muted = theme.muted_foreground;
        let fg = theme.foreground;
        let primary = theme.primary;
        let pill_bg = theme
            .secondary
            .opacity(if theme.mode.is_dark() { 0.62 } else { 0.78 });
        let border = irori_ui::surface::hairline_color(cx);
        h_flex()
            .id("library-top-collapse")
            .debug_selector(|| "library-top-collapse".into())
            .keyboard_focusable(cx)
            .items_center()
            .gap_1p5()
            .h(rems(1.45))
            .px_2()
            .when(!collapsed, |el| el.ml(rems(-0.5)))
            .rounded_full()
            .when(collapsed, |el| {
                el.bg(pill_bg).border_1().border_color(border)
            })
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
            .child(div().size(px(6.)).rounded_full().bg(primary))
            .child(irori_ui::style::caption(title, cx))
            .when(collapsed, |el| {
                el.when_some(collapsed_hint, |el, hint| {
                    el.child(div().text_xs().text_color(muted.opacity(0.45)).child("·"))
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(fg)
                                .max_w(rems(20.))
                                .truncate()
                                .child(hint),
                        )
                })
            })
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
