//! The pane beside the palette's list: atmospheric game preview with direct
//! actions, or a structured inspector for pages, settings (with inline toggle
//! support), collections, saved views, and commands.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, AnyElement, App, Context, Div, Entity, Hsla, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div, px, rems,
};
use irori_core::GameId;
use irori_ui::art::LruImageCache;
use irori_ui::components::{ArtBackdrop, GameCover, Pill, PillTone, StoreLogo};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend, models};

use super::PaletteTarget;
use super::view::rows::{game_state_tone, icon_halo, tone_for_row};
use super::view::{Row, play_or_resume_target, state_label};
use crate::actions;

/// The command a palette row also has a key for, with the key context it is
/// bound in (`None` for window-level commands in the active focus stack).
pub(super) fn shortcut(target: &PaletteTarget) -> Option<(Box<dyn Action>, Option<&'static str>)> {
    use PaletteTarget as P;
    use actions::*;
    use irori_library::{HiddenMode, LIBRARY_CONTEXT};
    use irori_ui::theme::SizeStep;
    let shell = |action: Box<dyn Action>| (action, None);
    Some(match target {
        P::Route(Route::Library) => shell(Box::new(GoLibrary)),
        P::Route(Route::Downloads) => shell(Box::new(GoDownloads)),
        P::Route(Route::Stores) => shell(Box::new(GoStores)),
        #[cfg(feature = "feature-stats")]
        P::Route(Route::Stats) => shell(Box::new(GoStats)),
        #[cfg(feature = "feature-wine")]
        P::Route(Route::WineManager) => shell(Box::new(GoWine)),
        #[cfg(feature = "feature-emulators")]
        P::Route(Route::Emulators) => shell(Box::new(GoEmulators)),
        P::Route(Route::Settings(sec)) if sec.as_ref() == "general" => shell(Box::new(GoSettings)),
        P::Route(Route::BigPicture) => shell(Box::new(EnterBigPicture)),
        P::ToggleSidebar => shell(Box::new(ToggleSidebar)),
        P::ToggleFullscreen => shell(Box::new(ToggleFullscreen)),
        P::Refresh => shell(Box::new(RefreshLibrary)),
        P::Random => shell(Box::new(PickRandomGame)),
        P::InterfaceSize(SizeStep::Larger) => shell(Box::new(ZoomIn)),
        P::InterfaceSize(SizeStep::Smaller) => shell(Box::new(ZoomOut)),
        P::InterfaceSize(SizeStep::Reset) => shell(Box::new(ResetZoom)),
        P::Hidden(HiddenMode::Show | HiddenMode::Hide) => (
            Box::new(irori_library::ToggleHiddenGames),
            Some(LIBRARY_CONTEXT),
        ),
        _ => return None,
    })
}

fn neutral_pill(c: &UiColors) -> Div {
    h_flex()
        .items_center()
        .rounded_full()
        .bg(c.secondary.opacity(0.45))
        .border_1()
        .border_color(c.hairline)
        .text_xs()
}

fn stat_pill(c: &UiColors, icon: IconName, icon_col: Hsla, text: SharedString) -> Div {
    neutral_pill(c)
        .w_full()
        .gap_2()
        .px_2p5()
        .py_1()
        .child(
            Icon::new(icon)
                .xsmall()
                .text_color(icon_col)
                .flex_shrink_0(),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(c.fg.opacity(0.9))
                .child(text),
        )
}

/// Lists a game's actions (the palette's second level).
pub(super) type ShowActions = Rc<dyn Fn(&GameId, &mut Window, &mut App)>;

/// Runs an explicit target directly from the preview pane's buttons.
pub(super) type RunTarget = Rc<dyn Fn(PaletteTarget, &mut Window, &mut App)>;

pub(super) struct PreviewPane {
    show_actions: ShowActions,
    run_target: RunTarget,
    images: Entity<LruImageCache>,
    row: Option<Row>,
    _subscriptions: Vec<Subscription>,
}

impl PreviewPane {
    pub(super) fn new(
        show_actions: ShowActions,
        run_target: RunTarget,
        images: Entity<LruImageCache>,
        cx: &mut Context<Self>,
    ) -> Self {
        let m = models(cx).clone();
        Self {
            show_actions,
            run_target,
            images,
            row: None,
            _subscriptions: vec![
                cx.observe(&m.library, |_, _, cx| cx.notify()),
                cx.observe(&m.statuses, |_, _, cx| cx.notify()),
                cx.observe(&m.settings, |_, _, cx| cx.notify()),
            ],
        }
    }

    /// Preview `row` (nothing for `None`).
    pub(super) fn show(&mut self, row: Option<Row>, cx: &mut Context<Self>) {
        self.row = row;
        cx.notify();
    }

    fn game(&self, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let Some(game) = row.previewed_game().cloned() else {
            return div().into_any_element();
        };
        let actions = row.game.is_some().then(|| self.show_actions.clone());
        let id = game.id();
        let viewer_mode = irori_ui::models::viewer_mode(cx);
        let (playtime, last, status, favourite) = {
            let library = models(cx).library.read(cx);
            (
                irori_library::format::playtime(library.playtime_minutes(&id)),
                irori_library::format::last_played(
                    library.last_played(&id),
                    irori_library::format::now(),
                ),
                library.user.effective_status(&id.key()),
                library.is_favourite(&id),
            )
        };
        let kind = models(cx).statuses.read(cx).kind(&id);
        let c = UiColors::of(cx);
        let (surface, chart_5, radius_lg) = {
            let t = cx.theme();
            (t.popover, t.chart_5, t.radius_lg)
        };
        let ink = |col| irori_ui::style::legible(col, &[surface], 4.5, cx);
        let state_tone = game_state_tone(&game, kind, cx);
        let state_ink = ink(state_tone);
        let status_ink = ink(irori_ui::play_status::color(status, cx));
        let (time_ink, last_ink, fav_ink) = (ink(chart_5), ink(c.info), ink(c.warning));
        let hero_art = game.hero_art().map(str::to_owned);
        let logo =
            StoreLogo::of_runner(game.runner_ref()).map(|l| l.icon().xsmall().text_color(c.muted));

        let primary_target = if viewer_mode {
            PaletteTarget::Open(id.clone())
        } else {
            play_or_resume_target(&game, kind)
        };
        let (primary_icon, primary_label): (IconName, SharedString) = match &primary_target {
            PaletteTarget::Play(_) => (IconName::Play, t("shell.palette.footer.play")),
            PaletteTarget::BackToGame(_) => (IconName::AppWindow, t("shell.palette.footer.focus")),
            PaletteTarget::CancelLaunch(_) => (IconName::X, t("shell.palette.footer.cancel")),
            _ => (IconName::ExternalLink, t("shell.palette.footer.open")),
        };
        let run_primary = self.run_target.clone();
        let playtime_text = match playtime {
            Some(time) => t_args("shell.palette.preview_playtime", &[("time", &time)]),
            None => t("shell.palette.preview_never_played"),
        };

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded_r(radius_lg)
            .when(hero_art.is_some(), |box_el| {
                box_el.child(
                    ArtBackdrop::new(hero_art)
                        .radius_right(radius_lg)
                        .soft_blur()
                        .strength(0.55)
                        .dim(0.32)
                        .image_cache(&self.images),
                )
            })
            .child(
                v_flex()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .p_3()
                    .gap_2p5()
                    .child(
                        div().flex().justify_center().child(
                            div()
                                .rounded(px(8.))
                                .overflow_hidden()
                                .border_1()
                                .border_color(irori_ui::surface::hairline_strong(cx))
                                .shadow_md()
                                .child(
                                    GameCover::new(game.clone()).width(rems(6.4)).radius(px(7.)),
                                ),
                        ),
                    )
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(
                                div()
                                    .font_semibold()
                                    .text_sm()
                                    .line_clamp(2)
                                    .child(game.title.clone()),
                            )
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .flex_wrap()
                                    .child(
                                        neutral_pill(&c)
                                            .gap_1()
                                            .px_2()
                                            .py(px(2.))
                                            .text_color(c.muted)
                                            .when_some(logo, |r, icon| r.child(icon))
                                            .child(game.runner_ref().store_name().to_string()),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_1()
                                            .items_center()
                                            .px_2()
                                            .py(px(2.))
                                            .rounded_full()
                                            .bg(state_tone.opacity(0.14))
                                            .border_1()
                                            .border_color(state_tone.opacity(0.35))
                                            .text_xs()
                                            .text_color(state_ink)
                                            .child(div().size(px(5.)).rounded_full().bg(state_tone))
                                            .child(state_label(&game, kind)),
                                    ),
                            ),
                    )
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(stat_pill(&c, IconName::Clock, time_ink, playtime_text))
                            .when_some(last, |col, when| {
                                col.child(stat_pill(
                                    &c,
                                    IconName::CalendarClock,
                                    last_ink,
                                    t_args("shell.palette.preview_last_played", &[("when", &when)]),
                                ))
                            })
                            .child(stat_pill(
                                &c,
                                irori_ui::play_status::icon(status),
                                status_ink,
                                irori_ui::play_status::label(status),
                            )),
                    )
                    .child(
                        v_flex()
                            .mt_auto()
                            .pt_2()
                            .gap_2()
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .child(
                                        Button::new("palette-preview-primary")
                                            .flex_1()
                                            .small()
                                            .primary()
                                            .rounded_full()
                                            .icon(primary_icon)
                                            .label(primary_label)
                                            .on_click(move |_, window, cx| {
                                                run_primary(primary_target.clone(), window, cx);
                                            }),
                                    )
                                    .when(!viewer_mode, |row_el| {
                                        let fav_id = id.clone();
                                        let btn = Button::new("palette-preview-favourite")
                                            .small()
                                            .rounded_full()
                                            .outline()
                                            .icon(if favourite {
                                                Icon::new(IconName::StarFill).text_color(fav_ink)
                                            } else {
                                                Icon::new(IconName::Star)
                                            })
                                            .tooltip(if favourite {
                                                t("shell.palette.remove_favourite")
                                            } else {
                                                t("shell.palette.add_favourite")
                                            })
                                            .on_click(move |_, _, cx| {
                                                let (b, gid, next) =
                                                    (backend(cx), fav_id.clone(), !favourite);
                                                irori_ui::state::run_infallible(cx, async move {
                                                    b.userdata.set_favourite(&gid, next);
                                                })
                                                .detach();
                                            });
                                        row_el.child(btn.when(favourite, |b| {
                                            b.bg(c.warning.opacity(0.16))
                                                .border_color(c.warning.opacity(0.55))
                                        }))
                                    }),
                            )
                            .when_some(actions, |col, show| {
                                let show_id = id.clone();
                                col.child(
                                    Button::new("palette-game-actions")
                                        .w_full()
                                        .small()
                                        .outline()
                                        .rounded_full()
                                        .icon(IconName::ChevronRight)
                                        .label(t("shell.palette.actions"))
                                        .on_click(move |_, window, cx| show(&show_id, window, cx)),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }

    fn command(&self, row: &Row, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let surface = cx.theme().popover;
        let tone = tone_for_row(row, cx);
        let key = shortcut(&row.target)
            .and_then(|(a, ctx)| Kbd::binding_for_action(a.as_ref(), ctx, window));
        let toggle_on = row
            .setting_path
            .and_then(|path| irori_settings::search_catalog::toggle_state(path, cx));
        let current_value = row
            .setting_path
            .and_then(|path| irori_settings::search_catalog::current_value_preview(path, cx));
        let is_nav = row.setting_path.is_some()
            || matches!(
                row.target,
                PaletteTarget::Route(_)
                    | PaletteTarget::OpenAddons
                    | PaletteTarget::StoresTab(_)
                    | PaletteTarget::BrowseMods(_)
                    | PaletteTarget::Category(_)
                    | PaletteTarget::View(_)
                    | PaletteTarget::OpenStore(_)
            );
        let cta_label = if row.setting_path.is_some() {
            t("shell.palette.preview.open_settings")
        } else if is_nav {
            t("shell.palette.footer.open")
        } else {
            t("shell.palette.footer.run")
        };
        let target = row.target.clone();
        let run_cb = self.run_target.clone();

        v_flex()
            .flex_1()
            .min_h_0()
            .p_4()
            .gap_3()
            .when_some(row.entry.icon, |pane, icon| {
                pane.child(icon_halo(icon, tone, 2.5, cx))
            })
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .font_semibold()
                            .text_sm()
                            .line_clamp(3)
                            .child(row.entry.label.clone()),
                    )
                    .when_some(row.detail.clone(), |col, breadcrumb| {
                        col.child(div().self_start().child(Pill::neutral(breadcrumb)))
                    }),
            )
            .when_some(row.help.clone(), |pane, help| {
                pane.child(div().text_xs().text_color(c.muted).child(help))
            })
            .when_some(row.setting_path.zip(toggle_on), |pane, (path, is_on)| {
                let state_text = current_value.clone().unwrap_or_default();
                let (bg, bd, status_col) = if is_on {
                    (
                        c.success.opacity(0.12),
                        c.success.opacity(0.35),
                        irori_ui::style::legible(c.success, &[surface], 4.5, cx),
                    )
                } else {
                    (c.secondary.opacity(0.45), c.hairline, c.muted)
                };
                pane.child(
                    h_flex()
                        .w_full()
                        .px_3()
                        .py_2()
                        .rounded_full()
                        .bg(bg)
                        .border_1()
                        .border_color(bd)
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(status_col)
                                .child(state_text),
                        )
                        .child(
                            Switch::new("palette-preview-toggle")
                                .small()
                                .checked(is_on)
                                .on_change(move |_, window, cx| {
                                    irori_settings::search_catalog::toggle_app_setting(
                                        path, window, cx,
                                    );
                                }),
                        ),
                )
            })
            .when(toggle_on.is_none(), |pane| {
                pane.when_some(current_value, |pane, value| {
                    let label = t_args(
                        "shell.palette.preview_current_value",
                        &[("value", value.as_ref())],
                    );
                    pane.child(
                        div()
                            .self_start()
                            .child(Pill::tonal(label, PillTone::Info).mono()),
                    )
                })
            })
            .when_some(row.status_pill.clone(), |pane, (label, pill_tone)| {
                pane.child(div().self_start().child(Pill::tonal(label, pill_tone)))
            })
            .when_some(row.badge_count.filter(|&n| n > 0), |pane, count| {
                let label = t_args(
                    "shell.palette.preview.games_count",
                    &[("count", &count.to_string())],
                );
                pane.child(div().self_start().child(Pill::neutral(label).mono()))
            })
            .when_some(key, |pane, key| {
                pane.child(
                    neutral_pill(&c)
                        .w_full()
                        .justify_between()
                        .px_2p5()
                        .py_1p5()
                        .text_color(c.muted)
                        .child(t("shell.palette.preview_shortcut"))
                        .child(key),
                )
            })
            .child(div().mt_auto().pt_2().child({
                let btn = Button::new("palette-preview-run")
                    .w_full()
                    .small()
                    .rounded_full()
                    .label(cta_label)
                    .on_click(move |_, window, cx| run_cb(target.clone(), window, cx));
                if toggle_on.is_some() {
                    btn.outline().icon(IconName::Settings)
                } else if is_nav {
                    btn.primary().icon(IconName::ExternalLink)
                } else {
                    btn.primary().icon(IconName::Play)
                }
            }))
            .into_any_element()
    }
}

impl Render for PreviewPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.row.clone() {
            Some(row) if row.previewed_game().is_some() => self.game(&row, cx),
            Some(row) => self.command(&row, window, cx),
            None => div().flex_1().into_any_element(),
        };
        v_flex()
            .w(rems(15.5))
            .flex_shrink_0()
            .min_h_0()
            .border_l_1()
            .border_color(irori_ui::surface::hairline_color(cx))
            .child(content)
    }
}
