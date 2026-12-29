//! Pure non-generic tile sub-renderers shared by [`super::tile`]:
//! top-right markers, status overlay, bottom badge strip, and caption rows.

use gpui_kit::assets::IconName;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ElementId, Hsla, Img, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Pixels, Rems, SharedString, Styled as _, StyledImage as _, div,
};
use irori_core::StatusKind;
use irori_core::settings::CoverCaption;
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::gliding_progress;

use crate::commands::GameState;
use crate::format::CardMetadata;

#[derive(Clone, Copy)]
pub(super) struct TileStatusSummary {
    pub(super) passive: Option<&'static str>,
    pub(super) kind: Option<StatusKind>,
    pub(super) percent: Option<f32>,
    pub(super) busy: bool,
}

impl TileStatusSummary {
    pub(super) fn of(raw: Option<&irori_core::GameStatus>, passive: Option<&'static str>) -> Self {
        Self {
            passive,
            kind: raw.map(|s| s.kind),
            percent: raw.and_then(|s| s.progress.and_then(|p| p.percent)),
            busy: raw.is_some_and(|s| {
                s.kind.is_busy() && !matches!(s.kind, StatusKind::Playing | StatusKind::Queued)
            }),
        }
    }
}

pub(super) struct TileFooterBadges {
    pub(super) top_tags: Option<AnyElement>,
    pub(super) foot_tags: Option<AnyElement>,
    pub(super) compat_badge: Option<crate::compat_badges::CompatBadge>,
    pub(super) playtime_text: Option<String>,
    pub(super) ext_badges: Vec<AnyElement>,
    pub(super) width_rem: f32,
}

pub(super) struct TileHoverCtx {
    pub(super) id: irori_core::GameId,
    pub(super) key: SharedString,
    pub(super) banner: bool,
    pub(super) show_hover_title: bool,
    pub(super) in_recent: bool,
    pub(super) radius: Pixels,
    pub(super) bg: Hsla,
}

pub(super) struct TileCaptionCtx {
    pub(super) caption_kind: CoverCaption,
    pub(super) caption_text: String,
    pub(super) card_meta: CardMetadata,
    pub(super) dim: bool,
    pub(super) muted: Hsla,
    pub(super) key: SharedString,
}

/// Transparent stage displaying a validated cartridge or disc PNG cutout
/// (`ObjectFit::Contain`) floating directly over the library backdrop.
pub(in crate::view) fn render_physical_media_stage(
    image: Img,
    width: Rems,
    height: Rems,
    radius: Pixels,
    padding: Rems,
    debug_id: Option<SharedString>,
    _cx: &App,
) -> AnyElement {
    div()
        .when_some(debug_id, |el, sel| {
            el.debug_selector(move || sel.to_string())
        })
        .relative()
        .w(width)
        .h(height)
        .flex_shrink_0()
        .overflow_hidden()
        .rounded(radius)
        .flex()
        .items_center()
        .justify_center()
        .p(padding)
        .child(image.size_full().object_fit(ObjectFit::Contain))
        .into_any_element()
}

pub(super) fn render_tile_markers(
    state: &GameState,
    copies: usize,
    show_copies_badge: bool,
    favourite_star: bool,
    scrim: Hsla,
) -> Div {
    let icon_pill = |icon| {
        div()
            .p_1()
            .rounded_full()
            .bg(scrim)
            .child(Icon::new(icon).xsmall())
    };
    h_flex()
        .absolute()
        .top_2()
        .right_2()
        .gap_1()
        .when(show_copies_badge, |el| {
            el.child(
                h_flex()
                    .gap_0p5()
                    .px_1()
                    .py_0p5()
                    .rounded_full()
                    .bg(scrim)
                    .text_xs()
                    .child(Icon::new(IconName::Layers).xsmall())
                    .child(copies.to_string()),
            )
        })
        .when(
            state.has_update && state.installed && !state.sideload,
            |el| el.child(icon_pill(IconName::CircleArrowDown)),
        )
        .when(state.favourite && favourite_star, |el| {
            el.child(icon_pill(IconName::Star))
        })
}

pub(super) fn render_tile_status_overlay(
    status: TileStatusSummary,
    queue_place: Option<usize>,
    busy_more: Option<AnyElement>,
    key: &SharedString,
    scrim: Hsla,
) -> Option<AnyElement> {
    match status
        .passive
        .map(|_| StatusKind::Playing)
        .or(status.kind)?
    {
        StatusKind::Playing => Some(
            div()
                .debug_selector(|| "tile-session-status".into())
                .absolute()
                .bottom_2()
                .left_2()
                .child(
                    Tag::success()
                        .xsmall()
                        .child(t(status.passive.unwrap_or("library.status.playing"))),
                )
                .into_any_element(),
        ),
        StatusKind::Queued => Some(
            div()
                .absolute()
                .bottom_2()
                .left_2()
                .child(
                    Tag::secondary()
                        .xsmall()
                        .child(crate::i18n::queued_label(queue_place)),
                )
                .into_any_element(),
        ),
        kind if kind.is_busy() => {
            let pct = status.percent;
            Some(
                v_flex()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .p_2()
                    .gap_1()
                    .bg(scrim)
                    .child(
                        h_flex()
                            .gap_2()
                            .text_xs()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(crate::i18n::status_label(kind)),
                            )
                            .children(pct.map(|p| {
                                t_args("library.status.percent", &[("percent", &format!("{p:.0}"))])
                            }))
                            .children(busy_more),
                    )
                    .child(gliding_progress(
                        ElementId::Name(format!("progress:{key}").into()),
                        pct,
                    ))
                    .into_any_element(),
            )
        }
        _ => None,
    }
}

fn render_playtime_pill(
    playtime: String,
    key: SharedString,
    scrim: Hsla,
    fg: Hsla,
) -> impl IntoElement {
    h_flex()
        .debug_selector(move || format!("cover-playtime:{key}"))
        .max_w_full()
        .min_w_0()
        .overflow_hidden()
        .items_center()
        .gap_1()
        .px_1p5()
        .py_0p5()
        .rounded_full()
        .bg(scrim)
        .text_xs()
        .font_semibold()
        .text_color(fg)
        .child(Icon::new(IconName::Clock).xsmall().flex_none())
        .child(div().min_w_0().truncate().child(playtime))
}

pub(super) fn render_tile_footer_badges(
    badges: TileFooterBadges,
    key: &SharedString,
    scrim: Hsla,
    cx: &App,
) -> Option<AnyElement> {
    let TileFooterBadges {
        top_tags,
        foot_tags,
        compat_badge,
        playtime_text,
        ext_badges,
        width_rem,
    } = badges;
    let cover_compat = compat_badge.filter(|b| b.tier.is_some());
    let has_foot_row = cover_compat.is_some() || playtime_text.is_some();
    if top_tags.is_none() && foot_tags.is_none() && !has_foot_row && ext_badges.is_empty() {
        return None;
    }
    let fg = cx.theme().foreground;
    let compact_compat = cover_compat.is_some() && playtime_text.is_some() && width_rem < 10.5;

    let foot_block = (foot_tags.is_some() || has_foot_row || !ext_badges.is_empty()).then(|| {
        let mut col = v_flex()
            .absolute()
            .bottom_2()
            .left_2()
            .right_2()
            .gap_1()
            .children(foot_tags);
        if !ext_badges.is_empty() {
            let ext_key = key.clone();
            col =
                col.child(
                    h_flex()
                        .debug_selector(move || format!("tile-ext-badges:{ext_key}"))
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .items_center()
                        .gap_1()
                        .flex_wrap()
                        .children(ext_badges.into_iter().map(|badge| {
                            div().flex_shrink_0().rounded_full().bg(scrim).child(badge)
                        })),
                );
        }
        if has_foot_row {
            let compat_el = cover_compat.map(|badge| {
                crate::compat_badges::render_cover_pill_sized(badge, scrim, compact_compat, cx)
            });
            let playtime_el = playtime_text
                .map(|playtime| render_playtime_pill(playtime, key.clone(), scrim, fg));
            col = col.child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap_1()
                    .when_some(compat_el, |row, el| {
                        row.child(div().min_w_0().flex_shrink_0().child(el))
                    })
                    .when_some(playtime_el, |row, el| {
                        row.child(div().ml_auto().max_w_full().min_w_0().child(el))
                    }),
            );
        }
        col
    });

    Some(
        div()
            .absolute()
            .inset_0()
            .children(top_tags)
            .children(foot_block)
            .into_any_element(),
    )
}

pub(super) fn render_tile_caption(title: &str, ctx: TileCaptionCtx) -> Option<AnyElement> {
    if matches!(ctx.caption_kind, CoverCaption::None | CoverCaption::Hover) {
        return None;
    }
    let TileCaptionCtx {
        caption_kind,
        caption_text,
        card_meta,
        dim,
        muted,
        key,
    } = ctx;
    let has_playtime = card_meta.playtime.is_some();
    let has_caption = !caption_text.is_empty();
    let show_meta = caption_kind == CoverCaption::Full
        && (has_caption || card_meta.sorted_by.is_some() || has_playtime);

    Some(
        v_flex()
            .min_w_0()
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .truncate()
                    .when(dim, |el| el.text_color(muted))
                    .child(title.to_owned()),
            )
            .when(show_meta, |el| {
                el.child(
                    h_flex()
                        .min_w_0()
                        .overflow_hidden()
                        .gap_1()
                        .text_xs()
                        .text_color(muted)
                        .when_some(card_meta.sorted_by, |el, (icon, value)| {
                            el.child(Icon::new(icon).xsmall().flex_none())
                                .child(div().min_w_0().truncate().child(value))
                                .when(has_playtime || has_caption, |el| {
                                    el.child(div().flex_none().child("·"))
                                })
                        })
                        .when_some(card_meta.playtime, |el, playtime| {
                            el.child(
                                h_flex()
                                    .debug_selector(move || format!("tile-playtime:{key}"))
                                    .min_w_0()
                                    .gap_1()
                                    .child(Icon::new(IconName::Clock).xsmall().flex_none())
                                    .child(div().min_w_0().truncate().child(playtime)),
                            )
                            .when(has_caption, |el| el.child(div().flex_none().child("·")))
                        })
                        .when(has_caption, |el| {
                            el.child(div().min_w_0().truncate().child(caption_text))
                        }),
                )
            })
            .into_any_element(),
    )
}
