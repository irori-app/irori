//! Card and list-row renderers for the `Stores -> Recomp` storefront.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, linear_color_stop, linear_gradient, rems, rgb, rgba,
};
use irori_core::{GameId, Runner};
use irori_recomp_api::CatalogEntry;
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use crate::common::wrapped_tooltip;

use super::actions::{build_card_menu, neutral_pill, runtime_dot_label, toggle_recomp_favorite};
use super::detail::open_detail_dialog;
use super::query::{GroupState, StoreSnapshot, original_game_subtitle, short_origin_label};
use super::{CardStatus, DisplayGroup, compat_tag, format_stars, trigger_one_click_install};

pub(super) fn monogram(name: &str) -> String {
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

pub(super) fn render_art_or_monogram(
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

pub(super) fn cover_box(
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

pub(super) fn card_tags_row(
    entry: &CatalogEntry,
    origin_label: Option<String>,
    alt_count: usize,
    cx: &App,
) -> AnyElement {
    let short_orig = short_origin_label(entry.origin.as_deref(), origin_label.as_deref());
    h_flex()
        .flex_wrap()
        .items_center()
        .gap_1()
        .when_some(short_orig, |row, orig| row.child(neutral_pill(orig, cx)))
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
    let menu_group = group.clone();
    let menu_origin = origin_label.clone();
    let menu_entry = state.active_entry.clone();
    let menu_status = state.status;
    let menu_pending = state.pending_setup;
    let menu_copy = state.detected_copy.cloned();
    let menu_fav = state.is_favorite;
    move |menu, _, cx| {
        build_card_menu(
            menu,
            menu_group.clone(),
            menu_origin.clone(),
            menu_entry.clone(),
            menu_status,
            menu_pending,
            menu_copy.clone(),
            menu_fav,
            cx,
        )
    }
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
/// Keeps cover artwork clean, surfaces positive status badges only, places
/// a single favorite toggle in the top-right, and aligns title + original game
/// subtitle + runtime/stars below.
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
    let (muted, muted_bg, primary, success, warning, radius_lg) = {
        let theme = cx.theme();
        (
            theme.muted_foreground,
            theme.muted,
            theme.primary,
            theme.success,
            theme.warning,
            theme.radius_lg,
        )
    };
    let border = hairline_color(cx);
    let top_scrim = linear_gradient(
        180.,
        linear_color_stop(rgba(0x0a0c10a8), 0.),
        linear_color_stop(rgba(0x0a0c1000), 1.),
    );
    let actions_scrim = linear_gradient(
        180.,
        linear_color_stop(rgba(0x0a0c1000), 0.),
        linear_color_stop(rgba(0x0a0c10e8), 1.),
    );
    let art_url = entry
        .cover
        .as_deref()
        .or(entry.hero.as_deref())
        .or(entry.icon.as_deref());
    let short_orig = short_origin_label(entry.origin.as_deref(), origin_label.as_deref());
    let game_sub = original_game_subtitle(&group.title, entry).map(str::to_owned);
    let alt_count = group.alternatives.len();
    let pending_setup = state.status == CardStatus::Installed && state.pending_setup;
    let show_overlay = is_hovered || state.status == CardStatus::Busy;
    let show_fav = state.is_favorite || is_hovered;
    let runtime = runtime_dot_label(entry);
    let stars = entry.stars.filter(|&s| s > 0).map(format_stars);
    let detail_group = group.clone();
    let detail_origin = origin_label.clone();
    let detail_copy = state.detected_copy.cloned();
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

    // Bottom positive/special cover pill shown only when not hovered.
    let bottom_pill: Option<AnyElement> = if show_overlay {
        None
    } else if entry.soon {
        Some(
            div()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(rgba(0x42300ce6))
                .border_1()
                .border_color(warning.opacity(0.55))
                .text_xs()
                .font_semibold()
                .text_color(rgb(0xfde68a))
                .child(t("manage.recomps.badge.coming_soon"))
                .into_any_element(),
        )
    } else if state.status == CardStatus::Installed {
        let (bg, border_c, fg, icon, label) = if pending_setup {
            (
                rgba(0x42300ce6),
                warning.opacity(0.55),
                rgb(0xfde68a),
                IconName::TriangleAlert,
                t("manage.recomps.badge.setup_needed"),
            )
        } else {
            (
                rgba(0x0f3a25e6),
                success.opacity(0.58),
                rgb(0x86efac),
                IconName::Check,
                t("manage.recomps.badge.installed"),
            )
        };
        Some(
            h_flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(bg)
                .border_1()
                .border_color(border_c)
                .text_xs()
                .font_semibold()
                .text_color(fg)
                .child(Icon::new(icon).size(rems(0.7)).text_color(fg))
                .child(label)
                .into_any_element(),
        )
    } else if let Some(copy) = state.detected_copy {
        let source = copy.source_badge();
        let tip = t_args(
            "manage.recomps.badge.copy_detected_path",
            &[
                ("source", &source),
                ("path", &copy.path.display().to_string()),
            ],
        );
        Some(
            h_flex()
                .id(ElementId::Name(format!("copy-ok-{}", entry.id).into()))
                .items_center()
                .gap_1()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(rgba(0x0f3a25e6))
                .border_1()
                .border_color(success.opacity(0.58))
                .text_xs()
                .font_semibold()
                .text_color(rgb(0x86efac))
                .tooltip(move |w, cx| wrapped_tooltip(tip.clone(), w, cx))
                .child(
                    Icon::new(IconName::Check)
                        .size(rems(0.7))
                        .text_color(rgb(0x86efac)),
                )
                .child(source)
                .into_any_element(),
        )
    } else {
        None
    };

    let fav_btn = show_fav.then(|| {
        let fav_id = entry.id.clone();
        let sel_id = entry.id.clone();
        let fav_tip = if state.is_favorite {
            t("manage.recomps.action.unfavorite")
        } else {
            t("manage.recomps.action.favorite")
        };
        let (icon, bg, border_c, fg) = if state.is_favorite {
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
            .id(ElementId::Name(format!("poster-fav-{}", entry.id).into()))
            .debug_selector(move || format!("recomp-fav-{sel_id}"))
            .w(rems(1.5))
            .h(rems(1.5))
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
    });

    v_flex()
        .id(ElementId::Name(card_selector.clone().into()))
        .debug_selector(move || card_selector.clone())
        .w_full()
        .gap_1p5()
        .cursor_pointer()
        .on_hover(on_hover)
        .on_click(move |_, window, cx| {
            open_detail_dialog(
                detail_group.clone(),
                detail_origin.clone(),
                detail_copy.clone(),
                window,
                cx,
            );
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
                    rems(13.),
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
                .when_some(short_orig, |cover, orig| {
                    cover.child(
                        div()
                            .absolute()
                            .top_2()
                            .left_2()
                            .max_w(gpui_kit::relative(0.60))
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(rgba(0x0c0e12cc))
                            .border_1()
                            .border_color(rgba(0xffffff28))
                            .text_xs()
                            .font_semibold()
                            .text_color(rgb(0xf1f3f5))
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
                        .when(alt_count > 0, |row| {
                            row.child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(rgba(0x0c0e12cc))
                                    .border_1()
                                    .border_color(rgba(0xffffff28))
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(rgb(0xf1f3f5))
                                    .child(format!("+{alt_count}")),
                            )
                        })
                        .children(fav_btn),
                )
                .when_some(bottom_pill, |cover, pill| {
                    cover.child(div().absolute().left_2().bottom_2().child(pill))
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
                            .child(div().w_full().child(cover_overlay_button(state))),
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
                        .text_sm()
                        .font_semibold()
                        .truncate()
                        .child(SharedString::from(group.title.clone())),
                )
                .child(
                    div()
                        .w_full()
                        .h(rems(1.05))
                        .text_xs()
                        .text_color(muted)
                        .truncate()
                        .when_some(game_sub, |el, sub| el.child(sub)),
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
