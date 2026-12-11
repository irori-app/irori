//! Visual building blocks for the Command Center: semantic row halos,
//! game/setting/collection rows, top scope rail, empty state, and footer bar.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_core::{GameInfo, StatusKind};
use irori_ui::components::{GameCover, StoreLogo};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;
use irori_ui::{Route, models};

use super::super::PaletteTarget;
use super::super::preview::shortcut;
use super::super::score::{EntryKind, ScopeFilter};
use super::{Host, Level, Row, state_label};

/// Semantic accent color for a non-game palette row.
pub(crate) fn tone_for_row(row: &Row, cx: &App) -> Hsla {
    let theme = cx.theme();
    if let Some(colour) = row.accent_color.as_deref()
        && let Some(resolved) = irori_ui::categories::colour(Some(colour), cx)
    {
        return resolved;
    }
    match &row.target {
        PaletteTarget::CancelLaunch(_) | PaletteTarget::Stop(_) => theme.danger,
        PaletteTarget::View(_) | PaletteTarget::SaveView | PaletteTarget::ManageViews => {
            theme.warning
        }
        PaletteTarget::Category(_)
        | PaletteTarget::NewSmartCategory
        | PaletteTarget::ManageCategories => theme.chart_4,
        PaletteTarget::Route(Route::Settings(_)) => theme.info,
        PaletteTarget::Route(Route::BigPicture) => theme.chart_5,
        PaletteTarget::Route(_) => theme.primary,
        PaletteTarget::Back | PaletteTarget::Feedback(_) => theme.muted_foreground,
        _ => match row.entry.kind {
            EntryKind::Live => theme.success,
            EntryKind::CurrentGame => theme.primary,
            EntryKind::Setting => theme.info,
            EntryKind::Page => theme.primary,
            EntryKind::Game => theme.primary,
            EntryKind::Command => theme.chart_5,
        },
    }
}

/// Circular tinted icon halo used across rows, preview headers, and empty state.
pub(crate) fn icon_halo(
    icon: IconName,
    tone: Hsla,
    size_rem: f32,
    large: bool,
    cx: &App,
) -> AnyElement {
    let surface = cx.theme().popover;
    let ink = irori_ui::style::legible(tone, &[surface], 4.5, cx);
    let icon_el = if large {
        Icon::new(icon).large().text_color(ink)
    } else {
        Icon::new(icon).xsmall().text_color(ink)
    };
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(rems(size_rem))
        .rounded_full()
        .flex_shrink_0()
        .bg(tone.opacity(0.15))
        .border_1()
        .border_color(tone.opacity(0.28))
        .child(icon_el)
        .into_any_element()
}

/// Semantic color for a game's current runtime/install status.
pub(crate) fn game_state_tone(game: &GameInfo, kind: Option<StatusKind>, cx: &App) -> Hsla {
    let theme = cx.theme();
    match kind {
        Some(StatusKind::Playing) => theme.success,
        Some(StatusKind::Launching) => theme.warning,
        _ if game.is_installed => theme.info,
        _ => theme.muted_foreground,
    }
}

/// A game row: crisp cover thumbnail, title, store SVG mark, status dot and state.
pub(super) fn game_row(game: Arc<GameInfo>, label: SharedString, cx: &App) -> AnyElement {
    let kind = models(cx).statuses.read(cx).kind(&game.id());
    let tone = game_state_tone(&game, kind, cx);
    let state = state_label(&game, kind);
    let border = hairline_color(cx);
    let logo = StoreLogo::of_runner(game.runner()).map(|l| l.icon().xsmall().opacity(0.72));

    h_flex()
        .flex_1()
        .min_w_0()
        .gap_2p5()
        .items_center()
        .child(
            div()
                .flex_shrink_0()
                .rounded(px(4.))
                .overflow_hidden()
                .border_1()
                .border_color(border)
                .child(GameCover::new(game).width(rems(1.35)).radius(px(3.))),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_medium()
                .truncate()
                .child(label),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .gap_1p5()
                .items_center()
                .text_xs()
                .when_some(logo, |r, icon| r.child(icon))
                .child(div().size(px(6.)).rounded_full().bg(tone))
                .child(div().opacity(0.75).child(state)),
        )
        .into_any_element()
}

/// A page, setting, collection, saved-view, or command row with semantic icon
/// halo, optional live value / count badge / breadcrumb, and inline `Kbd`.
pub(super) fn command_row(row: &Row, window: &mut Window, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let tone = tone_for_row(row, cx);
    let border = hairline_color(cx);
    let key =
        shortcut(&row.target).and_then(|(a, ctx)| Kbd::binding_for_action(a.as_ref(), ctx, window));
    let setting_value = row
        .setting_path
        .and_then(|path| irori_settings::search_catalog::current_value_preview(path, cx));
    let toggle_on = row
        .setting_path
        .and_then(|path| irori_settings::search_catalog::toggle_state(path, cx));

    h_flex()
        .flex_1()
        .min_w_0()
        .gap_2p5()
        .items_center()
        .when_some(row.entry.icon, |r, icon| {
            r.child(icon_halo(icon, tone, 1.45, false, cx))
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(row.entry.label.clone()),
        )
        .when_some(row.detail.clone(), |r, detail| {
            r.child(
                div()
                    .flex_shrink_0()
                    .max_w(rems(if setting_value.is_some() { 9. } else { 13. }))
                    .truncate()
                    .text_xs()
                    .opacity(0.62)
                    .child(detail),
            )
        })
        .when_some(setting_value, |r, value| {
            let (bg, bd, ink) = match toggle_on {
                Some(true) => (
                    theme.success.opacity(0.15),
                    theme.success.opacity(0.4),
                    irori_ui::style::legible(theme.success, &[theme.popover], 4.5, cx),
                ),
                Some(false) => (
                    theme.secondary.opacity(0.55),
                    border,
                    theme.muted_foreground,
                ),
                None => (
                    theme.info.opacity(0.12),
                    theme.info.opacity(0.32),
                    irori_ui::style::legible(theme.info, &[theme.popover], 4.5, cx),
                ),
            };
            r.child(
                div()
                    .flex_shrink_0()
                    .max_w(rems(6.5))
                    .truncate()
                    .px_1p5()
                    .py(px(1.))
                    .rounded_full()
                    .bg(bg)
                    .border_1()
                    .border_color(bd)
                    .font_family(theme.mono_font_family.clone())
                    .text_xs()
                    .text_color(ink)
                    .child(value),
            )
        })
        .when_some(row.badge_count.filter(|&n| n > 0), |r, count| {
            r.child(
                div()
                    .flex_shrink_0()
                    .px_1p5()
                    .py(px(1.))
                    .rounded_full()
                    .bg(theme.secondary.opacity(0.55))
                    .border_1()
                    .border_color(border)
                    .font_family(theme.mono_font_family.clone())
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(count.to_string()),
            )
        })
        .when_some(key, |r, kbd| r.child(kbd.flex_shrink_0()))
        .into_any_element()
}

/// Small monospace keycap used in the scope rail and contextual bottom footer.
pub(crate) fn keycap(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .flex_shrink_0()
        .px_1p5()
        .py(px(1.))
        .rounded(px(5.))
        .bg(theme.secondary.opacity(0.65))
        .border_1()
        .border_color(hairline_color(cx))
        .font_family(theme.mono_font_family.clone())
        .text_xs()
        .text_color(theme.foreground.opacity(0.85))
        .child(text.into())
        .into_any_element()
}

pub(super) type ScopeCallback = Rc<dyn Fn(ScopeFilter, &mut Window, &mut App)>;
pub(super) type UiCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Top scope rail in `Level::Root`, or breadcrumb pill in sub-levels.
pub(super) fn top_bar(
    active: ScopeFilter,
    level: &Level,
    on_scope: ScopeCallback,
    on_back: UiCallback,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let border = hairline_color(cx);
    let surface = theme.popover;

    if *level != Level::Root {
        let context_title: SharedString = match level {
            Level::Game(id) => irori_ui::backend(cx)
                .game(id)
                .map(|g| SharedString::from(g.title.clone()))
                .unwrap_or_else(|| t("shell.palette.actions")),
            Level::Random => t("shell.palette.random"),
            Level::Picked(_, id) => irori_ui::backend(cx)
                .game(id)
                .map(|g| SharedString::from(g.title.clone()))
                .unwrap_or_else(|| t("shell.palette.random")),
            Level::Root => SharedString::default(),
        };
        return h_flex()
            .w_full()
            .px_3()
            .py_2()
            .gap_2()
            .items_center()
            .border_b_1()
            .border_color(border)
            .child(
                Button::new("palette-level-back")
                    .xsmall()
                    .outline()
                    .rounded_full()
                    .icon(IconName::ArrowLeft)
                    .label(t("shell.palette.back"))
                    .on_click(move |_, window, cx| on_back(window, cx)),
            )
            .child(
                Icon::new(IconName::ChevronRight)
                    .xsmall()
                    .text_color(theme.muted_foreground),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_semibold()
                    .text_color(theme.foreground)
                    .child(context_title),
            )
            .into_any_element();
    }

    let current = active.rail_scope();
    let scopes: [(ScopeFilter, &'static str, SharedString, IconName); 4] = [
        (
            ScopeFilter::All,
            "",
            t("shell.palette.scope.all"),
            IconName::Layers,
        ),
        (
            ScopeFilter::Settings,
            ",",
            t("shell.palette.scope.settings"),
            IconName::Settings,
        ),
        (
            ScopeFilter::Commands,
            ">",
            t("shell.palette.scope.commands"),
            IconName::Terminal,
        ),
        (
            ScopeFilter::Categories,
            "#",
            t("shell.palette.scope.views"),
            IconName::Bookmark,
        ),
    ];

    let primary_ink = irori_ui::style::legible(theme.primary, &[surface], 4.5, cx);

    h_flex()
        .w_full()
        .px_3()
        .py_2()
        .gap_1p5()
        .items_center()
        .justify_between()
        .border_b_1()
        .border_color(border)
        .child(
            h_flex().gap_1p5().items_center().flex_wrap().children(
                scopes
                    .into_iter()
                    .enumerate()
                    .map(|(ix, (scope, prefix, label, icon))| {
                        let is_active = scope == current;
                        let cb = on_scope.clone();
                        let pill_bg = if is_active {
                            theme.primary.opacity(0.16)
                        } else {
                            theme.secondary.opacity(0.45)
                        };
                        let pill_border = if is_active {
                            theme.primary.opacity(0.55)
                        } else {
                            border
                        };
                        let text_col = if is_active {
                            primary_ink
                        } else {
                            theme.muted_foreground
                        };
                        div()
                            .id(("palette-scope", ix))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .bg(pill_bg)
                            .border_1()
                            .border_color(pill_border)
                            .text_xs()
                            .font_medium()
                            .text_color(text_col)
                            .when(!is_active, |el| {
                                el.hover(|s| {
                                    s.bg(theme.secondary.opacity(0.75))
                                        .text_color(theme.foreground)
                                })
                            })
                            .on_click(move |_, window, cx| cb(scope, window, cx))
                            .when(prefix.is_empty(), |el| {
                                el.child(Icon::new(icon).xsmall().text_color(text_col))
                            })
                            .when(!prefix.is_empty(), |el| {
                                el.child(
                                    div()
                                        .font_family(theme.mono_font_family.clone())
                                        .font_semibold()
                                        .text_color(if is_active {
                                            primary_ink
                                        } else {
                                            theme.foreground.opacity(0.75)
                                        })
                                        .child(prefix),
                                )
                            })
                            .child(label)
                    }),
            ),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .gap_1()
                .items_center()
                .child(keycap("Tab", cx))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(t("shell.palette.footer.scope")),
                ),
        )
        .into_any_element()
}

/// Centered empty state with 1-click recovery when nothing matches.
pub(super) fn empty_state(
    scope: ScopeFilter,
    has_query: bool,
    on_reset: UiCallback,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let show_reset = has_query || scope != ScopeFilter::All;
    let cta_label = if scope != ScopeFilter::All {
        t("shell.palette.empty.search_all")
    } else {
        t("shell.palette.empty.clear")
    };

    v_flex()
        .w_full()
        .py_10()
        .px_4()
        .gap_3()
        .items_center()
        .justify_center()
        .child(icon_halo(
            IconName::SearchX,
            theme.muted_foreground,
            2.6,
            true,
            cx,
        ))
        .child(
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(t("shell.palette.empty.title")),
        )
        .when(show_reset, |box_el| {
            box_el.child(
                Button::new("palette-empty-reset")
                    .small()
                    .outline()
                    .rounded_full()
                    .icon(IconName::RotateCcw)
                    .label(cta_label)
                    .on_click(move |_, window, cx| on_reset(window, cx)),
            )
        })
        .into_any_element()
}

/// Contextual keyboard legend + result count pinned at the bottom of the palette.
pub(super) fn footer_bar(
    host: Host,
    level: &Level,
    selected: Option<&Row>,
    total_rows: usize,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let border = hairline_color(cx);
    let muted = theme.muted_foreground;

    let hint = |keys: &'static str, label: SharedString| {
        h_flex()
            .gap_1()
            .items_center()
            .child(keycap(keys, cx))
            .child(div().text_xs().text_color(muted).child(label))
    };

    let mut hints: Vec<AnyElement> = Vec::with_capacity(4);
    if *level != Level::Root {
        hints.push(hint("↵", t("shell.palette.footer.run")).into_any_element());
        hints.push(hint("←", t("shell.palette.back")).into_any_element());
        hints.push(hint("Esc", t("shell.palette.back")).into_any_element());
    } else if let Some(row) = selected {
        if let Some(game) = &row.game {
            match host {
                Host::Dialog => {
                    hints.push(hint("↵", t("shell.palette.footer.open")).into_any_element());
                    if game.is_installed && !irori_ui::models::viewer_mode(cx) {
                        hints.push(hint("⇧↵", t("shell.palette.footer.play")).into_any_element());
                    }
                }
                Host::Window => {
                    hints.push(
                        hint(
                            "↵",
                            if game.is_installed {
                                t("shell.palette.footer.play")
                            } else {
                                t("shell.palette.footer.open")
                            },
                        )
                        .into_any_element(),
                    );
                    hints.push(hint("⇧↵", t("shell.palette.footer.open")).into_any_element());
                }
            }
            hints.push(hint("→", t("shell.palette.actions")).into_any_element());
        } else if row.setting_path.is_some() || matches!(row.target, PaletteTarget::Route(_)) {
            hints.push(hint("↵", t("shell.palette.footer.open")).into_any_element());
        } else {
            hints.push(hint("↵", t("shell.palette.footer.run")).into_any_element());
        }
        hints.push(hint("Esc", t("shell.palette.footer.close")).into_any_element());
    } else {
        hints.push(hint("Esc", t("shell.palette.footer.close")).into_any_element());
    }

    let count_label = t_args(
        "shell.palette.footer.count",
        &[("count", &total_rows.to_string())],
    );

    h_flex()
        .w_full()
        .px_3()
        .py_2()
        .gap_3()
        .items_center()
        .justify_between()
        .border_t_1()
        .border_color(border)
        .bg(theme.secondary.opacity(0.24))
        .child(h_flex().gap_3().items_center().flex_wrap().children(hints))
        .child(
            div()
                .flex_shrink_0()
                .font_family(theme.mono_font_family.clone())
                .text_xs()
                .text_color(muted)
                .child(count_label),
        )
        .into_any_element()
}
