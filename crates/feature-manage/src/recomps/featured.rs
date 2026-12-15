//! Full-bleed widescreen hero cards for the top showcase of `Stores -> Recomp`
//! ("Ready in your library" when local copies are detected, falling back to
//! "Popular" highlights otherwise).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, linear_color_stop, linear_gradient, rems, rgb, rgba,
};
use irori_core::{GameId, Runner};
use irori_recomp_api::CatalogEntry;
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use crate::common::wrapped_tooltip;

use super::actions::{DisplayGroup, toggle_recomp_favorite, trigger_one_click_install};
use super::cards::{card_context_menu, monogram};
use super::detail::open_detail_dialog;
use super::query::{
    GroupState, ShowcaseKind, StoreSnapshot, original_game_subtitle, short_origin_label,
};
use super::{CardStatus, format_stars};

/// Build the concise metadata line under a hero card title (`GC · 60 FPS · Ultrawide`).
fn hero_subtitle(
    group: &DisplayGroup,
    short_origin: Option<&str>,
    entry: &CatalogEntry,
) -> Option<SharedString> {
    let mut parts: Vec<String> = Vec::with_capacity(3);
    if let Some(orig) = short_origin {
        parts.push(orig.to_owned());
    }
    for raw in entry.tags.iter().chain(entry.features.iter()) {
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || trimmed.len() > 24
            || parts.iter().any(|p| p.eq_ignore_ascii_case(trimmed))
        {
            continue;
        }
        parts.push(trimmed.to_owned());
        if parts.len() >= 3 {
            break;
        }
    }
    if parts.len() <= 1
        && let Some(game) = original_game_subtitle(&group.title, entry)
    {
        parts.push(game.to_owned());
    }
    (!parts.is_empty()).then(|| SharedString::from(parts.join(" · ")))
}

fn hero_cta_button(state: GroupState<'_>) -> AnyElement {
    let entry = state.active_entry;
    let btn_id = ElementId::Name(format!("feat-act-{}", entry.id).into());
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
                .small()
                .rounded_full()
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
            .small()
            .rounded_full()
            .disabled(true)
            .loading(true)
            .label(t("manage.recomps.action.installing"))
            .into_any_element(),
        CardStatus::Available => {
            let e = entry.clone();
            Button::new(btn_id)
                .primary()
                .small()
                .rounded_full()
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

/// Full-bleed widescreen hero card rendered in the top showcase strip.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_hero_card(
    group: &DisplayGroup,
    origin_label: Option<String>,
    showcase_kind: ShowcaseKind,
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
    let hairline = hairline_color(cx);
    let short_orig = short_origin_label(entry.origin.as_deref(), origin_label.as_deref());
    let sub = hero_subtitle(group, short_orig.as_deref(), entry);
    let stars = entry.stars.filter(|&s| s > 0).map(format_stars);
    let art_url = entry
        .hero
        .as_deref()
        .or(entry.cover.as_deref())
        .or(entry.icon.as_deref());
    let art_el = match art_url
        .and_then(|url| art_img(url, physical_width(rems(28.), window).min(720), false, cx))
    {
        Some(img) => img
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(muted_bg)
            .text_2xl()
            .font_semibold()
            .text_color(muted)
            .child(monogram(&entry.name))
            .into_any_element(),
    };

    // High-contrast dark scrims guarantee crisp white hero typography in both
    // Irori Night and Irori Day themes regardless of artwork brightness.
    let top_scrim = linear_gradient(
        180.,
        linear_color_stop(rgba(0x0a0c1060), 0.),
        linear_color_stop(rgba(0x0a0c1000), 1.),
    );
    let bottom_scrim = linear_gradient(
        180.,
        linear_color_stop(rgba(0x0a0c1000), 0.),
        linear_color_stop(rgba(0x0a0c10f2), 1.),
    );

    let left_pill: Option<AnyElement> = if showcase_kind == ShowcaseKind::Compatible
        && let Some(copy) = state.detected_copy
    {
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
                .id(ElementId::Name(format!("feat-copy-{}", entry.id).into()))
                .items_center()
                .gap_1()
                .px_2p5()
                .py_0p5()
                .rounded_full()
                .bg(rgba(0x0f3a25e6))
                .border_1()
                .border_color(success.opacity(0.60))
                .text_xs()
                .font_semibold()
                .text_color(rgb(0x86efac))
                .tooltip(move |w, cx| wrapped_tooltip(tip.clone(), w, cx))
                .child(
                    Icon::new(IconName::Check)
                        .size(rems(0.72))
                        .text_color(rgb(0x86efac)),
                )
                .child(source)
                .into_any_element(),
        )
    } else {
        short_orig.map(|orig| {
            div()
                .px_2p5()
                .py_0p5()
                .rounded_full()
                .bg(rgba(0x0c0e12cc))
                .border_1()
                .border_color(rgba(0xffffff28))
                .text_xs()
                .font_semibold()
                .text_color(rgb(0xf1f3f5))
                .child(orig)
                .into_any_element()
        })
    };

    let show_fav = state.is_favorite || is_hovered;
    let fav_id = entry.id.clone();
    let fav_tip = if state.is_favorite {
        t("manage.recomps.action.unfavorite")
    } else {
        t("manage.recomps.action.favorite")
    };
    let fav_btn = show_fav.then(|| {
        let icon = if state.is_favorite {
            IconName::StarFill
        } else {
            IconName::Star
        };
        let (bg, border_c, fg) = if state.is_favorite {
            (rgba(0x44310ae8), warning.opacity(0.70), rgb(0xf5c451))
        } else {
            (rgba(0x0c0e12cc), rgba(0xffffff2e).into(), rgb(0xe2e8f0))
        };
        div()
            .id(ElementId::Name(format!("feat-fav-{}", entry.id).into()))
            .debug_selector({
                let id = entry.id.clone();
                move || format!("recomp-fav-{id}")
            })
            .w(rems(1.65))
            .h(rems(1.65))
            .rounded_full()
            .bg(bg)
            .border_1()
            .border_color(border_c)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .tooltip(move |w, cx| wrapped_tooltip(fav_tip.clone(), w, cx))
            .child(Icon::new(icon).xsmall().text_color(fg))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                toggle_recomp_favorite(fav_id.clone(), cx);
            })
    });

    let detail_group = group.clone();
    let detail_origin = origin_label.clone();
    let detail_copy = state.detected_copy.cloned();
    let menu_fn = card_context_menu(group, &origin_label, state);
    let feat_sel = format!("recomp-feat-{}", entry.id);

    div()
        .id(ElementId::Name(feat_sel.clone().into()))
        .debug_selector(move || feat_sel.clone())
        .relative()
        .w_full()
        .h(rems(11.4))
        .rounded(radius_lg)
        .overflow_hidden()
        .bg(muted_bg)
        .border_1()
        .border_color(if is_hovered {
            primary.opacity(0.65)
        } else {
            hairline
        })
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
        .child(art_el)
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(rems(3.5))
                .bg(top_scrim),
        )
        .child(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .h(rems(7.8))
                .bg(bottom_scrim),
        )
        .child(
            h_flex()
                .absolute()
                .top_2p5()
                .left_2p5()
                .right_2p5()
                .items_center()
                .justify_between()
                .gap_2()
                .child(div().children(left_pill))
                .children(fav_btn),
        )
        .child(
            v_flex()
                .absolute()
                .left_3()
                .right_3()
                .bottom_3()
                .gap_2()
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_base()
                                .font_semibold()
                                .text_color(rgb(0xf8fafc))
                                .truncate()
                                .child(SharedString::from(group.title.clone())),
                        )
                        .when_some(sub, |col, text| {
                            col.child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0xcbd5e1))
                                    .truncate()
                                    .child(text),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(hero_cta_button(state))
                        .when_some(stars, |row, s| {
                            row.child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(rgb(0xfde68a))
                                    .child(s),
                            )
                        }),
                ),
        )
        .context_menu(menu_fn)
        .into_any_element()
}
