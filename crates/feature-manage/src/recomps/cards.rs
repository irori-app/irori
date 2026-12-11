//! Card and list-row renderers for the Stores -> Recomp storefront.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, linear_color_stop, linear_gradient, rems,
};
use irori_core::{GameId, Runner};
use irori_recomp_api::CatalogEntry;
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, hairline_strong};

use crate::common::{card, wrapped_tooltip};

use super::actions::{
    action_button, build_card_menu, neutral_pill, runtime_dot_label, status_indicator,
};
use super::detail::{open_detail_dialog, truncate_ellipsis};
use super::query::{GroupState, StoreSnapshot};
use super::{CardStatus, DisplayGroup, compat_tag, format_stars, trigger_one_click_install};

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

fn render_art_or_monogram(
    art_url: Option<&str>,
    name: &str,
    target_w: gpui_kit::Rems,
    large_monogram: bool,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    match art_url.and_then(|url| art_img(url, physical_width(target_w, window).min(480), false, cx))
    {
        Some(img) => img
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => {
            let el = div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .font_semibold()
                .text_color(muted)
                .child(monogram(name));
            if large_monogram {
                el.text_2xl().into_any_element()
            } else {
                el.text_lg().into_any_element()
            }
        }
    }
}

fn cover_box(
    entry: &CatalogEntry,
    width: gpui_kit::Rems,
    height: gpui_kit::Rems,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let (muted_bg, radius) = {
        let theme = cx.theme();
        (theme.muted, theme.radius)
    };
    let hairline = hairline_color(cx);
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
        .bg(muted_bg)
        .border_1()
        .border_color(hairline)
        .child(render_art_or_monogram(
            url,
            &entry.name,
            width,
            false,
            window,
            cx,
        ))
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

fn card_tags_row(
    entry: &CatalogEntry,
    origin_label: Option<String>,
    alt_count: usize,
    cx: &App,
) -> AnyElement {
    h_flex()
        .flex_wrap()
        .items_center()
        .gap_1()
        .when_some(origin_label, |row, orig| row.child(neutral_pill(orig, cx)))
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

fn card_context_menu(
    group: &DisplayGroup,
    origin_label: &Option<String>,
    state: GroupState<'_>,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    let menu_group = group.clone();
    let menu_origin = origin_label.clone();
    let menu_entry = state.active_entry.clone();
    let menu_status = state.status;
    let menu_pending = state.pending_setup;
    move |menu, _, cx| {
        build_card_menu(
            menu,
            menu_group.clone(),
            menu_origin.clone(),
            menu_entry.clone(),
            menu_status,
            menu_pending,
            cx,
        )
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
    let hairline = hairline_color(cx);
    let stars = entry.stars.filter(|&s| s > 0).map(format_stars);
    let alt_count = group.alternatives.len();
    let blurb = entry
        .best_blurb()
        .map(|s| SharedString::from(truncate_ellipsis(s, 150).0));
    let detail_group = group.clone();
    let detail_origin = origin_label.clone();
    let menu_fn = card_context_menu(group, &origin_label, state);
    let feat_sel = format!("recomp-feat-{}", entry.id);

    card(cx)
        .id(ElementId::Name(feat_sel.clone().into()))
        .debug_selector(move || feat_sel.clone())
        .p_3p5()
        .gap_3()
        .cursor_pointer()
        .hover(move |s| s.border_color(primary.opacity(0.55)))
        .on_click(move |_, window, cx| {
            open_detail_dialog(detail_group.clone(), detail_origin.clone(), window, cx);
        })
        .child(
            h_flex()
                .gap_3p5()
                .items_start()
                .child(cover_box(entry, rems(5.25), rems(7.), window, cx))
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
                        .child(card_tags_row(entry, origin_label, alt_count, cx))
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
                .pt_2()
                .border_t_1()
                .border_color(hairline)
                .items_center()
                .gap_2()
                .child(status_indicator(entry, state, cx))
                .when_some(stars, |row, s| {
                    row.child(div().text_xs().text_color(muted).child(s))
                })
                .child(div().flex_1())
                .child(action_button(state, "feat", false)),
        )
        .context_menu(menu_fn)
        .into_any_element()
}

fn cover_overlay_button(state: GroupState<'_>) -> AnyElement {
    let entry = state.active_entry;
    let btn_id = ElementId::Name(format!("poster-act-{}", entry.id).into());
    if entry.soon {
        let url = entry
            .repo_url()
            .or_else(|| entry.about.as_ref().and_then(|a| a.url.clone()));
        return Button::new(btn_id)
            .outline()
            .w_full()
            .px_4()
            .rounded_full()
            .shadow_md()
            .icon(IconName::ExternalLink)
            .label(t("manage.recomps.action.repository"))
            .disabled(url.is_none())
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                if let Some(u) = url.as_deref().and_then(irori_ui::web_url) {
                    cx.open_url(&u);
                }
            })
            .into_any_element();
    }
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

/// Library-style 2:3 vertical cover poster tile (default catalog view).
/// Keeps cover artwork clean and places title, runtime dot, and stars below.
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
    let (bg, fg, muted, muted_bg, primary, success, warning, radius_lg) = {
        let theme = cx.theme();
        (
            theme.background,
            theme.foreground,
            theme.muted_foreground,
            theme.muted,
            theme.primary,
            theme.success,
            theme.warning,
            theme.radius_lg,
        )
    };
    let border = hairline_color(cx);
    let scrim_border = hairline_strong(cx);
    let scrim = bg.opacity(0.84);
    let top_scrim = linear_gradient(
        180.,
        linear_color_stop(bg.opacity(0.65), 0.),
        linear_color_stop(bg.opacity(0.), 1.),
    );
    let actions_scrim = linear_gradient(
        180.,
        linear_color_stop(bg.opacity(0.), 0.),
        linear_color_stop(bg.opacity(0.84), 1.),
    );
    let art_url = entry
        .cover
        .as_deref()
        .or(entry.hero.as_deref())
        .or(entry.icon.as_deref());
    let alt_count = group.alternatives.len();
    let pending_setup = state.status == CardStatus::Installed && state.pending_setup;
    let show_overlay = is_hovered || state.status == CardStatus::Busy;
    let runtime = runtime_dot_label(entry);
    let stars = entry.stars.filter(|&s| s > 0).map(format_stars);
    let detail_group = group.clone();
    let detail_origin = origin_label.clone();
    let menu_fn = card_context_menu(group, &origin_label, state);
    let card_selector = format!("recomp-card-{}", entry.id);

    let meta_left = if entry.soon {
        meta_dot_label(warning, warning, t("manage.recomps.badge.coming_soon"))
    } else if pending_setup {
        meta_dot_label(warning, warning, t("manage.recomps.badge.setup_needed"))
    } else if let Some((native, label)) = runtime {
        meta_dot_label(if native { success } else { warning }, muted, label)
    } else {
        div().flex_1().into_any_element()
    };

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
                    primary.opacity(0.65)
                } else {
                    border
                })
                .child(render_art_or_monogram(
                    art_url,
                    &entry.name,
                    rems(14.),
                    true,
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
                        .bg(top_scrim),
                )
                .when_some(origin_label, |cover, orig| {
                    cover.child(
                        div()
                            .absolute()
                            .top_2()
                            .left_2()
                            .max_w(gpui_kit::relative(0.66))
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(scrim)
                            .border_1()
                            .border_color(scrim_border)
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
                        .items_center()
                        .gap_1()
                        .when(entry.soon, |row| {
                            row.child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(scrim)
                                    .border_1()
                                    .border_color(warning.opacity(0.45))
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(warning)
                                    .child(t("manage.recomps.badge.coming_soon")),
                            )
                        })
                        .when(
                            !entry.soon && state.status == CardStatus::Installed,
                            |row| {
                                let (icon, color) = if pending_setup {
                                    (IconName::TriangleAlert, warning)
                                } else {
                                    (IconName::Check, success)
                                };
                                row.child(
                                    div()
                                        .p_1()
                                        .rounded_full()
                                        .bg(scrim)
                                        .border_1()
                                        .border_color(color.opacity(0.45))
                                        .child(Icon::new(icon).xsmall().text_color(color)),
                                )
                            },
                        )
                        .when(
                            !entry.soon && state.status == CardStatus::Available && state.rom_ready,
                            |row| {
                                let rom_tip = t("manage.recomps.badge.rom_ready");
                                row.child(
                                    div()
                                        .id(ElementId::Name(format!("rom-ok-{}", entry.id).into()))
                                        .p_1()
                                        .rounded_full()
                                        .bg(scrim)
                                        .border_1()
                                        .border_color(success.opacity(0.45))
                                        .tooltip(move |w, cx| {
                                            wrapped_tooltip(rom_tip.clone(), w, cx)
                                        })
                                        .child(
                                            Icon::new(IconName::HardDrive)
                                                .xsmall()
                                                .text_color(success),
                                        ),
                                )
                            },
                        )
                        .when(alt_count > 0, |row| {
                            row.child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(scrim)
                                    .border_1()
                                    .border_color(scrim_border)
                                    .text_xs()
                                    .font_medium()
                                    .text_color(fg)
                                    .child(format!("+{alt_count}")),
                            )
                        }),
                )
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
            v_flex()
                .w_full()
                .gap_0p5()
                .child(
                    div()
                        .w_full()
                        .h(rems(2.5))
                        .text_sm()
                        .font_semibold()
                        .line_clamp(2)
                        .child(SharedString::from(group.title.clone())),
                )
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_1p5()
                        .child(meta_left)
                        .when_some(stars, |row, s| {
                            row.child(div().flex_shrink_0().text_xs().text_color(muted).child(s))
                        }),
                ),
        )
        .context_menu(menu_fn)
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
    let hairline = hairline_color(cx);
    let art_url = entry
        .hero
        .as_deref()
        .or(entry.cover.as_deref())
        .or(entry.icon.as_deref());
    let stars = entry.stars.filter(|&s| s > 0).map(format_stars);
    let alt_count = group.alternatives.len();
    let blurb = entry
        .best_blurb()
        .map(|s| SharedString::from(truncate_ellipsis(s, 130).0));
    let detail_group = group.clone();
    let detail_origin = origin_label.clone();
    let menu_fn = card_context_menu(group, &origin_label, state);
    let card_selector = format!("recomp-card-{}", entry.id);

    card(cx)
        .id(ElementId::Name(card_selector.clone().into()))
        .debug_selector(move || card_selector.clone())
        .h(rems(19.5))
        .overflow_hidden()
        .p_3p5()
        .gap_2p5()
        .cursor_pointer()
        .hover(move |s| s.border_color(primary.opacity(0.55)))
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
                .border_1()
                .border_color(hairline)
                .child(render_art_or_monogram(
                    art_url,
                    &entry.name,
                    rems(18.),
                    true,
                    window,
                    cx,
                )),
        )
        .child(
            div()
                .text_base()
                .font_semibold()
                .truncate()
                .child(SharedString::from(group.title.clone())),
        )
        .child(card_tags_row(entry, origin_label, alt_count, cx))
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
                .pt_2()
                .border_t_1()
                .border_color(hairline)
                .items_center()
                .gap_2()
                .child(status_indicator(entry, state, cx))
                .when_some(stars, |row, s| {
                    row.child(div().text_xs().text_color(muted).child(s))
                })
                .child(div().flex_1())
                .child(action_button(state, "grid", false)),
        )
        .context_menu(menu_fn)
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
    let (muted, card_bg, primary, radius_lg) = {
        let theme = cx.theme();
        (
            theme.muted_foreground,
            theme.secondary,
            theme.primary,
            theme.radius_lg,
        )
    };
    let hairline = hairline_color(cx);
    let stars = entry.stars.filter(|&s| s > 0).map(format_stars);
    let alt_count = group.alternatives.len();
    let blurb = entry
        .best_blurb()
        .map(|s| SharedString::from(truncate_ellipsis(s, 120).0));
    let detail_group = group.clone();
    let detail_origin = origin_label.clone();
    let menu_fn = card_context_menu(group, &origin_label, state);

    h_flex()
        .id(ElementId::Name(format!("recomp-row-{}", entry.id).into()))
        .w_full()
        .h(rems(5.6))
        .overflow_hidden()
        .px_3p5()
        .py_2p5()
        .gap_3()
        .items_center()
        .rounded(radius_lg)
        .border_1()
        .border_color(hairline)
        .bg(card_bg)
        .cursor_pointer()
        .hover(move |s| s.border_color(primary.opacity(0.55)))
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
                        .child(card_tags_row(entry, origin_label, alt_count, cx))
                        .child(status_indicator(entry, state, cx)),
                )
                .when_some(blurb, |col, text| {
                    col.child(div().text_xs().text_color(muted).truncate().child(text))
                }),
        )
        .when_some(stars, |row, s| {
            row.child(div().text_xs().text_color(muted).child(s))
        })
        .child(action_button(state, "list", false))
        .context_menu(menu_fn)
        .into_any_element()
}
