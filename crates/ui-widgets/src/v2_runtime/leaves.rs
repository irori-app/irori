//! Leaf widgets (`Artwork`, `Logo`, `Title`, `Metadata`, `Actions`, `Progress`,
//! `ExtensionSlot`, `Button`, `SearchTrigger`, `AllGamesTrigger`) plus the
//! protected shell escape bar and `All games` drawer overlay.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Div, ElementId, Entity, IntoElement as _, ObjectFit, ParentElement as _,
    SharedString, Styled as _, StyledImage as _, Window, div, px, relative, rems,
};
use irori_pack_scenes::v2::{
    CompiledNodeV2, GradientMask, PreparedV2, StateAction, expand_template,
};
use irori_settings_schema::settings::CoverShape;
use irori_ui::components::GameCover;
use irori_ui::i18n::t;
use irori_ui::nav::{Route, navigate};
use irori_ui_kit::components::action_button::{
    CapsuleBtn, CapsuleBtnExt as _, CapsuleBtnVariant, cap_btn,
};

use super::collections::render_fallback_grid;
use super::render::RenderCtx;
use super::{V2RuntimeState, V2SceneInput};

pub(super) fn render_extension_slot(
    compiled: &CompiledNodeV2,
    ctx: &RenderCtx<'_>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let Some(spec) = compiled.node.extension_slot.as_ref() else {
        return div();
    };
    if let Some(el) = irori_ui::hooks::addons::named_slot(
        &spec.provider,
        &spec.slot,
        ctx.focused_game.cloned(),
        spec.fallback_text.as_deref(),
        window,
        cx,
    ) {
        return div().min_w_0().child(el);
    }
    if let Some(fallback) = spec.fallback_text.as_deref() {
        return div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(fallback.to_owned());
    }
    div()
}

fn artwork_url_for_slot<'a>(game: &'a irori_core::GameInfo, slot: Option<&str>) -> Option<&'a str> {
    let pick = match slot {
        Some("cover" | "game.cover" | "selected.cover") => {
            game.art_cover.as_deref().or(game.art_square.as_deref())
        }
        Some("logo" | "game.logo" | "selected.logo") => game.art_logo.as_deref(),
        Some("icon" | "game.icon" | "selected.icon") => {
            game.art_icon.as_deref().or(game.program_icon.as_deref())
        }
        _ => game.art_background.as_deref().or(game.art_wide.as_deref()),
    };
    pick.filter(|s| !s.trim().is_empty())
}

pub(super) fn resolve_artwork_url<'a>(
    game: &'a irori_core::GameInfo,
    source: Option<&str>,
    fallback: Option<&str>,
) -> Option<&'a str> {
    artwork_url_for_slot(game, source)
        .or_else(|| fallback.and_then(|fb| artwork_url_for_slot(game, Some(fb))))
        .or_else(|| {
            game.art_background
                .as_deref()
                .or(game.art_wide.as_deref())
                .or(game.art_cover.as_deref())
                .or(game.art_square.as_deref())
                .filter(|s| !s.trim().is_empty())
        })
}

pub(super) fn render_artwork(compiled: &CompiledNodeV2, ctx: &RenderCtx<'_>, cx: &mut App) -> Div {
    let mut wrap = div().relative().size_full().overflow_hidden();
    if let Some(game) = ctx.focused_game {
        let preferred = resolve_artwork_url(
            game,
            compiled.node.source.as_deref(),
            compiled.node.fallback.as_deref(),
        );
        if let Some(url) = preferred
            && let Some(img) = irori_ui::components::art_img(url, 1280, true, cx)
        {
            wrap = wrap.child(img.size_full().object_fit(ObjectFit::Cover));
        } else {
            wrap = wrap.child(
                GameCover::new(Arc::clone(game))
                    .width(rems(48.0))
                    .height(rems(27.0))
                    .shape(CoverShape::Banner),
            );
        }
    }
    if let Some(mask) = compiled.node.vignette
        && mask != GradientMask::None
    {
        wrap = wrap.child(render_vignette(mask, cx));
    }
    wrap
}

fn render_vignette(mask: GradientMask, cx: &App) -> Div {
    let bg = cx.theme().background;
    let (angle, opacity) = match mask {
        GradientMask::None => return div(),
        GradientMask::RadialVignette => return div().absolute().inset_0().bg(bg.opacity(0.35)),
        GradientMask::BottomHeavy => (180.0, 0.92),
        GradientMask::TopHeavy => (0.0, 0.9),
        GradientMask::LeftHeavy => (270.0, 0.88),
        GradientMask::RightHeavy => (90.0, 0.88),
    };
    div().absolute().inset_0().bg(gpui_kit::linear_gradient(
        angle,
        gpui_kit::linear_color_stop(bg.opacity(0.05), 0.0),
        gpui_kit::linear_color_stop(bg.opacity(opacity), 1.0),
    ))
}

pub(super) fn render_logo(ctx: &RenderCtx<'_>, cx: &mut App) -> Div {
    let Some(game) = ctx.focused_game else {
        return div();
    };
    if let Some(url) = game.art_logo.as_deref().filter(|s| !s.is_empty())
        && let Some(img) = irori_ui::components::art_img(url, 512, true, cx)
    {
        return div()
            .max_w(rems(22.0))
            .max_h(rems(7.0))
            .child(img.size_full().object_fit(ObjectFit::Contain));
    }
    render_title_text(ctx, None, cx)
}

pub(super) fn render_title(compiled: &CompiledNodeV2, ctx: &RenderCtx<'_>, cx: &App) -> Div {
    let custom = compiled
        .node
        .label
        .as_deref()
        .map(|tpl| expand_template(tpl, ctx.eval_ctx))
        .filter(|s| !s.trim().is_empty());
    render_title_text(ctx, custom, cx)
}

fn render_title_text(ctx: &RenderCtx<'_>, custom: Option<String>, cx: &App) -> Div {
    let title = custom
        .or_else(|| ctx.focused_game.map(|g| g.title.clone()))
        .unwrap_or_else(|| t("addons.widgets.empty").to_string());
    div()
        .min_w_0()
        .truncate()
        .text_2xl()
        .font_bold()
        .text_color(cx.theme().foreground)
        .child(title)
}

pub(super) fn render_metadata(ctx: &RenderCtx<'_>, cx: &App) -> Div {
    let Some(game) = ctx.focused_game else {
        return div();
    };
    let mut row = h_flex().gap_2().flex_wrap().items_center();
    if let Some(runner) = &game.runner {
        row = row.child(meta_pill(runner.id().to_owned(), cx));
    }
    let mins = ctx.eval_ctx.game.map_or(0, |g| g.playtime_mins);
    if mins > 0 {
        row = row.child(meta_pill(irori_ui::format::playtime(mins), cx));
    }
    if let Some(year) = ctx.eval_ctx.game.and_then(|g| g.release_year) {
        row = row.child(meta_pill(year.to_string(), cx));
    }
    for genre in game.genres.iter().take(3) {
        row = row.child(meta_pill(genre.clone(), cx));
    }
    row
}

fn meta_pill(text: String, cx: &App) -> Div {
    div()
        .px_2()
        .py(px(2.0))
        .rounded_full()
        .bg(cx.theme().foreground.opacity(0.08))
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

pub(super) fn render_actions(compiled: &CompiledNodeV2, ctx: &RenderCtx<'_>) -> Div {
    let Some(game) = ctx.focused_game else {
        return div();
    };
    let game_ref = Arc::clone(game);
    let game_id = game.id();
    let on_play = ctx.input.on_play_game.clone();
    let on_open = ctx.input.on_open_game.clone();
    let primary_label = if game.is_installed {
        t("library.command.play")
    } else {
        t("library.command.install")
    };
    let primary_icon = if game.is_installed {
        IconName::Play
    } else {
        IconName::Download
    };
    let primary = cap_btn(
        ElementId::Name(SharedString::from(format!(
            "v2-act-primary-{}",
            compiled.node.id
        ))),
        CapsuleBtnVariant::Primary,
        Some(primary_icon),
        primary_label,
        move |_, w, cx| {
            if let Some(cb) = &on_play {
                cb(Arc::clone(&game_ref), w, cx);
            } else if let Some(cb) = &on_open {
                cb(game_id.clone(), w, cx);
            } else {
                irori_ui::hooks::play_game(game_id.clone(), w, cx);
            }
        },
    );

    let mut row = h_flex().gap_2().items_center().child(primary);
    if !compiled.node.primary_only.unwrap_or(false) {
        let details_id = game.id();
        let on_open_details = ctx.input.on_open_game.clone();
        row = row.child(cap_btn(
            ElementId::Name(SharedString::from(format!(
                "v2-act-details-{}",
                compiled.node.id
            ))),
            CapsuleBtnVariant::Outline,
            None,
            t("library.edit.tab.details"),
            move |_, w, cx| {
                if let Some(cb) = &on_open_details {
                    cb(details_id.clone(), w, cx);
                } else {
                    navigate(Route::Game(details_id.clone()), cx);
                }
            },
        ));
    }
    row
}

pub(super) fn render_progress(compiled: &CompiledNodeV2, ctx: &RenderCtx<'_>, cx: &App) -> Div {
    let raw = if let Some(field) = compiled.source_field.as_ref() {
        let Some(v) = ctx.eval_ctx.resolve(field).as_f64() else {
            return div();
        };
        if (0.0..=1.0).contains(&v) {
            v as f32
        } else {
            (v as f32 / 100.0).clamp(0.0, 1.0)
        }
    } else {
        let Some(pct) = ctx.eval_ctx.game.and_then(|g| g.achievements_pct) else {
            return div();
        };
        (f32::from(pct) / 100.0).clamp(0.0, 1.0)
    };
    div()
        .h(rems(0.35))
        .w_full()
        .rounded_full()
        .overflow_hidden()
        .bg(cx.theme().foreground.opacity(0.12))
        .child(div().h_full().w(relative(raw)).bg(cx.theme().primary))
}

pub(super) fn render_button(compiled: &CompiledNodeV2, ctx: &RenderCtx<'_>) -> Div {
    let label = compiled
        .node
        .label
        .as_deref()
        .map(|tpl| SharedString::from(expand_template(tpl, ctx.eval_ctx)))
        .unwrap_or_else(|| SharedString::from(compiled.node.id.clone()));
    let action = compiled.node.on_press.clone();
    let state = ctx.state.clone();
    let prepared = Arc::clone(&ctx.input.prepared);
    let on_search = ctx.input.on_open_search.clone();
    let on_appearance = ctx.input.on_open_appearance.clone();

    div().child(cap_btn(
        ElementId::Name(SharedString::from(format!("v2-btn-{}", compiled.node.id))),
        CapsuleBtnVariant::Outline,
        None,
        label,
        move |_, w, cx| {
            if let Some(act) = &action {
                dispatch_state_action(
                    act,
                    &prepared,
                    &state,
                    on_search.as_ref(),
                    on_appearance.as_ref(),
                    w,
                    cx,
                );
            }
        },
    ))
}

pub(super) fn render_shell_trigger(
    id: &str,
    icon: IconName,
    label: SharedString,
    action: StateAction,
    ctx: &RenderCtx<'_>,
) -> Div {
    let state = ctx.state.clone();
    let prepared = Arc::clone(&ctx.input.prepared);
    let on_search = ctx.input.on_open_search.clone();
    let on_appearance = ctx.input.on_open_appearance.clone();
    div().child(cap_btn(
        ElementId::Name(SharedString::from(format!("v2-trig-{id}"))),
        CapsuleBtnVariant::Outline,
        Some(icon),
        label,
        move |_, w, cx| {
            dispatch_state_action(
                &action,
                &prepared,
                &state,
                on_search.as_ref(),
                on_appearance.as_ref(),
                w,
                cx,
            );
        },
    ))
}

type WindowCallback = Rc<dyn Fn(&mut Window, &mut App)>;

fn dispatch_state_action(
    action: &StateAction,
    prepared: &PreparedV2,
    state: &Entity<V2RuntimeState>,
    on_search: Option<&WindowCallback>,
    on_appearance: Option<&WindowCallback>,
    window: &mut Window,
    cx: &mut App,
) {
    match action {
        StateAction::OpenSearch => {
            if let Some(cb) = on_search {
                cb(window, cx);
            }
        }
        StateAction::OpenAppearance => {
            if let Some(cb) = on_appearance {
                cb(window, cx);
            } else {
                irori_ui::hooks::open_library_look(window, cx);
            }
        }
        _ => {
            state.update(cx, |s, cx| {
                if s.apply_action(prepared, action) {
                    cx.notify();
                }
            });
        }
    }
}

pub(super) fn render_protected_escape_bar(
    input: &V2SceneInput,
    state: &Entity<V2RuntimeState>,
    cx: &App,
) -> Div {
    let state_all = state.clone();
    let on_search = input.on_open_search.clone();
    let on_appearance = input.on_open_appearance.clone();
    h_flex()
        .absolute()
        .top(rems(0.75))
        .right(rems(0.75))
        .gap_2()
        .p(rems(0.35))
        .rounded_full()
        .bg(cx.theme().background.opacity(0.78))
        .border_1()
        .border_color(cx.theme().border.opacity(0.5))
        .child(
            CapsuleBtn::ghost("v2-escape-all-games", t("library.heading.all"))
                .with_icon(IconName::LayoutDashboard)
                .on_press(move |_, _, cx| {
                    state_all.update(cx, |s, cx| {
                        s.drawer_open = !s.drawer_open;
                        cx.notify();
                    });
                }),
        )
        .child(
            CapsuleBtn::ghost("v2-escape-search", t("library.fields.search"))
                .with_icon(IconName::Search)
                .on_press(move |_, w, cx| {
                    if let Some(cb) = &on_search {
                        cb(w, cx);
                    }
                }),
        )
        .child(
            CapsuleBtn::ghost("v2-escape-appearance", t("library.look.more"))
                .with_icon(IconName::Palette)
                .on_press(move |_, w, cx| {
                    if let Some(cb) = &on_appearance {
                        cb(w, cx);
                    } else {
                        irori_ui::hooks::open_library_look(w, cx);
                    }
                }),
        )
}

pub(super) fn render_all_games_drawer(
    input: &V2SceneInput,
    state: &Entity<V2RuntimeState>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let state_close = state.clone();
    let body: AnyElement = if let Some(native) = &input.native_grid {
        native(window, cx)
    } else {
        render_fallback_grid("drawer", &input.games, input, window, cx).into_any_element()
    };
    v_flex()
        .absolute()
        .inset_0()
        .bg(cx.theme().background.opacity(0.95))
        .p(rems(1.0))
        .gap_3()
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_lg()
                        .font_semibold()
                        .child(t("library.heading.all")),
                )
                .child(
                    CapsuleBtn::outline("v2-drawer-close", t("shell.window.close"))
                        .with_icon(IconName::Close)
                        .on_press(move |_, _, cx| {
                            state_close.update(cx, |s, cx| {
                                s.drawer_open = false;
                                cx.notify();
                            });
                        }),
                ),
        )
        .child(div().flex_1().min_h_0().w_full().child(body))
}
