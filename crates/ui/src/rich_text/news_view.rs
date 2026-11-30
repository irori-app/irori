//! Native GPUI renderer for [`NewsBlock`] slices produced by
//! [`super::prepare_steam_news`]: interleaves sanitized `TextView::markdown`
//! sections with native `art_image` + `LruImageCache` inline images and
//! 16:9 inline-playable video / YouTube cards.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, Entity, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Rems, StatefulInteractiveElement as _, Styled as _, StyledImage as _, div,
    rems,
};

use super::news_video::{NewsVideoHost, NewsVideoSource, VIDEO_CARD_H_REM, VIDEO_CARD_MAX_W_REM};
use super::{NewsBlock, rich_text_keyed};
use crate::art::LruImageCache;
use crate::components::{ArtImage, art_image};
use crate::i18n::t;

/// Physical width bucket requested from `ArtStore` for inline news images.
const NEWS_INLINE_IMAGE_PX: u32 = 1280;

/// Height of a standard 2-column gallery tile in rem.
const GALLERY_TILE_H_REM: f32 = 16.;
/// Height of a full-width lead tile in an odd-count gallery in rem.
const GALLERY_LEAD_H_REM: f32 = 24.;

/// Render ordered [`NewsBlock`] items (sanitized Markdown, native inline
/// images, responsive 2-column image galleries for consecutive image runs,
/// and 16:9 inline-playable video/YouTube cards) inside a vertical stack.
pub fn render_news_blocks(
    key_prefix: &str,
    blocks: &[NewsBlock],
    max_image_height: Rems,
    image_cache: Option<&Entity<LruImageCache>>,
    video_host: Option<&Entity<NewsVideoHost>>,
    cx: &mut App,
) -> AnyElement {
    let mut container = v_flex().w_full().gap_3p5();
    let mut idx = 0;

    while idx < blocks.len() {
        if matches!(blocks[idx], NewsBlock::Image { .. }) {
            let run_start = idx;
            while idx < blocks.len() && matches!(blocks[idx], NewsBlock::Image { .. }) {
                idx += 1;
            }
            let run = &blocks[run_start..idx];
            if run.len() == 1 {
                if let NewsBlock::Image { url, link_url } = &run[0]
                    && let Some(el) = render_single_image(
                        key_prefix,
                        run_start,
                        url,
                        link_url.as_deref(),
                        max_image_height,
                        image_cache,
                        cx,
                    )
                {
                    container = container.child(el);
                }
            } else if let Some(gallery) =
                render_image_gallery(key_prefix, run_start, run, image_cache, cx)
            {
                container = container.child(gallery);
            }
            continue;
        }

        match &blocks[idx] {
            NewsBlock::Markdown(md) => {
                container = container.child(rich_text_keyed(format!("{key_prefix}:md:{idx}"), md));
            }
            NewsBlock::Image { .. } => {}
            NewsBlock::Video {
                stream_url,
                poster_url,
            } => {
                if let Some(ext_url) = crate::web_url(stream_url) {
                    let slot_key = format!("{key_prefix}:vid:{idx}");
                    if let Some(player) =
                        video_host.and_then(|h| h.read(cx).active_player(&slot_key))
                    {
                        container =
                            container.child(div().w_full().flex().justify_center().child(player));
                    } else {
                        let poster_art = poster_url
                            .as_deref()
                            .map(|u| art_image(u, NEWS_INLINE_IMAGE_PX, false, cx))
                            .unwrap_or(ArtImage::Missing);
                        let source = NewsVideoSource::Direct {
                            stream_url: ext_url.clone(),
                            poster_url: poster_url.clone(),
                        };
                        container = container.child(div().w_full().flex().justify_center().child(
                            render_video_card(
                                VideoCardArgs {
                                    slot_key: &slot_key,
                                    thumb: poster_art,
                                    external_url: ext_url,
                                    external_label: t("ui.news.open_video"),
                                    source,
                                    image_cache,
                                    video_host,
                                },
                                cx,
                            ),
                        ));
                    }
                }
            }
            NewsBlock::YouTube {
                video_id,
                watch_url,
                thumbnail_url,
                fallback_thumbnail_url,
            } => {
                if let Some(watch) = crate::web_url(watch_url) {
                    let slot_key = format!("{key_prefix}:yt:{idx}");
                    if let Some(player) =
                        video_host.and_then(|h| h.read(cx).active_player(&slot_key))
                    {
                        container =
                            container.child(div().w_full().flex().justify_center().child(player));
                    } else {
                        // Try crisp 16:9 `maxresdefault.jpg` first; fall back to `hqdefault.jpg`
                        // which `ObjectFit::Cover` in our 16:9 container crops cleanly without
                        // top/bottom letterbox bars.
                        let thumb_art =
                            match art_image(thumbnail_url, NEWS_INLINE_IMAGE_PX, false, cx) {
                                ArtImage::Missing => art_image(
                                    fallback_thumbnail_url,
                                    NEWS_INLINE_IMAGE_PX,
                                    false,
                                    cx,
                                ),
                                other => other,
                            };
                        let source = NewsVideoSource::YouTube {
                            video_id: video_id.clone(),
                            watch_url: watch.clone(),
                            thumbnail_url: thumbnail_url.clone(),
                            fallback_thumbnail_url: fallback_thumbnail_url.clone(),
                        };
                        container = container.child(div().w_full().flex().justify_center().child(
                            render_video_card(
                                VideoCardArgs {
                                    slot_key: &slot_key,
                                    thumb: thumb_art,
                                    external_url: watch,
                                    external_label: t("ui.news.watch_youtube"),
                                    source,
                                    image_cache,
                                    video_host,
                                },
                                cx,
                            ),
                        ));
                    }
                }
            }
        }
        idx += 1;
    }

    container.into_any_element()
}

fn render_single_image(
    key_prefix: &str,
    idx: usize,
    url: &str,
    link_url: Option<&str>,
    max_image_height: Rems,
    image_cache: Option<&Entity<LruImageCache>>,
    cx: &mut App,
) -> Option<AnyElement> {
    let open_target = link_url
        .and_then(crate::web_url)
        .or_else(|| crate::web_url(url));
    match art_image(url, NEWS_INLINE_IMAGE_PX, false, cx) {
        ArtImage::Ready(img) => {
            let mut styled = img
                .w_full()
                .max_h(max_image_height)
                .rounded_md()
                .object_fit(ObjectFit::Contain);
            if let Some(cache) = image_cache {
                styled = styled.image_cache(cache);
            }
            let frame = if let Some(target) = open_target {
                div()
                    .id(ElementId::Name(format!("{key_prefix}:img:{idx}").into()))
                    .w_full()
                    .flex()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(move |_, _, cx| cx.open_url(&target))
                    .child(styled)
                    .into_any_element()
            } else {
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(styled)
                    .into_any_element()
            };
            Some(frame)
        }
        ArtImage::Loading => Some(
            Skeleton::new()
                .w_full()
                .h(rems(14.))
                .rounded_md()
                .into_any_element(),
        ),
        ArtImage::Missing => open_target.map(|target| {
            Button::new(ElementId::Name(format!("{key_prefix}:img-fb:{idx}").into()))
                .xsmall()
                .ghost()
                .icon(IconName::ExternalLink)
                .label(t("ui.news.open_image"))
                .on_click(move |_, _, cx| cx.open_url(&target))
                .into_any_element()
        }),
    }
}

fn render_image_gallery(
    key_prefix: &str,
    start_idx: usize,
    run: &[NewsBlock],
    image_cache: Option<&Entity<LruImageCache>>,
    cx: &mut App,
) -> Option<AnyElement> {
    let surface_bg = cx.theme().muted.opacity(0.25);
    let mut resolved = Vec::with_capacity(run.len());
    for (offset, block) in run.iter().enumerate() {
        let NewsBlock::Image { url, link_url } = block else {
            continue;
        };
        let art = art_image(url, NEWS_INLINE_IMAGE_PX, false, cx);
        if matches!(art, ArtImage::Missing) {
            continue;
        }
        let open_target = link_url
            .as_deref()
            .and_then(crate::web_url)
            .or_else(|| crate::web_url(url));
        resolved.push((start_idx + offset, art, open_target));
    }

    if resolved.is_empty() {
        return None;
    }

    let odd_count = resolved.len() % 2 == 1;
    let mut grid = div().w_full().grid().grid_cols(2).gap_3();

    for (pos, (idx, art, open_target)) in resolved.into_iter().enumerate() {
        let is_lead = odd_count && pos == 0;
        let height = if is_lead {
            rems(GALLERY_LEAD_H_REM)
        } else {
            rems(GALLERY_TILE_H_REM)
        };
        let tile: AnyElement = match art {
            ArtImage::Ready(img) => {
                let mut styled = img.size_full().object_fit(ObjectFit::Cover);
                if let Some(cache) = image_cache {
                    styled = styled.image_cache(cache);
                }
                let mut cell = div()
                    .id(ElementId::Name(format!("{key_prefix}:gal:{idx}").into()))
                    .w_full()
                    .h(height)
                    .rounded_md()
                    .overflow_hidden()
                    .bg(surface_bg)
                    .when(is_lead, |d| d.col_span(2));
                if let Some(target) = open_target {
                    cell = cell
                        .cursor_pointer()
                        .on_click(move |_, _, cx| cx.open_url(&target));
                }
                cell.child(styled).into_any_element()
            }
            ArtImage::Loading => Skeleton::new()
                .w_full()
                .h(height)
                .rounded_md()
                .when(is_lead, |s| s.col_span(2))
                .into_any_element(),
            ArtImage::Missing => continue,
        };
        grid = grid.child(tile);
    }

    Some(grid.into_any_element())
}

struct VideoCardArgs<'a> {
    slot_key: &'a str,
    thumb: ArtImage,
    external_url: String,
    external_label: gpui_kit::SharedString,
    source: NewsVideoSource,
    image_cache: Option<&'a Entity<LruImageCache>>,
    video_host: Option<&'a Entity<NewsVideoHost>>,
}

fn render_video_card(args: VideoCardArgs<'_>, cx: &mut App) -> AnyElement {
    let VideoCardArgs {
        slot_key,
        thumb,
        external_url,
        external_label,
        source,
        image_cache,
        video_host,
    } = args;
    let theme = cx.theme();
    let pill_bg = theme.background.opacity(0.85);
    let pill_border = theme.border;
    let play_color = theme.primary;
    let surface_bg = theme.muted;
    let radius = theme.radius;

    let host_for_play = video_host.cloned();
    let cache_for_play = image_cache.cloned();
    let play_slot = slot_key.to_string();
    let play_fallback_url = external_url.clone();

    match thumb {
        ArtImage::Loading => Skeleton::new()
            .w_full()
            .max_w(rems(VIDEO_CARD_MAX_W_REM))
            .h(rems(VIDEO_CARD_H_REM))
            .rounded(radius)
            .into_any_element(),
        ArtImage::Ready(img) => {
            let mut styled = img.size_full().object_fit(ObjectFit::Cover);
            if let Some(cache) = image_cache {
                styled = styled.image_cache(cache);
            }
            let ext_id = ElementId::Name(format!("{slot_key}:ext").into());
            let ext_url_btn = external_url;
            div()
                .id(ElementId::Name(slot_key.to_string().into()))
                .relative()
                .w_full()
                .max_w(rems(VIDEO_CARD_MAX_W_REM))
                .h(rems(VIDEO_CARD_H_REM))
                .rounded(radius)
                .overflow_hidden()
                .border_1()
                .border_color(pill_border)
                .bg(surface_bg)
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    if let Some(host) = &host_for_play {
                        host.update(cx, |h, cx| {
                            h.play(
                                play_slot.clone(),
                                source.clone(),
                                cache_for_play.clone(),
                                cx,
                            );
                        });
                    } else {
                        cx.open_url(&play_fallback_url);
                    }
                })
                .child(styled)
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .p_3()
                                .rounded_full()
                                .bg(pill_bg)
                                .border_1()
                                .border_color(pill_border)
                                .child(Icon::new(IconName::Play).large().text_color(play_color)),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .bottom_2()
                        .right_2()
                        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(
                            Button::new(ext_id)
                                .xsmall()
                                .outline()
                                .icon(IconName::ExternalLink)
                                .label(external_label)
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    cx.open_url(&ext_url_btn);
                                }),
                        ),
                )
                .into_any_element()
        }
        ArtImage::Missing => {
            let play_id = ElementId::Name(format!("{slot_key}:play").into());
            let ext_id = ElementId::Name(format!("{slot_key}:ext-fb").into());
            let ext_url_btn = external_url;
            h_flex()
                .items_center()
                .gap_2()
                .when(video_host.is_some(), |r| {
                    r.child(
                        Button::new(play_id)
                            .small()
                            .primary()
                            .icon(IconName::Play)
                            .label(t("ui.trailer.play"))
                            .on_click(move |_, _, cx| {
                                if let Some(host) = &host_for_play {
                                    host.update(cx, |h, cx| {
                                        h.play(
                                            play_slot.clone(),
                                            source.clone(),
                                            cache_for_play.clone(),
                                            cx,
                                        );
                                    });
                                }
                            }),
                    )
                })
                .child(
                    Button::new(ext_id)
                        .small()
                        .outline()
                        .icon(IconName::ExternalLink)
                        .label(external_label)
                        .on_click(move |_, _, cx| cx.open_url(&ext_url_btn)),
                )
                .into_any_element()
        }
    }
}
