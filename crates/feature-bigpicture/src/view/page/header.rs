//! 10-foot Hero header: portrait cover art, wordmark or bold title, inline
//! compatibility pills, horizontal console Action Bar (`Play`, `Status`,
//! `Options`, `Favourite`), and borderless inline stats strip.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, Window, div, rems,
};
use irori_core::{ControllerSupport, ExtraInfo, GameInfo};
use irori_services::PlayStatus;
use irori_ui::components::{GameCover, StoreLogo, art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};

use super::{HeroBarButton, PageLayout, hero_bar_buttons};
use crate::layout::Metrics;
use crate::model::{GameState, click_acts, disabled_reason};
use crate::text::{self, store_name};
use crate::view::{BigPictureView, Colors, HeroZone, PageView};

/// Portrait cover width in the 10-foot hero header, in rem.
pub(crate) const COVER_W: f32 = 10.2;
pub(crate) const COMPACT_COVER_W: f32 = 6.5;
/// Logo height and max width in the 10-foot header, in rem.
const LOGO_H: f32 = 5.4;
const LOGO_MAX_W: f32 = 26.0;

/// Theme token colour for a ProtonDB tier label.
pub(crate) fn protondb_color(tier: &str, c: Colors) -> Hsla {
    match tier {
        "Native" => c.blue,
        "Platinum" | "Gold" => c.green,
        "Silver" | "Bronze" => c.yellow,
        "Borked" => c.danger,
        _ => c.muted_foreground,
    }
}

/// Colour dot for a [`PlayStatus`].
pub(crate) fn status_color(status: Option<PlayStatus>, c: Colors) -> Hsla {
    match status {
        Some(PlayStatus::Playing) => c.green,
        Some(PlayStatus::Beaten) => c.primary,
        Some(PlayStatus::PlanToPlay) => c.blue,
        Some(PlayStatus::OnHold) => c.yellow,
        Some(PlayStatus::Abandoned) => c.danger,
        Some(PlayStatus::NotPlayed) | None => c.muted_foreground,
    }
}

/// Icon, translated label, and semantic colour for a Steam Deck status label.
pub(crate) fn deck_badge(status: &str, c: Colors) -> Option<(IconName, SharedString, Hsla)> {
    let (icon, key, color) = match status {
        "Verified" => (
            IconName::CircleCheck,
            "bigpicture.page.deck_verified",
            c.green,
        ),
        "Playable" => (IconName::Info, "bigpicture.page.deck_playable", c.yellow),
        "Unsupported" => (IconName::Ban, "bigpicture.page.deck_unsupported", c.danger),
        _ => return None,
    };
    Some((icon, t(key), color))
}

pub(crate) fn genres<'a>(game: &'a GameInfo, extra: Option<&'a ExtraInfo>) -> &'a [String] {
    if !game.genres.is_empty() {
        &game.genres
    } else if let Some(e) = extra.filter(|e| !e.genres.is_empty()) {
        &e.genres
    } else {
        game.extra.as_ref().map_or(&[], |e| e.genres.as_slice())
    }
}

pub(crate) fn release_date<'a>(
    game: &'a GameInfo,
    extra: Option<&'a ExtraInfo>,
) -> Option<&'a str> {
    game.release_date
        .as_deref()
        .or_else(|| extra.and_then(|e| e.release_date.as_deref()))
        .or_else(|| game.extra.as_ref().and_then(|e| e.release_date.as_deref()))
}

/// Compact semantic pill used for cached ProtonDB, Steam Deck, controller, and
/// collection badges.
pub(crate) fn compat_pill(
    icon: Option<IconName>,
    dot: bool,
    label: SharedString,
    accent: Hsla,
    c: Colors,
    cx: &App,
) -> AnyElement {
    let lead = if dot {
        Some(
            div()
                .flex_shrink_0()
                .size_1p5()
                .rounded_full()
                .bg(legible(accent, &[c.background], ICON_CONTRAST, cx))
                .into_any_element(),
        )
    } else {
        icon.map(|ic| {
            Icon::new(ic)
                .xsmall()
                .text_color(legible(accent, &[c.background], ICON_CONTRAST, cx))
                .into_any_element()
        })
    };
    compat_pill_with_lead(lead, label, None, accent, c, cx)
}

/// Semantic ProtonDB tier pill rendered with the monochrome atom SVG mark and
/// tier label (`Gold`, `Platinum`, etc.).
pub(crate) fn protondb_pill(
    tier: &str,
    aria_label: Option<SharedString>,
    c: Colors,
    cx: &App,
) -> AnyElement {
    let accent = protondb_color(tier, c);
    let icon_color = legible(accent, &[c.background], ICON_CONTRAST, cx);
    let lead = Some(
        irori_ui::components::protondb_icon()
            .size(rems(0.75))
            .flex_shrink_0()
            .text_color(icon_color)
            .into_any_element(),
    );
    compat_pill_with_lead(
        lead,
        SharedString::from(tier.to_owned()),
        aria_label,
        accent,
        c,
        cx,
    )
}

fn compat_pill_with_lead(
    lead: Option<AnyElement>,
    label: SharedString,
    aria_label: Option<SharedString>,
    accent: Hsla,
    c: Colors,
    cx: &App,
) -> AnyElement {
    let dark = c.background.l < 0.5;
    let text_color = legible(accent, &[c.background], TEXT_CONTRAST, cx);
    let base = h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_1p5()
        .px_2p5()
        .py_0p5()
        .rounded_full()
        .bg(accent.opacity(if dark { 0.16 } else { 0.12 }))
        .border_1()
        .border_color(accent.opacity(if dark { 0.36 } else { 0.30 }))
        .text_xs()
        .font_semibold()
        .text_color(text_color)
        .children(lead)
        .child(label);
    match aria_label {
        Some(a) => base
            .id(ElementId::Name(a.clone()))
            .aria_label(a)
            .into_any_element(),
        None => base.into_any_element(),
    }
}

fn stat_item(label: SharedString, value: AnyElement, c: Colors) -> AnyElement {
    v_flex()
        .flex_shrink_0()
        .gap_0p5()
        .child(
            div()
                .text_xs()
                .font_bold()
                .text_color(c.muted_foreground)
                .child(SharedString::from(label.to_uppercase())),
        )
        .child(
            h_flex()
                .items_center()
                .gap_1p5()
                .text_base()
                .font_semibold()
                .text_color(c.foreground)
                .child(value),
        )
        .into_any_element()
}

impl BigPictureView {
    pub(super) fn render_page_header(
        &self,
        game: &Arc<GameInfo>,
        state: GameState,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let narrow = PageLayout::of(m.width) == PageLayout::Narrow;
        let cover_w = if m.compact || narrow {
            COMPACT_COVER_W
        } else {
            COVER_W
        };
        let is_dark = c.background.l < 0.5;
        let page_ref = self.page.as_ref();
        let extra = page_ref.and_then(|p| p.extras.extra.as_ref());

        // Store wordmarks are designed for dark backdrops; light themes show bold title.
        let logo = Some(game)
            .filter(|_| is_dark && !m.compact)
            .and_then(|g| g.art_logo.as_deref())
            .filter(|url| !url.is_empty())
            .and_then(|url| art_img(url, physical_width(rems(LOGO_MAX_W), window), true, cx));

        let heading = match logo {
            Some(logo) => div()
                .id("bp-page-title")
                .role(Role::Heading)
                .aria_label(SharedString::from(game.title.clone()))
                .h(rems(LOGO_H))
                .max_w_full()
                .overflow_hidden()
                .child(
                    logo.image_cache(&self.image_cache)
                        .h(rems(LOGO_H))
                        .max_w(rems(LOGO_MAX_W))
                        .object_fit(ObjectFit::Contain),
                )
                .into_any_element(),
            None => div()
                .id("bp-page-title")
                .role(Role::Heading)
                .text_size(rems(if m.compact || narrow { 2.0 } else { 2.85 }))
                .line_height(rems(if m.compact || narrow { 2.35 } else { 3.1 }))
                .font_extrabold()
                .text_color(c.foreground)
                .line_clamp(if m.compact { 1 } else { 2 })
                .child(game.title.clone())
                .into_any_element(),
        };

        let compat = page_ref.and_then(|p| p.extras.compat);
        let mut pills: Vec<AnyElement> = Self::status_pill(game, state, cx)
            .map(|p| div().flex_shrink_0().child(p).into_any_element())
            .into_iter()
            .collect();
        if let Some(tier) = compat.and_then(|cc| cc.protondb) {
            pills.push(protondb_pill(
                tier,
                Some(t_args("bigpicture.page.protondb_badge", &[("tier", tier)])),
                c,
                cx,
            ));
        }
        if let Some((icon, label, color)) = compat
            .and_then(|cc| cc.steam_deck)
            .and_then(|s| deck_badge(s, c))
        {
            pills.push(compat_pill(Some(icon), false, label, color, c, cx));
        }
        if let Some(support) = (!m.compact).then_some(game.controller_support).flatten() {
            let key = match support {
                ControllerSupport::Full => "bigpicture.details.controller_full",
                ControllerSupport::Partial => "bigpicture.details.controller_partial",
            };
            pills.push(compat_pill(
                Some(IconName::Gamepad2),
                false,
                t(key),
                c.foreground,
                c,
                cx,
            ));
        }

        // Horizontal console action bar: Play (no "Windows" badge!), Status picker,
        // Options, Favourite.
        let buttons = hero_bar_buttons(state);
        let bar_focused = self.overlay.is_none()
            && page_ref.is_some_and(|p| p.view == PageView::Hero && p.zone == HeroZone::ActionBar);
        let active_bar_ix = page_ref
            .map(|p| p.bar_ix.min(buttons.len().saturating_sub(1)))
            .unwrap_or(0);
        let cur_status = irori_ui::play_status::of(&game.id(), cx);
        let status_label = match cur_status {
            Some(s) => irori_ui::play_status::label(s),
            None => t("bigpicture.overlay.no_status"),
        };
        let status_dot = status_color(cur_status, c);
        let btn_bg = if irori_ui::theme::reduce_transparency(cx) {
            c.popover
        } else {
            c.popover.opacity(if is_dark { 0.72 } else { 0.90 })
        };

        let bar_els: Vec<AnyElement> = buttons
            .iter()
            .copied()
            .enumerate()
            .map(|(ix, btn)| {
                let focused = bar_focused && ix == active_bar_ix;
                let id_str = match btn {
                    HeroBarButton::Primary(_) => "bp-hero-play",
                    HeroBarButton::Stop => "bp-hero-stop",
                    HeroBarButton::Status => "bp-hero-status",
                    HeroBarButton::Options => "bp-hero-options",
                    HeroBarButton::Favourite => "bp-hero-fav",
                };
                let (disabled, pending) = match btn {
                    HeroBarButton::Primary(act) => (
                        disabled_reason(act, state).is_some(),
                        self.pending.contains(&game.id()),
                    ),
                    HeroBarButton::Stop => (false, self.pending.contains(&game.id())),
                    _ => (false, false),
                };
                let is_resume = matches!(
                    btn,
                    HeroBarButton::Primary(crate::model::GameAction::BackToGame)
                );
                let is_stop = matches!(btn, HeroBarButton::Stop);
                let ink = if focused {
                    if is_stop {
                        gpui_kit::white()
                    } else {
                        c.primary_foreground
                    }
                } else if is_stop {
                    c.danger
                } else {
                    c.foreground
                };

                let base = h_flex()
                    .id(id_str)
                    .role(Role::Button)
                    .h(rems(3.05))
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .rounded_full()
                    .border_2()
                    .cursor_pointer()
                    .text_base()
                    .when(disabled, |d| d.opacity(0.5))
                    .map(|d| match btn {
                        HeroBarButton::Primary(_) => d.min_w(rems(10.0)).px_5(),
                        HeroBarButton::Stop => d.px_5(),
                        HeroBarButton::Status => d.min_w(rems(12.2)).px_4().justify_between(),
                        HeroBarButton::Options => d.px_5(),
                        HeroBarButton::Favourite => d.w(rems(3.05)),
                    })
                    .map(|d| {
                        if focused && is_stop {
                            d.bg(c.danger)
                                .border_color(c.danger)
                                .text_color(gpui_kit::white())
                                .font_bold()
                                .shadow_lg()
                        } else if focused {
                            d.bg(c.primary)
                                .border_color(c.primary)
                                .text_color(c.primary_foreground)
                                .font_bold()
                                .shadow_lg()
                        } else if is_resume {
                            d.bg(c.green.opacity(if is_dark { 0.24 } else { 0.16 }))
                                .border_color(c.green.opacity(0.68))
                                .text_color(c.foreground)
                                .font_bold()
                                .hover(|s| s.bg(c.green.opacity(0.34)))
                        } else if is_stop {
                            d.bg(c.danger.opacity(if is_dark { 0.16 } else { 0.12 }))
                                .border_color(c.danger.opacity(0.55))
                                .text_color(c.danger)
                                .font_semibold()
                                .hover(|s| s.bg(c.danger.opacity(0.26)))
                        } else if matches!(btn, HeroBarButton::Primary(_)) {
                            d.bg(c.primary.opacity(if is_dark { 0.22 } else { 0.16 }))
                                .border_color(c.primary.opacity(0.55))
                                .text_color(c.foreground)
                                .font_semibold()
                                .hover(|s| s.bg(c.primary.opacity(0.32)))
                        } else if matches!(btn, HeroBarButton::Favourite) && state.favourite {
                            d.bg(c.primary.opacity(0.18))
                                .border_color(c.primary.opacity(0.55))
                                .text_color(c.primary)
                                .hover(|s| s.bg(c.primary.opacity(0.28)))
                        } else {
                            d.bg(btn_bg)
                                .border_color(c.foreground.opacity(0.16))
                                .text_color(c.foreground)
                                .font_semibold()
                                .hover(|s| s.bg(c.foreground.opacity(0.14)))
                        }
                    });

                let inner = match btn {
                    HeroBarButton::Primary(act) => base
                        .child(if pending {
                            Spinner::new().into_any_element()
                        } else {
                            Icon::new(act.icon()).text_color(ink).into_any_element()
                        })
                        .child(act.label()),
                    HeroBarButton::Stop => base
                        .child(if pending {
                            Spinner::new().into_any_element()
                        } else {
                            Icon::new(crate::model::GameAction::Stop.icon())
                                .text_color(ink)
                                .into_any_element()
                        })
                        .child(crate::model::GameAction::Stop.label()),
                    HeroBarButton::Status => base
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(div().size_2().rounded_full().flex_shrink_0().bg(status_dot))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(ink.opacity(0.72))
                                        .child(t("bigpicture.page.play_status")),
                                )
                                .child(div().font_bold().child(status_label.clone())),
                        )
                        .child(
                            Icon::new(IconName::ChevronDown)
                                .small()
                                .text_color(ink.opacity(0.75)),
                        ),
                    HeroBarButton::Options => base
                        .child(Icon::new(IconName::Settings).small().text_color(ink))
                        .child(t("bigpicture.page.options")),
                    HeroBarButton::Favourite => base.child(
                        Icon::new(if state.favourite {
                            IconName::StarFill
                        } else {
                            IconName::Star
                        })
                        .text_color(if focused {
                            c.primary_foreground
                        } else if state.favourite {
                            c.primary
                        } else {
                            c.foreground
                        }),
                    ),
                };

                inner
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if !click_acts(event.click_count()) {
                            return;
                        }
                        if let Some(page) = &mut this.page {
                            page.zone = HeroZone::ActionBar;
                            page.bar_ix = ix;
                        }
                        if let Some(g) = this.page_game(cx) {
                            this.activate_hero_button(btn, g, window, cx);
                        }
                        this.focus.focus(window, cx);
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();

        // Borderless inline stats strip: Playtime, Last played, Platform, Released, Review.
        let library = models(cx).library.read(cx);
        let id = game.id();
        let minutes = library.playtime_minutes(&id);
        let playtime = if minutes > 0 {
            text::playtime(minutes)
        } else {
            t("bigpicture.info.never_played")
        };
        let last_played = library
            .last_played(&id)
            .and_then(text::last_played)
            .unwrap_or_else(|| t("bigpicture.info.never_played"));
        let released_year: Option<SharedString> = release_date(game, extra)
            .filter(|d| d.len() >= 4)
            .map(|d| d.chars().take(4).collect::<String>().into());

        let store_el = h_flex()
            .items_center()
            .gap_1p5()
            .when_some(StoreLogo::of_runner(game.runner()), |d, logo| {
                d.child(logo.icon().small().text_color(c.foreground.opacity(0.9)))
            })
            .child(store_name(game.runner()))
            .into_any_element();

        let mut stats = vec![
            stat_item(
                t("bigpicture.details.playtime"),
                div().child(playtime).into_any_element(),
                c,
            ),
            stat_item(
                t("bigpicture.details.last_played"),
                div().child(last_played).into_any_element(),
                c,
            ),
            stat_item(t("bigpicture.details.store"), store_el, c),
        ];
        if let Some(year) = released_year {
            stats.push(stat_item(
                t("bigpicture.details.released"),
                div().child(year).into_any_element(),
                c,
            ));
        }
        if let Some(rating) = game.rating {
            stats.push(stat_item(
                t("bigpicture.page.compat_rating"),
                div().child(format!("{rating} / 100")).into_any_element(),
                c,
            ));
        }

        h_flex()
            .w_full()
            .pt(rems(if m.compact { 0.4 } else { 1.6 }))
            .gap(rems(if m.compact || narrow { 1.25 } else { 2.0 }))
            .items_end()
            .child(
                div()
                    .flex_shrink_0()
                    .rounded(rems(0.95))
                    .overflow_hidden()
                    .shadow_2xl()
                    .border_1()
                    .border_color(c.foreground.opacity(0.22))
                    .child(
                        GameCover::new(game.clone())
                            .width(rems(cover_w))
                            .radius(c.radius_lg),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(rems(if m.compact { 0.75 } else { 1.05 }))
                    .child(
                        v_flex()
                            .gap_2()
                            .child(heading)
                            .when(!pills.is_empty(), |d| {
                                d.child(
                                    h_flex()
                                        .gap_2()
                                        .min_w_0()
                                        .items_center()
                                        .flex_wrap()
                                        .children(pills),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .id("bp-hero-bar")
                            .flex_wrap()
                            .items_center()
                            .gap_2p5()
                            .children(bar_els),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_x_7()
                            .gap_y_3()
                            .pt_0p5()
                            .children(stats),
                    ),
            )
            .into_any_element()
    }
}
