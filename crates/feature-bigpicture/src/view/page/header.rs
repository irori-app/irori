//! 10-foot game page header: portrait cover art, frosted store badge, wordmark
//! or bold title, release/genre metadata, and semantic compatibility pills.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, rems,
};
use irori_core::{ControllerSupport, GameInfo};
use irori_ui::components::{GameCover, StoreLogo, art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};

use crate::layout::Metrics;
use crate::model::GameState;
use crate::text::store_name;
use crate::view::{BigPictureView, Colors};

/// Portrait cover width in the 10-foot header, in rem.
pub(super) const COVER_W: f32 = 8.5;
pub(super) const COMPACT_COVER_W: f32 = 5.5;
/// Logo height and max width in the 10-foot header, in rem.
const LOGO_H: f32 = 5.25;
const LOGO_MAX_W: f32 = 24.0;

/// Theme token colour for a ProtonDB tier label.
pub(super) fn protondb_color(tier: &str, c: Colors) -> Hsla {
    match tier {
        "Native" => c.blue,
        "Platinum" | "Gold" => c.green,
        "Silver" | "Bronze" => c.yellow,
        "Borked" => c.danger,
        _ => c.muted_foreground,
    }
}

/// Icon, translated label, and semantic colour for a Steam Deck status label.
pub(super) fn deck_badge(status: &str, c: Colors) -> Option<(IconName, SharedString, Hsla)> {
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

pub(super) fn genres(game: &GameInfo) -> &[String] {
    if !game.genres.is_empty() {
        &game.genres
    } else {
        game.extra.as_ref().map_or(&[], |e| e.genres.as_slice())
    }
}

pub(super) fn release_date(game: &GameInfo) -> Option<&str> {
    game.release_date
        .as_deref()
        .or_else(|| game.extra.as_ref().and_then(|e| e.release_date.as_deref()))
}

/// Compact semantic pill used for cached ProtonDB, Steam Deck, controller, and
/// collection badges.
pub(super) fn compat_pill(
    icon: Option<IconName>,
    dot: bool,
    label: SharedString,
    accent: Hsla,
    c: Colors,
    cx: &App,
) -> AnyElement {
    let dark = c.background.l < 0.5;
    let text_color = legible(accent, &[c.background], TEXT_CONTRAST, cx);
    let icon_color = legible(accent, &[c.background], ICON_CONTRAST, cx);
    h_flex()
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
        .when(dot, |d| {
            d.child(
                div()
                    .flex_shrink_0()
                    .size_1p5()
                    .rounded_full()
                    .bg(icon_color),
            )
        })
        .when_some(icon, |d, icon| {
            d.child(Icon::new(icon).xsmall().text_color(icon_color))
        })
        .child(label)
        .into_any_element()
}

/// Release year and genres under the title ("2026 · Action · Adventure").
fn facts_line(game: &GameInfo) -> Option<SharedString> {
    let mut parts: Vec<String> = release_date(game)
        .filter(|d| d.len() >= 4)
        .map(|d| d.chars().take(4).collect())
        .into_iter()
        .collect();
    parts.extend(genres(game).iter().take(3).cloned());
    (!parts.is_empty()).then(|| parts.join(" · ").into())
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
        let cover_w = if m.compact { COMPACT_COVER_W } else { COVER_W };
        let header_h = cover_w * 1.5;
        let is_dark = c.background.l < 0.5;
        // Store wordmarks are designed for dark backdrops; light themes show the bold title.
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
                .text_size(rems(if m.compact { 2.0 } else { 2.65 }))
                .line_height(rems(if m.compact { 2.4 } else { 3.0 }))
                .font_extrabold()
                .text_color(c.foreground)
                .line_clamp(if m.compact { 1 } else { 2 })
                .child(game.title.clone())
                .into_any_element(),
        };

        let compat = self.page.as_ref().and_then(|p| p.extras.compat);
        let mut pills: Vec<AnyElement> = Self::status_pill(game, state, cx)
            .map(|p| div().flex_shrink_0().child(p).into_any_element())
            .into_iter()
            .collect();
        if let Some(tier) = compat.and_then(|cc| cc.protondb) {
            pills.push(compat_pill(
                None,
                true,
                t_args("bigpicture.page.protondb_badge", &[("tier", tier)]),
                protondb_color(tier, c),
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
        if !m.compact {
            let lib = models(cx).library.read(cx);
            let game_id = game.id();
            for (cat, name) in lib.user.categories_in_order() {
                if !irori_ui::categories::contains(&cat, &game_id, &lib.user, &lib.categories) {
                    continue;
                }
                let look = lib.user.category_look(&cat);
                let icon = irori_ui::categories::icon_for(&cat, look.icon.as_deref());
                let tint =
                    irori_ui::categories::colour(look.colour.as_deref(), cx).unwrap_or(c.primary);
                pills.push(compat_pill(Some(icon), false, name.into(), tint, c, cx));
                if pills.len() >= 6 {
                    break;
                }
            }
        }

        let subtitle = facts_line(game).unwrap_or_else(|| Self::meta_line(game, state, false, cx));
        let store_pill = h_flex().child(
            h_flex()
                .flex_shrink_0()
                .gap_1p5()
                .items_center()
                .px_2p5()
                .py_0p5()
                .rounded_full()
                .bg(c.popover.opacity(if is_dark { 0.72 } else { 0.88 }))
                .border_1()
                .border_color(c.foreground.opacity(0.14))
                .text_xs()
                .font_bold()
                .text_color(c.foreground.opacity(0.84))
                .when_some(StoreLogo::of_runner(game.runner()), |d, logo| {
                    d.child(logo.icon().xsmall().text_color(c.foreground.opacity(0.84)))
                })
                .child(SharedString::from(store_name(game.runner()).to_uppercase())),
        );

        h_flex()
            .min_h(rems(header_h))
            .flex_shrink_0()
            .gap_6()
            .items_end()
            .child(
                div()
                    .flex_shrink_0()
                    .rounded(c.radius_lg)
                    .overflow_hidden()
                    .shadow_2xl()
                    .border_1()
                    .border_color(c.foreground.opacity(0.18))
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
                    .gap_2()
                    .pb_1()
                    .child(store_pill)
                    .child(heading)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_base()
                            .font_medium()
                            .text_color(c.foreground.opacity(0.82))
                            .child(subtitle),
                    )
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
            .into_any_element()
    }
}
