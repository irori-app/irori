//! Card and list-row renderers for the Stores -> Recomp storefront.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, linear_color_stop, linear_gradient, rems,
};
use irori_core::{GameId, Runner};
use irori_recomp_api::CatalogEntry;
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};

use crate::common::card;

use super::actions::build_card_menu;
use super::detail::{open_detail_dialog, truncate_ellipsis};
use super::query::{GroupState, StoreSnapshot};
use super::{
    CardStatus, DisplayGroup, compat_tag, format_stars, is_native_on_host,
    trigger_one_click_install,
};

fn monogram(name: &str) -> String {
    let mut chars = name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .map(|c| c.to_ascii_uppercase())
        .collect::<String>();
    if chars.is_empty() {
        chars.push('R');
    }
    chars
}

fn cover_box(
    entry: &CatalogEntry,
    width: gpui_kit::Rems,
    height: gpui_kit::Rems,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let (muted, muted_bg, radius) = {
        let theme = cx.theme();
        (theme.muted_foreground, theme.muted, theme.radius)
    };
    let art = entry
        .cover
        .as_deref()
        .or(entry.hero.as_deref())
        .or(entry.icon.as_deref())
        .and_then(|url| art_img(url, physical_width(width, window), false, cx));
    div()
        .w(width)
        .h(height)
        .flex_shrink_0()
        .rounded(radius)
        .overflow_hidden()
        .bg(muted_bg)
        .child(match art {
            Some(img) => img
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_lg()
                .font_semibold()
                .text_color(muted)
                .child(monogram(&entry.name))
                .into_any_element(),
        })
        .into_any_element()
}

fn action_button(state: GroupState<'_>, id_prefix: &str) -> AnyElement {
    let entry = state.active_entry;
    let btn_id = ElementId::Name(format!("{id_prefix}-act-{}", entry.id).into());
    match state.status {
        CardStatus::Installed => {
            let gid = GameId::new(Runner::Recomp, entry.id.clone());
            Button::new(btn_id)
                .primary()
                .small()
                .icon(IconName::Play)
                .label(t("manage.recomps.action.play"))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    irori_ui::hooks::play_game(gid.clone(), window, cx);
                })
                .into_any_element()
        }
        CardStatus::Busy => Button::new(btn_id)
            .outline()
            .small()
            .disabled(true)
            .label(t("manage.recomps.action.installing"))
            .into_any_element(),
        CardStatus::Available => {
            let e = entry.clone();
            Button::new(btn_id)
                .primary()
                .small()
                .icon(IconName::Download)
                .label(t("manage.recomps.action.install"))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    trigger_one_click_install(e.clone(), window, cx);
                })
                .into_any_element()
        }
    }
}

fn status_tag(entry: &CatalogEntry, state: GroupState<'_>) -> Tag {
    if state.status == CardStatus::Installed && state.pending_setup {
        return Tag::warning()
            .xsmall()
            .child(t("manage.recomps.badge.setup_needed"));
    }
    let needs_copy = entry.requirement_text().is_some()
        || !matches!(
            entry.file_mode(),
            irori_recomp_api::FileMode::None | irori_recomp_api::FileMode::Unknown
        );
    if needs_copy {
        Tag::secondary()
            .xsmall()
            .child(t("manage.recomps.badge.needs_copy"))
    } else {
        Tag::success()
            .xsmall()
            .child(t("manage.recomps.badge.standalone"))
    }
}

/// Spotlight card used in the Popular / Featured strip.
pub(crate) fn render_featured_card(
    group: &DisplayGroup,
    origin_label: Option<String>,
    snap: &StoreSnapshot,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let entry = &group.primary;
    let state = snap.resolve_group(group);
    let (muted, primary) = {
        let theme = cx.theme();
        (theme.muted_foreground, theme.primary)
    };
    let stars = entry.stars.filter(|&s| s > 0).map(format_stars);
    let alt_count = group.alternatives.len();
    let blurb = entry
        .best_blurb()
        .map(|s| SharedString::from(truncate_ellipsis(s, 88).0));
    let detail_group = group.clone();
    let detail_origin = origin_label.clone();
    let menu_group = group.clone();
    let menu_origin = origin_label.clone();
    let menu_entry = state.active_entry.clone();
    let menu_status = state.status;
    let menu_pending = state.pending_setup;

    card(cx)
        .id(ElementId::Name(format!("recomp-feat-{}", entry.id).into()))
        .p_3()
        .gap_3()
        .cursor_pointer()
        .hover(move |s| s.border_color(primary))
        .on_click(move |_, window, cx| {
            open_detail_dialog(detail_group.clone(), detail_origin.clone(), window, cx);
        })
        .child(
            h_flex()
                .gap_3()
                .items_start()
                .child(cover_box(entry, rems(4.5), rems(6.), window, cx))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1p5()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .truncate()
                                .child(SharedString::from(group.title.clone())),
                        )
                        .child(
                            h_flex()
                                .flex_wrap()
                                .gap_1()
                                .when_some(origin_label, |row, orig| {
                                    row.child(Tag::secondary().xsmall().child(orig))
                                })
                                .when_some(compat_tag(entry), |row, tag| row.child(tag))
                                .when(alt_count > 0, |row| {
                                    row.child(Tag::secondary().xsmall().child(t_args(
                                        "manage.recomps.badge.more_versions",
                                        &[("count", &alt_count.to_string())],
                                    )))
                                }),
                        )
                        .when_some(blurb, |col, text| {
                            col.child(
                                div()
                                    .w_full()
                                    .overflow_hidden()
                                    .text_xs()
                                    .text_color(muted)
                                    .line_clamp(2)
                                    .child(text),
                            )
                        }),
                ),
        )
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(status_tag(entry, state))
                .when_some(stars, |row, s| {
                    row.child(div().text_xs().text_color(muted).child(s))
                })
                .child(div().flex_1())
                .child(action_button(state, "feat")),
        )
        .context_menu(move |menu, _, cx| {
            build_card_menu(
                menu,
                menu_group.clone(),
                menu_origin.clone(),
                menu_entry.clone(),
                menu_status,
                menu_pending,
                cx,
            )
        })
        .into_any_element()
}

fn cover_overlay_button(state: GroupState<'_>) -> AnyElement {
    let entry = state.active_entry;
    let btn_id = ElementId::Name(format!("poster-act-{}", entry.id).into());
    match state.status {
        CardStatus::Installed => {
            let gid = GameId::new(Runner::Recomp, entry.id.clone());
            let label = if state.pending_setup {
                t("manage.recomps.action.set_up_files")
            } else {
                t("manage.recomps.action.play")
            };
            Button::new(btn_id)
                .primary()
                .w_full()
                .px_4()
                .rounded_full()
                .shadow_md()
                .icon(IconName::Play)
                .label(label)
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    irori_ui::hooks::play_game(gid.clone(), window, cx);
                })
                .into_any_element()
        }
        CardStatus::Busy => Button::new(btn_id)
            .outline()
            .w_full()
            .px_4()
            .rounded_full()
            .shadow_md()
            .disabled(true)
            .loading(true)
            .label(t("manage.recomps.action.installing"))
            .into_any_element(),
        CardStatus::Available => {
            let e = entry.clone();
            Button::new(btn_id)
                .primary()
                .w_full()
                .px_4()
                .rounded_full()
                .shadow_md()
                .icon(IconName::Download)
                .label(t("manage.recomps.action.install"))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    trigger_one_click_install(e.clone(), window, cx);
                })
                .into_any_element()
        }
    }
}

fn poster_meta_line(entry: &CatalogEntry) -> Option<SharedString> {
    let mut parts: Vec<String> = Vec::new();
    if cfg!(target_os = "linux") {
        if is_native_on_host(entry) {
            parts.push(t("manage.recomps.badge.linux_native").to_string());
        } else if entry.supports_system("windows") {
            parts.push(t("manage.recomps.badge.windows_proton").to_string());
        }
    } else if cfg!(target_os = "macos") {
        if is_native_on_host(entry) {
            parts.push(t("manage.recomps.badge.macos_native").to_string());
        } else if entry.supports_system("windows") {
            parts.push(t("manage.recomps.badge.windows_wine").to_string());
        }
    }
    if let Some(stars) = entry.stars.filter(|&s| s > 0) {
        parts.push(format_stars(stars));
    }
    (!parts.is_empty()).then(|| SharedString::from(parts.join(" · ")))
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
    let (bg, fg, muted, muted_bg, border, primary, success, warning, radius_lg) = {
        let theme = cx.theme();
        (
            theme.background,
            theme.foreground,
            theme.muted_foreground,
            theme.muted,
            theme.border,
            theme.primary,
            theme.success,
            theme.warning,
            theme.radius_lg,
        )
    };
    let scrim = bg.opacity(0.84);
    let actions_scrim = linear_gradient(
        180.,
        linear_color_stop(bg.opacity(0.), 0.),
        linear_color_stop(bg.opacity(0.78), 1.),
    );
    let art = entry
        .cover
        .as_deref()
        .or(entry.hero.as_deref())
        .or(entry.icon.as_deref())
        .and_then(|url| art_img(url, physical_width(rems(14.), window), false, cx));
    let alt_count = group.alternatives.len();
    let pending_setup = state.status == CardStatus::Installed && state.pending_setup;
    let show_overlay = is_hovered || state.status == CardStatus::Busy;
    let meta = if pending_setup {
        Some(t("manage.recomps.badge.setup_needed"))
    } else {
        poster_meta_line(entry)
    };
    let detail_group = group.clone();
    let detail_origin = origin_label.clone();
    let menu_group = group.clone();
    let menu_origin = origin_label.clone();
    let menu_entry = state.active_entry.clone();
    let menu_status = state.status;
    let menu_pending = state.pending_setup;

    let card_selector = format!("recomp-card-{}", entry.id);
    v_flex()
        .id(ElementId::Name(card_selector.clone().into()))
        .debug_selector(move || card_selector.clone())
        .w_full()
        .gap_1p5()
        .cursor_pointer()
        .on_hover(on_hover)
        .on_click(move |_, window, cx| {
            open_detail_dialog(detail_group.clone(), detail_origin.clone(), window, cx);
        })
        .child(
            div()
                .relative()
                .w_full()
                .aspect_ratio(2. / 3.)
                .rounded(radius_lg)
                .overflow_hidden()
                .bg(muted_bg)
                .border_1()
                .border_color(if is_hovered {
                    primary.opacity(0.85)
                } else {
                    border
                })
                .child(match art {
                    Some(img) => img
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .into_any_element(),
                    None => div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_2xl()
                        .font_semibold()
                        .text_color(muted)
                        .child(monogram(&entry.name))
                        .into_any_element(),
                })
                .when_some(origin_label, |cover, orig| {
                    cover.child(
                        div()
                            .absolute()
                            .top_2()
                            .left_2()
                            .max_w(gpui_kit::relative(0.68))
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(scrim)
                            .text_xs()
                            .font_medium()
                            .text_color(fg)
                            .truncate()
                            .child(orig),
                    )
                })
                .child(
                    h_flex()
                        .absolute()
                        .top_2()
                        .right_2()
                        .gap_1()
                        .when(state.status == CardStatus::Installed, |row| {
                            let badge_icon = if pending_setup {
                                Icon::new(IconName::TriangleAlert)
                                    .xsmall()
                                    .text_color(warning)
                            } else {
                                Icon::new(IconName::Check).xsmall().text_color(success)
                            };
                            row.child(div().p_1().rounded_full().bg(scrim).child(badge_icon))
                        })
                        .when(alt_count > 0, |row| {
                            row.child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(scrim)
                                    .text_xs()
                                    .font_medium()
                                    .text_color(fg)
                                    .child(format!("+{alt_count}")),
                            )
                        }),
                )
                .when(!show_overlay, |cover| {
                    cover.when_some(meta, |cover, text| {
                        cover.child(
                            h_flex().absolute().bottom_2().left_2().right_2().child(
                                div()
                                    .max_w_full()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(scrim)
                                    .text_xs()
                                    .font_medium()
                                    .text_color(if pending_setup { warning } else { fg })
                                    .truncate()
                                    .child(text),
                            ),
                        )
                    })
                })
                .when(show_overlay, |cover| {
                    cover.child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .h(rems(4.5))
                            .rounded_b(radius_lg)
                            .bg(actions_scrim)
                            .flex()
                            .items_end()
                            .justify_center()
                            .p_2p5()
                            .child(
                                div()
                                    .w_full()
                                    .max_w(rems(10.5))
                                    .child(cover_overlay_button(state)),
                            ),
                    )
                }),
        )
        .child(
            div()
                .text_sm()
                .font_semibold()
                .truncate()
                .child(SharedString::from(group.title.clone())),
        )
        .context_menu(move |menu, _, cx| {
            build_card_menu(
                menu,
                menu_group.clone(),
                menu_origin.clone(),
                menu_entry.clone(),
                menu_status,
                menu_pending,
                cx,
            )
        })
        .into_any_element()
}

/// Wide banner card used in the secondary Wide view.
pub(crate) fn render_wide_card(
    group: &DisplayGroup,
    origin_label: Option<String>,
    snap: &StoreSnapshot,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let entry = &group.primary;
    let state = snap.resolve_group(group);
    let (muted, muted_bg, primary, radius) = {
        let theme = cx.theme();
        (
            theme.muted_foreground,
            theme.muted,
            theme.primary,
            theme.radius,
        )
    };
    let banner_w = rems(18.);
    let art = entry
        .hero
        .as_deref()
        .or(entry.cover.as_deref())
        .or(entry.icon.as_deref())
        .and_then(|url| art_img(url, physical_width(banner_w, window), false, cx));
    let stars = entry.stars.filter(|&s| s > 0).map(format_stars);
    let alt_count = group.alternatives.len();
    let blurb = entry
        .best_blurb()
        .map(|s| SharedString::from(truncate_ellipsis(s, 88).0));
    let detail_group = group.clone();
    let detail_origin = origin_label.clone();
    let menu_group = group.clone();
    let menu_origin = origin_label.clone();
    let menu_entry = state.active_entry.clone();
    let menu_status = state.status;
    let menu_pending = state.pending_setup;

    let card_selector = format!("recomp-card-{}", entry.id);
    card(cx)
        .id(ElementId::Name(card_selector.clone().into()))
        .debug_selector(move || card_selector.clone())
        .p_3p5()
        .gap_2p5()
        .cursor_pointer()
        .hover(move |s| s.border_color(primary))
        .on_click(move |_, window, cx| {
            open_detail_dialog(detail_group.clone(), detail_origin.clone(), window, cx);
        })
        .child(
            div()
                .w_full()
                .h(rems(8.5))
                .rounded(radius)
                .overflow_hidden()
                .bg(muted_bg)
                .child(match art {
                    Some(img) => img
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .into_any_element(),
                    None => div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_2xl()
                        .font_semibold()
                        .text_color(muted)
                        .child(monogram(&entry.name))
                        .into_any_element(),
                }),
        )
        .child(
            div()
                .text_base()
                .font_semibold()
                .truncate()
                .child(SharedString::from(group.title.clone())),
        )
        .child(
            h_flex()
                .flex_wrap()
                .gap_1()
                .when_some(origin_label, |row, orig| {
                    row.child(Tag::secondary().xsmall().child(orig))
                })
                .when_some(compat_tag(entry), |row, tag| row.child(tag))
                .when(alt_count > 0, |row| {
                    row.child(Tag::secondary().xsmall().child(t_args(
                        "manage.recomps.badge.more_versions",
                        &[("count", &alt_count.to_string())],
                    )))
                }),
        )
        .child(
            div()
                .flex_1()
                .w_full()
                .overflow_hidden()
                .text_xs()
                .text_color(muted)
                .line_clamp(2)
                .when_some(blurb, |el, text| el.child(text)),
        )
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(status_tag(entry, state))
                .when_some(stars, |row, s| {
                    row.child(div().text_xs().text_color(muted).child(s))
                })
                .child(div().flex_1())
                .child(action_button(state, "grid")),
        )
        .context_menu(move |menu, _, cx| {
            build_card_menu(
                menu,
                menu_group.clone(),
                menu_origin.clone(),
                menu_entry.clone(),
                menu_status,
                menu_pending,
                cx,
            )
        })
        .into_any_element()
}

/// Compact horizontal row used in List mode.
pub(crate) fn render_list_row(
    group: &DisplayGroup,
    origin_label: Option<String>,
    snap: &StoreSnapshot,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let entry = &group.primary;
    let state = snap.resolve_group(group);
    let (muted, border, card_bg, primary, radius) = {
        let theme = cx.theme();
        (
            theme.muted_foreground,
            theme.border,
            theme.group_box,
            theme.primary,
            theme.radius,
        )
    };
    let stars = entry.stars.filter(|&s| s > 0).map(format_stars);
    let alt_count = group.alternatives.len();
    let blurb = entry
        .best_blurb()
        .map(|s| SharedString::from(truncate_ellipsis(s, 88).0));
    let detail_group = group.clone();
    let detail_origin = origin_label.clone();
    let menu_group = group.clone();
    let menu_origin = origin_label.clone();
    let menu_entry = state.active_entry.clone();
    let menu_status = state.status;
    let menu_pending = state.pending_setup;

    h_flex()
        .id(ElementId::Name(format!("recomp-row-{}", entry.id).into()))
        .w_full()
        .px_3()
        .py_2p5()
        .gap_3()
        .items_center()
        .rounded(radius)
        .border_1()
        .border_color(border)
        .bg(card_bg)
        .cursor_pointer()
        .hover(move |s| s.border_color(primary))
        .on_click(move |_, window, cx| {
            open_detail_dialog(detail_group.clone(), detail_origin.clone(), window, cx);
        })
        .child(cover_box(entry, rems(3.), rems(4.), window, cx))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    h_flex()
                        .items_center()
                        .flex_wrap()
                        .gap_1p5()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .truncate()
                                .child(SharedString::from(group.title.clone())),
                        )
                        .when_some(origin_label, |row, orig| {
                            row.child(Tag::secondary().xsmall().child(orig))
                        })
                        .when_some(compat_tag(entry), |row, tag| row.child(tag))
                        .child(status_tag(entry, state))
                        .when(alt_count > 0, |row| {
                            row.child(Tag::secondary().xsmall().child(t_args(
                                "manage.recomps.badge.more_versions",
                                &[("count", &alt_count.to_string())],
                            )))
                        }),
                )
                .when_some(blurb, |col, text| {
                    col.child(div().text_xs().text_color(muted).truncate().child(text))
                }),
        )
        .when_some(stars, |row, s| {
            row.child(div().text_xs().text_color(muted).child(s))
        })
        .child(action_button(state, "list"))
        .context_menu(move |menu, _, cx| {
            build_card_menu(
                menu,
                menu_group.clone(),
                menu_origin.clone(),
                menu_entry.clone(),
                menu_status,
                menu_pending,
                cx,
            )
        })
        .into_any_element()
}
