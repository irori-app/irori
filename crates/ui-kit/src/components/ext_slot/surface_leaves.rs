//! Leaf content, data-view, and form-control rendering for unified declarative
//! extension surfaces (`irori-ui-kit`).

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement as _, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, div, px, relative, rems,
};

use super::{
    ExtSurfaceActionFn, ExtSurfaceEvent, ExtSurfaceNode, ExtSurfaceRenderCtx, SurfaceExternalItem,
    SurfaceListItem, SurfaceTableRow, controls, render_surface_chart, surface_icon_name,
};
use crate::components::action_button::{
    CapsuleBtn, CapsuleBtnExt as _, CapsuleBtnVariant, cap_btn_xs,
};
use crate::components::ext_slot::{is_safe_https_href, normalized_progress};
use crate::components::layout::{heading_xs, muted_xs, row_between};
use crate::components::pill::{Pill, PillTone};
use crate::surface::hairline_color;

pub(super) fn render_leaf_node(
    node: &ExtSurfaceNode,
    rctx: &ExtSurfaceRenderCtx,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.theme();
    match node {
        ExtSurfaceNode::Divider => render_divider(cx),
        ExtSurfaceNode::Spacer { rems_size } => div().h(rems(*rems_size)).into_any_element(),
        ExtSurfaceNode::Text {
            text,
            tone,
            muted,
            size,
            bold,
        } => {
            let color = if *muted {
                theme.muted_foreground
            } else {
                tone.accent(cx).unwrap_or(theme.foreground)
            };
            let mut el = div().min_w_0().text_color(color).child(text.clone());
            el = match size {
                0 => el.text_xs(),
                2 => el.text_base(),
                _ => el.text_sm(),
            };
            if *bold {
                el = el.font_semibold();
            }
            el.into_any_element()
        }
        ExtSurfaceNode::Rich { id, markdown } => {
            if let Some(renderer) = &rctx.render_rich {
                return renderer(id, markdown.as_ref(), cx);
            }
            div()
                .min_w_0()
                .text_sm()
                .text_color(theme.foreground)
                .child(markdown.clone())
                .into_any_element()
        }
        ExtSurfaceNode::Image {
            src,
            alt,
            height_rem,
        } => render_image_node(src, alt.as_ref(), *height_rem, rctx, cx),
        ExtSurfaceNode::Video { src, height_rem } => h_flex()
            .w_full()
            .h(rems(height_rem.clamp(4.0, 20.0)))
            .rounded(rems(0.5))
            .bg(theme.muted.opacity(0.35))
            .border_1()
            .border_color(hairline_color(cx))
            .items_center()
            .justify_center()
            .gap(rems(0.4))
            .child(Icon::new(IconName::Play).small().flex_shrink_0())
            .child(muted_xs(SharedString::from(src.clone()), cx))
            .into_any_element(),
        ExtSurfaceNode::Icon { name, tone, .. } => Icon::new(surface_icon_name(name))
            .small()
            .text_color(tone.accent(cx).unwrap_or(theme.foreground))
            .into_any_element(),
        ExtSurfaceNode::Badge { text, tone, icon } => {
            let mut pill = Pill::tonal(text.clone(), *tone);
            if let Some(name) = icon {
                pill = pill.icon(surface_icon_name(name));
            }
            pill.into_any_element()
        }
        ExtSurfaceNode::Kv { items } => v_flex()
            .w_full()
            .gap(rems(0.3))
            .children(items.iter().map(|(label, value, tone)| {
                let color = tone.accent(cx).unwrap_or(theme.foreground);
                row_between()
                    .gap(rems(0.5))
                    .child(muted_xs(label.clone(), cx))
                    .child(
                        div()
                            .min_w_0()
                            .text_sm()
                            .text_color(color)
                            .child(value.clone()),
                    )
            }))
            .into_any_element(),
        ExtSurfaceNode::Stat {
            label,
            value,
            detail,
            tone,
        } => {
            let color = tone.accent(cx).unwrap_or(theme.foreground);
            v_flex()
                .min_w_0()
                .p(rems(0.55))
                .rounded(rems(0.5))
                .bg(theme.muted.opacity(0.32))
                .gap(rems(0.15))
                .child(muted_xs(label.clone(), cx))
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .text_color(color)
                        .child(value.clone()),
                )
                .when_some(detail.clone(), |c, d| c.child(muted_xs(d, cx)))
                .into_any_element()
        }
        ExtSurfaceNode::Banner {
            title,
            text,
            tone,
            icon,
        } => render_banner_node(title.as_ref(), text, *tone, icon.as_deref(), cx),
        ExtSurfaceNode::Empty {
            id,
            title,
            detail,
            icon,
            action_label,
            action,
        } => render_empty_node(
            EmptyViewRef {
                id,
                title,
                detail: detail.as_ref(),
                icon: icon.as_deref(),
                action_label: action_label.as_ref(),
                action: action.as_deref(),
            },
            rctx,
            cx,
        ),
        ExtSurfaceNode::Progress { label, value } => {
            let pct = value.map(normalized_progress).unwrap_or(0.35);
            v_flex()
                .w_full()
                .gap(rems(0.25))
                .when_some(label.clone(), |c, l| c.child(muted_xs(l, cx)))
                .child(
                    div()
                        .w_full()
                        .h(px(6.))
                        .rounded_full()
                        .bg(theme.muted)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(relative(pct))
                                .rounded_full()
                                .bg(theme.primary),
                        ),
                )
                .into_any_element()
        }
        ExtSurfaceNode::Chart {
            kind,
            title,
            series,
        } => render_surface_chart(*kind, title.as_ref(), series, cx),
        ExtSurfaceNode::Diff { items } => render_diff_node(items, cx),
        ExtSurfaceNode::List { items } => render_list_node(items, rctx, cx),
        ExtSurfaceNode::Table { headers, rows } => render_table_node(headers, rows, rctx, cx),
        ExtSurfaceNode::GameGrid {
            id,
            game_keys,
            on_select,
        } => render_game_grid(id, game_keys, on_select.as_deref(), rctx, cx),
        ExtSurfaceNode::ExternalGrid {
            id,
            items,
            on_select,
        } => render_external_grid(id, items, on_select.as_deref(), rctx, cx),
        other => controls::render_control_node(other, rctx, cx),
    }
}

fn render_image_node(
    src: &str,
    alt: Option<&SharedString>,
    height_rem: f32,
    rctx: &ExtSurfaceRenderCtx,
    cx: &mut App,
) -> AnyElement {
    let h = height_rem.clamp(2.5, 22.0);
    if let Some(resolver) = &rctx.resolve_image
        && let Some(img) = resolver(src, cx)
    {
        return div()
            .w_full()
            .h(rems(h))
            .rounded(rems(0.5))
            .overflow_hidden()
            .child(img.size_full().object_fit(ObjectFit::Cover))
            .into_any_element();
    }
    let fallback = alt
        .cloned()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| SharedString::from(src.to_owned()));
    h_flex()
        .w_full()
        .h(rems(h))
        .rounded(rems(0.5))
        .bg(cx.theme().muted.opacity(0.3))
        .items_center()
        .justify_center()
        .gap(rems(0.4))
        .px(rems(0.75))
        .child(Icon::new(IconName::Image).xsmall().flex_shrink_0())
        .child(muted_xs(fallback, cx))
        .into_any_element()
}

fn render_banner_node(
    title: Option<&SharedString>,
    text: &SharedString,
    tone: PillTone,
    icon: Option<&str>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let accent = tone.accent(cx).unwrap_or(theme.primary);
    h_flex()
        .w_full()
        .items_start()
        .gap(rems(0.5))
        .p(rems(0.65))
        .rounded(rems(0.5))
        .bg(accent.opacity(0.12))
        .border_1()
        .border_color(accent.opacity(0.4))
        .child(
            Icon::new(icon.map(surface_icon_name).unwrap_or(IconName::Info))
                .small()
                .flex_shrink_0()
                .text_color(accent),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(rems(0.15))
                .when_some(title.cloned(), |c, t| c.child(heading_xs(t, cx)))
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.foreground)
                        .child(text.clone()),
                ),
        )
        .into_any_element()
}

struct EmptyViewRef<'a> {
    id: &'a str,
    title: &'a SharedString,
    detail: Option<&'a SharedString>,
    icon: Option<&'a str>,
    action_label: Option<&'a SharedString>,
    action: Option<&'a str>,
}

fn render_empty_node(spec: EmptyViewRef<'_>, rctx: &ExtSurfaceRenderCtx, cx: &App) -> AnyElement {
    let EmptyViewRef {
        id,
        title,
        detail,
        icon,
        action_label,
        action,
    } = spec;
    v_flex()
        .w_full()
        .items_center()
        .gap(rems(0.4))
        .py(rems(1.25))
        .child(
            Icon::new(icon.map(surface_icon_name).unwrap_or(IconName::Puzzle))
                .text_color(cx.theme().muted_foreground),
        )
        .child(heading_xs(title.clone(), cx))
        .when_some(detail.cloned(), |c, d| c.child(muted_xs(d, cx)))
        .when(action_label.is_some() && action.is_some(), |c| {
            let lbl = action_label.cloned().unwrap_or_default();
            let act = action.unwrap_or_default();
            let btn_id = format!("{id}-cta");
            c.child(render_surface_button(
                SurfaceBtnSpec {
                    id: &btn_id,
                    label: &lbl,
                    variant: CapsuleBtnVariant::Outline,
                    icon: None,
                    disabled: false,
                    action: act,
                    confirm: None,
                },
                &rctx.on_event,
            ))
        })
        .into_any_element()
}

fn render_diff_node(items: &[(SharedString, SharedString, SharedString)], cx: &App) -> AnyElement {
    v_flex()
        .w_full()
        .gap(rems(0.35))
        .children(items.iter().map(|(label, before, after)| {
            v_flex()
                .w_full()
                .p(rems(0.45))
                .rounded(rems(0.45))
                .bg(cx.theme().muted.opacity(0.25))
                .gap(rems(0.15))
                .child(muted_xs(label.clone(), cx))
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap(rems(0.4))
                        .child(Pill::tonal(before.clone(), PillTone::Danger))
                        .child(Icon::new(IconName::ArrowRight).xsmall())
                        .child(Pill::tonal(after.clone(), PillTone::Success)),
                )
        }))
        .into_any_element()
}

fn render_list_node(items: &[SurfaceListItem], rctx: &ExtSurfaceRenderCtx, cx: &App) -> AnyElement {
    let theme = cx.theme();
    v_flex()
        .w_full()
        .gap(rems(0.3))
        .children(items.iter().map(|item| {
            let cb = rctx.on_event.clone();
            let act = item.action.clone();
            h_flex()
                .id(ElementId::Name(SharedString::from(item.id.clone())))
                .w_full()
                .items_center()
                .justify_between()
                .gap(rems(0.5))
                .p(rems(0.45))
                .rounded(rems(0.45))
                .bg(theme.muted.opacity(0.2))
                .when(act.is_some(), |el| {
                    let act = act.clone().unwrap_or_default();
                    el.cursor_pointer().on_click(move |_, w, cx| {
                        if let Some(cb) = &cb {
                            cb(
                                ExtSurfaceEvent::Action {
                                    action: act.clone(),
                                    confirm: None,
                                },
                                w,
                                cx,
                            );
                        }
                    })
                })
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(rems(0.4))
                        .when_some(item.icon.as_deref(), |r, ic| {
                            r.child(Icon::new(surface_icon_name(ic)).xsmall().flex_shrink_0())
                        })
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(div().text_sm().truncate().child(item.title.clone()))
                                .when_some(item.subtitle.clone(), |c, s| c.child(muted_xs(s, cx))),
                        ),
                )
                .when_some(item.badge.clone(), |r, b| {
                    r.child(Pill::tonal(b, item.tone))
                })
        }))
        .into_any_element()
}

fn render_table_node(
    headers: &[SharedString],
    rows: &[SurfaceTableRow],
    rctx: &ExtSurfaceRenderCtx,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    v_flex()
        .w_full()
        .gap(rems(0.2))
        .child(
            h_flex()
                .w_full()
                .gap(rems(0.4))
                .px(rems(0.45))
                .py(rems(0.25))
                .children(
                    headers
                        .iter()
                        .map(|h| div().flex_1().min_w_0().child(muted_xs(h.clone(), cx))),
                ),
        )
        .children(rows.iter().map(|(id, cells, action)| {
            let cb = rctx.on_event.clone();
            let act = action.clone();
            h_flex()
                .id(ElementId::Name(SharedString::from(id.clone())))
                .w_full()
                .gap(rems(0.4))
                .px(rems(0.45))
                .py(rems(0.35))
                .rounded(rems(0.35))
                .bg(theme.muted.opacity(0.18))
                .when(act.is_some(), |el| {
                    let act = act.clone().unwrap_or_default();
                    el.cursor_pointer().on_click(move |_, w, cx| {
                        if let Some(cb) = &cb {
                            cb(
                                ExtSurfaceEvent::Action {
                                    action: act.clone(),
                                    confirm: None,
                                },
                                w,
                                cx,
                            );
                        }
                    })
                })
                .children(cells.iter().map(|c| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(theme.foreground)
                        .child(c.clone())
                }))
        }))
        .into_any_element()
}

fn render_game_grid(
    id: &str,
    game_keys: &[String],
    on_select: Option<&str>,
    rctx: &ExtSurfaceRenderCtx,
    cx: &mut App,
) -> AnyElement {
    let cards: Vec<AnyElement> = game_keys
        .iter()
        .enumerate()
        .map(|(i, key)| {
            let resolved = rctx.resolve_game.as_ref().and_then(|f| f(key, cx));
            let (title, art) = match resolved {
                Some((t, img)) => (t, img),
                None => (SharedString::from(key.clone()), None),
            };
            let cb = rctx.on_event.clone();
            let act = on_select.map(str::to_owned);
            let gk = key.clone();
            v_flex()
                .id(ElementId::Name(SharedString::from(format!("{id}-g-{i}"))))
                .w(rems(7.5))
                .gap(rems(0.25))
                .p(rems(0.35))
                .rounded(rems(0.45))
                .bg(cx.theme().muted.opacity(0.25))
                .when(act.is_some(), |el| {
                    let act = act.clone().unwrap_or_default();
                    el.cursor_pointer().on_click(move |_, w, cx| {
                        if let Some(cb) = &cb {
                            cb(
                                ExtSurfaceEvent::GameSelected {
                                    action: act.clone(),
                                    game_key: gk.clone(),
                                },
                                w,
                                cx,
                            );
                        }
                    })
                })
                .child(match art {
                    Some(img) => div()
                        .w_full()
                        .h(rems(9.0))
                        .rounded(rems(0.35))
                        .overflow_hidden()
                        .child(img.size_full().object_fit(ObjectFit::Cover)),
                    None => div()
                        .w_full()
                        .h(rems(9.0))
                        .rounded(rems(0.35))
                        .bg(cx.theme().muted.opacity(0.35))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(IconName::Gamepad2).small()),
                })
                .child(div().text_xs().truncate().child(title))
                .into_any_element()
        })
        .collect();
    h_flex()
        .w_full()
        .flex_wrap()
        .gap(rems(0.5))
        .children(cards)
        .into_any_element()
}

fn render_external_grid(
    id: &str,
    items: &[SurfaceExternalItem],
    on_select: Option<&str>,
    rctx: &ExtSurfaceRenderCtx,
    cx: &mut App,
) -> AnyElement {
    let cards: Vec<AnyElement> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let art = item
                .image
                .as_deref()
                .and_then(|src| rctx.resolve_image.as_ref().and_then(|f| f(src, cx)));
            let cb = rctx.on_event.clone();
            let act = on_select.map(str::to_owned);
            let iid = item.id.clone();
            v_flex()
                .id(ElementId::Name(SharedString::from(format!("{id}-e-{i}"))))
                .w(rems(8.5))
                .gap(rems(0.25))
                .p(rems(0.4))
                .rounded(rems(0.45))
                .bg(cx.theme().muted.opacity(0.25))
                .when(act.is_some(), |el| {
                    let act = act.clone().unwrap_or_default();
                    el.cursor_pointer().on_click(move |_, w, cx| {
                        if let Some(cb) = &cb {
                            cb(
                                ExtSurfaceEvent::ExternalSelected {
                                    action: act.clone(),
                                    item_id: iid.clone(),
                                },
                                w,
                                cx,
                            );
                        }
                    })
                })
                .when_some(art, |c, img| {
                    c.child(
                        div()
                            .w_full()
                            .h(rems(6.0))
                            .rounded(rems(0.35))
                            .overflow_hidden()
                            .child(img.size_full().object_fit(ObjectFit::Cover)),
                    )
                })
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .truncate()
                        .child(item.title.clone()),
                )
                .when_some(item.subtitle.clone(), |c, s| c.child(muted_xs(s, cx)))
                .when_some(item.badge.clone(), |c, b| c.child(Pill::neutral(b)))
                .into_any_element()
        })
        .collect();
    h_flex()
        .w_full()
        .flex_wrap()
        .gap(rems(0.5))
        .children(cards)
        .into_any_element()
}

pub(super) struct SurfaceBtnSpec<'a> {
    pub id: &'a str,
    pub label: &'a SharedString,
    pub variant: CapsuleBtnVariant,
    pub icon: Option<&'a str>,
    pub disabled: bool,
    pub action: &'a str,
    pub confirm: Option<&'a SharedString>,
}

pub(super) fn render_surface_button(
    spec: SurfaceBtnSpec<'_>,
    on_event: &Option<ExtSurfaceActionFn>,
) -> AnyElement {
    let SurfaceBtnSpec {
        id,
        label,
        variant,
        icon,
        disabled,
        action,
        confirm,
    } = spec;
    let cb = on_event.clone();
    let act = action.to_owned();
    let confirm_msg = confirm.cloned();
    let mut btn = CapsuleBtn::new(ElementId::Name(SharedString::from(id.to_owned())), variant)
        .xs()
        .off(disabled)
        .debug(id.to_owned())
        .on_press(move |_, window, cx| {
            if let Some(cb) = &cb {
                cb(
                    ExtSurfaceEvent::Action {
                        action: act.clone(),
                        confirm: confirm_msg.clone(),
                    },
                    window,
                    cx,
                );
            }
        });
    btn.label = Some(label.clone());
    if let Some(name) = icon {
        btn = btn.with_icon(surface_icon_name(name));
    }
    btn.into_any_element()
}

pub(super) fn render_surface_link(
    id: &str,
    label: &SharedString,
    url: &str,
    icon: Option<&str>,
    on_event: &Option<ExtSurfaceActionFn>,
    cx: &App,
) -> AnyElement {
    if !is_safe_https_href(url) {
        return muted_xs(label.clone(), cx).into_any_element();
    }
    let cb = on_event.clone();
    let href = url.to_owned();
    let icon_name = icon
        .map(surface_icon_name)
        .unwrap_or(IconName::ExternalLink);
    cap_btn_xs(
        ElementId::Name(SharedString::from(id.to_owned())),
        CapsuleBtnVariant::Ghost,
        Some(icon_name),
        label.clone(),
        move |_, window, cx| {
            if let Some(cb) = &cb {
                cb(ExtSurfaceEvent::Link(href.clone()), window, cx);
            }
        },
    )
    .debug(id.to_owned())
    .into_any_element()
}

pub(super) fn render_divider(cx: &App) -> AnyElement {
    div()
        .w_full()
        .h(px(1.))
        .bg(hairline_color(cx))
        .into_any_element()
}
