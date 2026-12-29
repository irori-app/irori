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
use irori_ui::i18n::t;
use irori_ui::style::{KeyboardFocusable as _, art_tint};
use irori_ui::theme::UiColors;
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

fn card_border_overlay(
    radius: gpui_kit::Rems,
    rest_edge: Hsla,
    primary: Hsla,
    group: SharedString,
) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .rounded(radius)
        .border_1()
        .border_color(rest_edge)
        .group_hover(group, move |s| {
            s.border_2().border_color(primary.opacity(0.88))
        })
        .into_any_element()
}

/// Sizing and emphasis flags for a top-row spotlight card.
#[derive(Clone, Copy)]
pub(super) struct TopCardSpec {
    pub featured: bool,
    pub in_recent: bool,
    pub width_rem: f32,
    pub height_rem: f32,
}

struct SpotlightPrimaryCtx<'a> {
    id: &'a irori_core::GameId,
    key: &'a str,
    state: &'a crate::commands::GameState,
    featured: bool,
    group: &'a SharedString,
    scrim_base: Hsla,
}

impl LibraryView {
    /// A landscape spotlight banner for "Continue playing" or "Favorites", sized
    /// dynamically by [`crate::grid::top_card_widths_for`].
    pub(super) fn render_card(
        &mut self,
        game: &Arc<GameInfo>,
        spec: TopCardSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let TopCardSpec {
            featured,
            in_recent,
            width_rem,
            height_rem,
        } = spec;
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
        let c = UiColors::of(cx);
        let theme = cx.theme();
        let (is_dark, mono) = (theme.mode.is_dark(), theme.mono_font_family.clone());
        let radius = rems(0.9);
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
            self.spotlight_primary_button(
                command,
                SpotlightPrimaryCtx {
                    id: &id,
                    key: &key,
                    state: &state,
                    featured,
                    group: &group,
                    scrim_base,
                },
                cx,
            )
        });

        let more = div()
            .flex_shrink_0()
            .when(!keep_more_visible, |el| {
                el.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.))
            })
            .child(self.spotlight_more_button(game, in_recent, scrim_base, cx));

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
            .bg(if image_ready { scrim_base } else { c.muted_bg })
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
            .child(div().absolute().inset_0().rounded(radius).bg(fade_side))
            .child(div().absolute().inset_0().rounded(radius).bg(fade_bottom))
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
            .child(card_border_overlay(
                radius,
                rest_edge,
                c.primary,
                group.clone(),
            ));

        let (view, menu_game, click_id, debug_key) = (
            cx.entity().downgrade(),
            game.clone(),
            id.clone(),
            key.clone(),
        );
        div()
            .id(ElementId::Name(format!("card:{key}").into()))
            .debug_selector(move || format!("top-card:{debug_key}"))
            .keyboard_focusable(cx)
            .group(group)
            .map(|el| crate::DraggedGame::attach(el, true, game, &self.images))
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

    /// Primary Play/Install/Stop trigger for a top-row spotlight card: pill CTA
    /// when `featured`, or a custom circular trigger whose hover escalates from
    /// card-hover translucent accent to solid `primary_hover` + glow.
    fn spotlight_primary_button(
        &self,
        command: GameCommand,
        ctx: SpotlightPrimaryCtx<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let theme = cx.theme();
        let (primary_fg, primary_hover) = (theme.primary_foreground, theme.primary_hover);
        let id = ctx.id.clone();
        let playing = command == GameCommand::Stop;
        let launching = ctx.state.launching;
        let label = command.label(ctx.state);
        let cmd_icon = command.icon(ctx.state);
        if ctx.featured {
            let button = Button::new(ElementId::Name(format!("card-primary:{}", ctx.key).into()))
                .rounded_full()
                .h(rems(2.35))
                .px_4()
                .icon(cmd_icon)
                .label(label)
                .loading(launching)
                .when(!playing, |b| b.primary())
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.run_command(&id, command.clone(), window, cx)
                }));
            return div()
                .rounded_full()
                .when(!playing, |d| {
                    d.shadow(vec![BoxShadow {
                        color: c.primary.opacity(0.44),
                        offset: point(px(0.), px(5.)),
                        blur_radius: px(18.),
                        spread_radius: px(-1.),
                        inset: false,
                    }])
                })
                .child(button)
                .into_any_element();
        }
        let tip = label.clone();
        let btn_id = SharedString::from(format!("card-primary:{}", ctx.key));
        let btn_sel = btn_id.clone();
        let btn_glow = vec![BoxShadow {
            color: c.primary.opacity(0.5),
            offset: point(px(0.), px(3.)),
            blur_radius: px(14.),
            spread_radius: px(0.),
            inset: false,
        }];
        let (rest_bg, rest_border, rest_fg) = if playing {
            (c.primary, c.primary, primary_fg)
        } else {
            (
                gpui_kit::transparent_black(),
                gpui_kit::white().opacity(0.24),
                gpui_kit::white(),
            )
        };
        div()
            .rounded_full()
            .bg(ctx.scrim_base.opacity(0.68))
            .child(
                h_flex()
                    .id(ElementId::Name(btn_id))
                    .debug_selector(move || btn_sel.to_string())
                    .keyboard_focusable(cx)
                    .size(rems(2.2))
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .bg(rest_bg)
                    .border_color(rest_border)
                    .text_color(rest_fg)
                    .cursor_pointer()
                    .when(!playing, |el| {
                        el.group_hover(ctx.group.clone(), move |s| {
                            s.bg(c.primary.opacity(0.26))
                                .border_color(c.primary.opacity(0.80))
                                .text_color(c.primary)
                        })
                    })
                    .hover(move |s| {
                        s.bg(primary_hover)
                            .border_color(primary_hover)
                            .text_color(primary_fg)
                            .shadow(btn_glow.clone())
                    })
                    .tooltip(move |window, cx| irori_ui::tooltip::plain(tip.clone(), window, cx))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        if !launching {
                            this.run_command(&id, command.clone(), window, cx);
                        }
                    }))
                    .child(Icon::new(if launching {
                        IconName::LoaderCircle
                    } else {
                        cmd_icon
                    })),
            )
            .into_any_element()
    }

    /// Circular dark-scrim "…" menu trigger paired with spotlight banner actions
    /// so it stays legible over bright artwork in both Night and Day themes.
    fn spotlight_more_button(
        &self,
        game: &Arc<GameInfo>,
        in_recent: bool,
        scrim_base: Hsla,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let key = game.id().key();
        let button = Button::new(ElementId::Name(format!("tile-more:{key}").into()))
            .ghost()
            .rounded_full()
            .size(rems(2.2))
            .p_0()
            .text_color(gpui_kit::white())
            .accessibility_label(t("library.tile.more_actions"))
            .tooltip(t("library.tile.more_actions"))
            .child(Icon::new(IconName::Ellipsis));
        div()
            .id(ElementId::Name(format!("tile-more-wrap:{key}").into()))
            .flex_shrink_0()
            .rounded_full()
            .bg(scrim_base.opacity(0.64))
            .border_1()
            .border_color(gpui_kit::white().opacity(0.24))
            .hover(|s| s.border_color(gpui_kit::white().opacity(0.45)))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(self.attach_game_menu(button, game, in_recent, cx))
    }

    pub(super) fn render_top_collapse_trigger(
        &self,
        title: SharedString,
        collapsed_hint: Option<SharedString>,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let hover_bg = irori_ui::surface::hover_wash(cx);
        let pill_bg = c.secondary.opacity(if cx.theme().mode.is_dark() {
            0.62
        } else {
            0.78
        });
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
                el.bg(pill_bg).border_1().border_color(c.hairline)
            })
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_click(cx.listener(move |this, _, _, cx| {
                let next = !this.ui_prefs.library_top_collapsed;
                this.ui_prefs.library_top_collapsed = next;
                let pending = Arc::new(());
                this.top_write = Some(Arc::downgrade(&pending));
                irori_ui::state::enqueue_blocking(cx, move |b| {
                    b.settings.update_app(|s| s.ui.library_top_collapsed = next);
                    drop(pending);
                });
                cx.notify();
            }))
            .child(
                Icon::new(if collapsed {
                    IconName::ChevronRight
                } else {
                    IconName::ChevronDown
                })
                .xsmall()
                .text_color(c.muted),
            )
            .child(div().size(px(6.)).rounded_full().bg(c.primary))
            .child(irori_ui::style::caption(title, cx))
            .when(collapsed, |el| {
                el.when_some(collapsed_hint, |el, hint| {
                    el.child(div().text_xs().text_color(c.muted.opacity(0.45)).child("·"))
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(c.fg)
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
