//! Card and list-row renderers for the `Stores -> Recomp` storefront.

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu};
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Background, ClickEvent, Context, Div, ElementId, Hsla,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Pixels, Rems, Rgba,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div,
    linear_color_stop, linear_gradient, px, rems, rgb, rgba,
};
use irori_ui::components::{SystemLogo, art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::recomp::CatalogEntry;
use irori_ui::store_ports::recomp::DetectedCopy;
use irori_ui::theme::UiColors;

use crate::common::{muted_xs, row_between, title_sm, wrapped_tooltip};

use super::actions::{
    CardMenuSpec, build_card_menu, neutral_pill, recomp_cta_button, runtime_dot_label,
    toggle_recomp_favorite,
};
use super::detail::open_detail_dialog;
use super::query::{
    GroupState, StoreSnapshot, is_square_badge_logo, origin_logo_id, origin_logo_suffix,
    original_game_subtitle, short_origin_label,
};
use super::{CardStatus, DisplayGroup, compat_tag, format_stars};

pub(super) fn monogram(name: &str) -> String {
    let mut chars: String = name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if chars.is_empty() {
        chars.push('R');
    }
    chars
}

pub(super) fn v_scrim(from: Rgba, to: Rgba) -> Background {
    linear_gradient(180., linear_color_stop(from, 0.), linear_color_stop(to, 1.))
}

pub(super) fn detail_click_handler(
    group: &DisplayGroup,
    origin_label: &Option<String>,
    copy: Option<&DetectedCopy>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let (g, orig, copy) = (group.clone(), origin_label.clone(), copy.cloned());
    move |_, window, cx| open_detail_dialog(g.clone(), orig.clone(), copy.clone(), window, cx)
}

/// Rounded corner radius shared by Recomp 2:3 catalog covers and the floating
/// hero carousel cover (`>= 12px` so corners remain visibly rounded across themes).
pub(super) fn cover_corner_radius(cx: &App) -> Pixels {
    cx.theme().radius_lg.max(px(12.))
}

pub(super) fn render_art_or_monogram(
    art_url: Option<&str>,
    name: &str,
    target_w: Rems,
    max_px: u32,
    radius: Pixels,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let large_monogram = target_w.0 >= 5.0;
    match art_url
        .and_then(|url| art_img(url, physical_width(target_w, window).min(max_px), false, cx))
    {
        // GPUI clips `overflow_hidden()` to a rectangle, so images carry corners directly.
        Some(img) => img
            .size_full()
            .rounded(radius)
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .font_semibold()
            .text_color(muted)
            .when(large_monogram, |d| d.text_2xl())
            .when(!large_monogram, |d| d.text_lg())
            .child(monogram(name))
            .into_any_element(),
    }
}

pub(super) fn cover_box(
    entry: &CatalogEntry,
    width: Rems,
    height: Rems,
    radius: Pixels,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let url = entry
        .cover
        .as_deref()
        .or(entry.hero.as_deref())
        .or(entry.icon.as_deref());
    div()
        .w(width)
        .h(height)
        .flex_shrink_0()
        .rounded(radius)
        .overflow_hidden()
        .bg(c.muted_bg)
        .border_1()
        .border_color(c.hairline)
        .child(render_art_or_monogram(
            url,
            &entry.name,
            width,
            480,
            radius,
            window,
            cx,
        ))
        .into_any_element()
}

/// Render a bundled console SVG scaled proportionally from its `viewBox`.
pub(super) fn render_origin_logo(
    origin_id: &str,
    wordmark_h: f32,
    emblem_h: f32,
    max_w: f32,
    on_dark_surface: bool,
    badge_radius: f32,
) -> Option<AnyElement> {
    let lid = origin_logo_id(origin_id);
    let aspect = SystemLogo::aspect_ratio(&lid)?;
    let is_compact = aspect <= 1.5;
    let h = if is_compact { emblem_h } else { wordmark_h };
    let w = (h * aspect).clamp(h, max_w);
    let mut logo = SystemLogo::of(&lid, rems(w), rems(h))?;
    logo.on_dark_surface = on_dark_surface;
    if is_square_badge_logo(&lid) {
        logo.radius = Some(rems(badge_radius));
    }
    Some(logo.into_any_element())
}

fn origin_fallback_icon(origin_id: &str) -> Option<IconName> {
    match origin_id.trim().to_ascii_lowercase().as_str() {
        "pc" => Some(IconName::Monitor),
        "mobile" => Some(IconName::Smartphone),
        _ => None,
    }
}

/// Console vector logo pill (or icon + short text fallback for `PC` / `Mobile`)
/// with a full-name tooltip. When `overlay` is true, renders in dark-glass style
/// suitable for cover artwork in both light and dark themes.
pub(super) fn origin_logo_pill(
    id: ElementId,
    origin_id: Option<&str>,
    origin_label: Option<&str>,
    overlay: bool,
    debug_sel: Option<String>,
    cx: &App,
) -> Option<AnyElement> {
    let short = short_origin_label(origin_id, origin_label)?;
    let tip: SharedString = origin_label
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| short.clone())
        .into();
    let raw_origin = origin_id.map(str::trim).filter(|s| !s.is_empty());
    let lid = raw_origin.map(origin_logo_id);
    let suffix = raw_origin.and_then(origin_logo_suffix);
    let is_square = lid.as_deref().is_some_and(is_square_badge_logo) && suffix.is_none();

    if let Some(orig) = raw_origin
        && is_square
        && let Some(logo) = render_origin_logo(
            orig,
            if overlay { 1.46 } else { 1.30 },
            if overlay { 1.46 } else { 1.30 },
            1.5,
            overlay,
            if overlay { 0.30 } else { 0.26 },
        )
    {
        let border_c: Hsla = if overlay {
            rgba(0xffffff38).into()
        } else {
            UiColors::of(cx).hairline
        };
        return Some(
            div()
                .id(id)
                .when_some(debug_sel, |d, sel| d.debug_selector(move || sel.clone()))
                .flex_shrink_0()
                .rounded(rems(if overlay { 0.30 } else { 0.26 }))
                .border_1()
                .border_color(border_c)
                .tooltip(move |w, cx| wrapped_tooltip(tip.clone(), w, cx))
                .child(logo)
                .into_any_element(),
        );
    }

    let c = UiColors::of(cx);
    let (bg, border_c, fg) = if overlay {
        (
            Hsla::from(rgba(0x0c0e12cc)),
            Hsla::from(rgba(0xffffff28)),
            Hsla::from(rgb(0xf1f3f5)),
        )
    } else {
        (c.secondary, c.hairline, c.fg)
    };
    let pill = h_flex()
        .id(id)
        .when_some(debug_sel, |d, sel| d.debug_selector(move || sel.clone()))
        .h(rems(if overlay { 1.50 } else { 1.40 }))
        .px_2()
        .gap_1()
        .items_center()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border_c)
        .text_xs()
        .font_semibold()
        .text_color(fg)
        .flex_shrink_0()
        .tooltip(move |w, cx| wrapped_tooltip(tip.clone(), w, cx));

    if let Some(orig) = raw_origin
        && let Some(logo) = render_origin_logo(
            orig,
            if overlay { 0.98 } else { 0.88 },
            if overlay { 1.12 } else { 1.02 },
            if overlay { 4.6 } else { 4.0 },
            overlay,
            0.24,
        )
    {
        return Some(
            pill.child(logo)
                .when_some(suffix, |row, tag| row.child(tag))
                .into_any_element(),
        );
    }

    let fallback_ic = raw_origin.and_then(origin_fallback_icon);
    Some(
        pill.when_some(fallback_ic, |row, ic| {
            row.child(Icon::new(ic).size(rems(0.72)).text_color(fg))
        })
        .child(short)
        .into_any_element(),
    )
}

/// Dark-glass pill overlaid on cover/hero artwork.
pub(super) fn dark_overlay_pill(label: impl Into<SharedString>) -> Div {
    div()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(rgba(0x0c0e12cc))
        .border_1()
        .border_color(rgba(0xffffff28))
        .text_xs()
        .font_semibold()
        .text_color(rgb(0xf1f3f5))
        .child(label.into())
}

/// Tinted dark-glass pill with optional icon (used for Installed / Setup needed / Detected copy).
pub(super) fn tinted_overlay_pill(
    bg: Rgba,
    border: Hsla,
    fg: Rgba,
    icon: Option<IconName>,
    label: impl Into<SharedString>,
) -> Div {
    h_flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_xs()
        .font_semibold()
        .text_color(fg)
        .when_some(icon, |r, ic| {
            r.child(Icon::new(ic).size(rems(0.7)).text_color(fg))
        })
        .child(label.into())
}

/// Copy-detected dark-glass pill with path tooltip shared by poster and hero cards.
pub(super) fn overlay_copy_pill(
    id_prefix: &'static str,
    entry_id: &str,
    copy: &DetectedCopy,
    success: Hsla,
) -> AnyElement {
    let source = copy.source_badge();
    let tip = t_args(
        "manage.recomps.badge.copy_detected_path",
        &[
            ("source", &source),
            ("path", &copy.path.display().to_string()),
        ],
    );
    tinted_overlay_pill(
        rgba(0x0f3a25e6),
        success.opacity(0.58),
        rgb(0x86efac),
        Some(IconName::Check),
        source,
    )
    .id(ElementId::Name(format!("{id_prefix}-{entry_id}").into()))
    .tooltip(move |w, cx| wrapped_tooltip(tip.clone(), w, cx))
    .into_any_element()
}

/// Floating circular star favorite toggle overlaid on poster and hero cards.
pub(super) fn overlay_fav_button(
    id_prefix: &'static str,
    entry_id: &str,
    is_favorite: bool,
    size_rem: f32,
    warning: Hsla,
) -> AnyElement {
    let (fav_id, sel_id) = (entry_id.to_owned(), entry_id.to_owned());
    let fav_tip = if is_favorite {
        t("manage.recomps.action.unfavorite")
    } else {
        t("manage.recomps.action.favorite")
    };
    let (icon, bg, border_c, fg) = if is_favorite {
        (
            IconName::StarFill,
            rgba(0x44310aeb),
            warning.opacity(0.70),
            rgb(0xf5c451),
        )
    } else {
        (
            IconName::Star,
            rgba(0x0c0e12cc),
            rgba(0xffffff2e).into(),
            rgb(0xe2e8f0),
        )
    };
    div()
        .id(ElementId::Name(format!("{id_prefix}-{entry_id}").into()))
        .debug_selector(move || format!("recomp-fav-{sel_id}"))
        .w(rems(size_rem))
        .h(rems(size_rem))
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border_c)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .tooltip(move |w, cx| wrapped_tooltip(fav_tip.clone(), w, cx))
        .child(Icon::new(icon).size(rems(0.75)).text_color(fg))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            toggle_recomp_favorite(fav_id.clone(), cx);
        })
        .into_any_element()
}

fn meta_dot_label(dot_color: Hsla, text_color: Hsla, label: SharedString) -> AnyElement {
    h_flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_1()
        .child(
            div()
                .w(rems(0.4))
                .h(rems(0.4))
                .flex_shrink_0()
                .rounded_full()
                .bg(dot_color),
        )
        .child(
            div()
                .text_xs()
                .text_color(text_color)
                .truncate()
                .child(label),
        )
        .into_any_element()
}

pub(super) fn card_tags_row(
    entry: &CatalogEntry,
    origin_label: Option<String>,
    alt_count: usize,
    cx: &App,
) -> AnyElement {
    let origin_badge = origin_logo_pill(
        ElementId::Name(format!("card-orig-{}", entry.id).into()),
        entry.origin.as_deref(),
        origin_label.as_deref(),
        false,
        None,
        cx,
    );
    h_flex()
        .flex_wrap()
        .items_center()
        .gap_1()
        .when_some(origin_badge, |row, badge| row.child(badge))
        .when_some(compat_tag(entry, cx), |row, tag| row.child(tag))
        .when(alt_count > 0, |row| {
            row.child(neutral_pill(
                t_args(
                    "manage.recomps.badge.more_versions",
                    &[("count", &alt_count.to_string())],
                ),
                cx,
            ))
        })
        .into_any_element()
}

pub(super) fn card_context_menu(
    group: &DisplayGroup,
    origin_label: &Option<String>,
    state: GroupState<'_>,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    let (group, origin_label, active_entry, detected_copy) = (
        group.clone(),
        origin_label.clone(),
        state.active_entry.clone(),
        state.detected_copy.cloned(),
    );
    let (status, pending_setup, is_favorite) =
        (state.status, state.pending_setup, state.is_favorite);
    move |menu, _, cx| {
        build_card_menu(
            menu,
            CardMenuSpec {
                group: group.clone(),
                origin_label: origin_label.clone(),
                active_entry: active_entry.clone(),
                status,
                pending_setup,
                detected_copy: detected_copy.clone(),
                is_favorite,
            },
            cx,
        )
    }
}

/// Compact weekly trending rank pill overlaid on poster covers (`#1`..`#50`).
fn trending_rank_pill(rank: u32, warning: Hsla) -> Div {
    let label = format!("#{rank}");
    if rank <= 3 {
        tinted_overlay_pill(
            rgba(0x7c4a08ee),
            warning.opacity(0.72),
            rgb(0xfef3c7),
            None,
            label,
        )
    } else {
        dark_overlay_pill(label)
    }
}

/// Compact week-over-week trending movement pill (`▲ 1`, `▼ 2`, `=`, or `New`).
fn trending_delta_pill(entry: &CatalogEntry, success: Hsla, danger: Hsla) -> Option<AnyElement> {
    if entry.trending_is_new {
        return Some(
            tinted_overlay_pill(
                rgba(0x0f3a25e6),
                success.opacity(0.58),
                rgb(0x86efac),
                None,
                t("manage.recomps.badge.trending_new"),
            )
            .into_any_element(),
        );
    }
    let delta = entry.trending_delta?;
    if delta > 0 {
        Some(
            tinted_overlay_pill(
                rgba(0x0f3a25e6),
                success.opacity(0.58),
                rgb(0x86efac),
                None,
                format!("▲ {delta}"),
            )
            .into_any_element(),
        )
    } else if delta < 0 {
        Some(
            tinted_overlay_pill(
                rgba(0x45121ae6),
                danger.opacity(0.55),
                rgb(0xfca5a5),
                None,
                format!("▼ {}", delta.unsigned_abs()),
            )
            .into_any_element(),
        )
    } else {
        Some(dark_overlay_pill("=").into_any_element())
    }
}

fn poster_bottom_pill(
    entry: &CatalogEntry,
    state: GroupState<'_>,
    pending_setup: bool,
    show_overlay: bool,
    c: &UiColors,
) -> Option<AnyElement> {
    if show_overlay {
        return None;
    }
    if entry.soon {
        return Some(
            tinted_overlay_pill(
                rgba(0x42300ce6),
                c.warning.opacity(0.55),
                rgb(0xfde68a),
                None,
                t("manage.recomps.badge.coming_soon"),
            )
            .into_any_element(),
        );
    }
    if state.status == CardStatus::Installed {
        let (bg, border_c, fg, icon, label) = if pending_setup {
            (
                rgba(0x42300ce6),
                c.warning.opacity(0.55),
                rgb(0xfde68a),
                IconName::TriangleAlert,
                t("manage.recomps.badge.setup_needed"),
            )
        } else {
            (
                rgba(0x0f3a25e6),
                c.success.opacity(0.58),
                rgb(0x86efac),
                IconName::Check,
                t("manage.recomps.badge.installed"),
            )
        };
        return Some(tinted_overlay_pill(bg, border_c, fg, Some(icon), label).into_any_element());
    }
    state
        .detected_copy
        .map(|copy| overlay_copy_pill("copy-ok", &entry.id, copy, c.success))
}

/// Library-style 2:3 vertical cover poster tile (default catalog view).
pub(crate) fn render_poster_card(
    group: &DisplayGroup,
    origin_label: Option<String>,
    snap: &StoreSnapshot,
    is_hovered: bool,
    on_hover: impl Fn(&bool, &mut Window, &mut App) + 'static,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let entry = &group.primary;
    let state = snap.resolve_group(group);
    let c = UiColors::of(cx);
    let cover_radius = cover_corner_radius(cx);
    let art_url = entry
        .cover
        .as_deref()
        .or(entry.hero.as_deref())
        .or(entry.icon.as_deref());
    let origin_badge = origin_logo_pill(
        ElementId::Name(format!("poster-orig-{}", entry.id).into()),
        entry.origin.as_deref(),
        origin_label.as_deref(),
        true,
        Some(format!("recomp-origin-badge-{}", entry.id)),
        cx,
    );
    let game_sub = original_game_subtitle(&group.title, entry).map(str::to_owned);
    let alt_count = group.alternatives.len();
    let pending_setup = state.status == CardStatus::Installed && state.pending_setup;
    let show_overlay = is_hovered || state.status == CardStatus::Busy;
    let show_fav = state.is_favorite || is_hovered;
    let trending_rank = entry.trending_rank.filter(|&r| r > 0);
    let trending_delta = (!show_overlay)
        .then(|| trending_rank.and_then(|_| trending_delta_pill(entry, c.success, c.danger)))
        .flatten();
    let stars = entry.stars.filter(|&s| s > 0).map(format_stars);
    let on_click = detail_click_handler(group, &origin_label, state.detected_copy);
    let menu_fn = card_context_menu(group, &origin_label, state);
    let card_selector = format!("recomp-card-{}", entry.id);

    let meta_left = if entry.soon {
        meta_dot_label(c.warning, c.warning, t("manage.recomps.badge.coming_soon"))
    } else if pending_setup {
        meta_dot_label(c.warning, c.warning, t("manage.recomps.badge.setup_needed"))
    } else if let Some((native, label)) = runtime_dot_label(entry) {
        meta_dot_label(if native { c.success } else { c.warning }, c.muted, label)
    } else {
        div().flex_1().into_any_element()
    };

    let bottom_pill = poster_bottom_pill(entry, state, pending_setup, show_overlay, &c);

    v_flex()
        .id(ElementId::Name(card_selector.clone().into()))
        .debug_selector(move || card_selector.clone())
        .w_full()
        .gap_1p5()
        .cursor_pointer()
        .on_hover(on_hover)
        .on_click(on_click)
        .child(
            div()
                .relative()
                .w_full()
                .aspect_ratio(2. / 3.)
                .rounded(cover_radius)
                .overflow_hidden()
                .bg(c.muted_bg)
                .border_1()
                .border_color(if is_hovered {
                    c.primary.opacity(0.65)
                } else {
                    c.hairline
                })
                .child(render_art_or_monogram(
                    art_url,
                    &entry.name,
                    rems(13.),
                    480,
                    cover_radius,
                    window,
                    cx,
                ))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(rems(3.))
                        .rounded_t(cover_radius)
                        .bg(v_scrim(rgba(0x0a0c10a8), rgba(0x0a0c1000))),
                )
                .when(trending_rank.is_some() || origin_badge.is_some(), |cover| {
                    cover.child(
                        h_flex()
                            .absolute()
                            .top_2()
                            .left_2()
                            .max_w(gpui_kit::relative(0.68))
                            .items_center()
                            .gap_1()
                            .when_some(trending_rank, |row, rank| {
                                row.child(trending_rank_pill(rank, c.warning).flex_shrink_0())
                            })
                            .when_some(origin_badge, |row, badge| row.child(badge)),
                    )
                })
                .child(
                    h_flex()
                        .absolute()
                        .top_2()
                        .right_2()
                        .items_center()
                        .gap_1()
                        .when(alt_count > 0, |row| {
                            row.child(dark_overlay_pill(format!("+{alt_count}")).px_1p5())
                        })
                        .children(show_fav.then(|| {
                            overlay_fav_button(
                                "poster-fav",
                                &entry.id,
                                state.is_favorite,
                                1.5,
                                c.warning,
                            )
                        })),
                )
                .when_some(bottom_pill, |cover, pill| {
                    cover.child(div().absolute().left_2().bottom_2().child(pill))
                })
                .when_some(trending_delta, |cover, pill| {
                    cover.child(div().absolute().right_2().bottom_2().child(pill))
                })
                .when(show_overlay, |cover| {
                    cover.child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .h(rems(4.5))
                            .rounded_b(cover_radius)
                            .bg(v_scrim(rgba(0x0a0c1000), rgba(0x0a0c10e8)))
                            .flex()
                            .items_end()
                            .justify_center()
                            .p_2p5()
                            .child(
                                div()
                                    .w_full()
                                    .child(recomp_cta_button(state, "poster", true, true, true)),
                            ),
                    )
                }),
        )
        .child(
            v_flex()
                .w_full()
                .gap_0p5()
                .child(title_sm(group.title.clone()).w_full())
                .child(
                    div()
                        .w_full()
                        .h(rems(1.05))
                        .text_xs()
                        .text_color(c.muted)
                        .truncate()
                        .when_some(game_sub, |el, sub| el.child(sub)),
                )
                .child(
                    row_between()
                        .gap_1p5()
                        .child(meta_left)
                        .when_some(stars, |row, s| row.child(muted_xs(s, cx).flex_shrink_0())),
                ),
        )
        .context_menu(menu_fn)
        .into_any_element()
}
