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
    Action, AnyElement, App, Context, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div, px, rems,
};
use irori_core::GameId;
use irori_ui::art::LruImageCache;
use irori_ui::components::{ArtBackdrop, GameCover, StoreLogo};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;
use irori_ui::{Route, backend, models};

use super::PaletteTarget;
use super::view::rows::{game_state_tone, icon_halo, tone_for_row};
use super::view::{Row, play_or_resume_target, state_label};
use crate::actions;

/// The command a palette row also has a key for, with the key context it is
/// bound in (`None` for window-level commands in the active focus stack).
pub(super) fn shortcut(target: &PaletteTarget) -> Option<(Box<dyn Action>, Option<&'static str>)> {
    use irori_library::{HiddenMode, LIBRARY_CONTEXT};
    use irori_ui::theme::SizeStep;
    let shell = |action: Box<dyn Action>| (action, None);
    Some(match target {
        PaletteTarget::Route(Route::Library) => shell(Box::new(actions::GoLibrary)),
        PaletteTarget::Route(Route::Downloads) => shell(Box::new(actions::GoDownloads)),
        PaletteTarget::Route(Route::Stores) => shell(Box::new(actions::GoStores)),
        PaletteTarget::Route(Route::Stats) => shell(Box::new(actions::GoStats)),
        PaletteTarget::Route(Route::WineManager) => shell(Box::new(actions::GoWine)),
        PaletteTarget::Route(Route::Emulators) => shell(Box::new(actions::GoEmulators)),
        PaletteTarget::Route(Route::Settings(sec)) if sec.as_ref() == "general" => {
            shell(Box::new(actions::GoSettings))
        }
        PaletteTarget::Route(Route::BigPicture) => shell(Box::new(actions::EnterBigPicture)),
        PaletteTarget::ToggleSidebar => shell(Box::new(actions::ToggleSidebar)),
        PaletteTarget::ToggleFullscreen => shell(Box::new(actions::ToggleFullscreen)),
        PaletteTarget::Refresh => shell(Box::new(actions::RefreshLibrary)),
        PaletteTarget::Random => shell(Box::new(actions::PickRandomGame)),
        PaletteTarget::InterfaceSize(SizeStep::Larger) => shell(Box::new(actions::ZoomIn)),
        PaletteTarget::InterfaceSize(SizeStep::Smaller) => shell(Box::new(actions::ZoomOut)),
        PaletteTarget::InterfaceSize(SizeStep::Reset) => shell(Box::new(actions::ResetZoom)),
        PaletteTarget::Hidden(HiddenMode::Show | HiddenMode::Hide) => (
            Box::new(irori_library::ToggleHiddenGames),
            Some(LIBRARY_CONTEXT),
        ),
        _ => return None,
    })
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
            let key = id.key();
            (
                irori_library::format::playtime(library.playtime_minutes(&id)),
                irori_library::format::last_played(
                    library.last_played(&id),
                    irori_library::format::now(),
                ),
                library.user.effective_status(&key),
                library.is_favourite(&id),
            )
        };
        let kind = models(cx).statuses.read(cx).kind(&id);
        let theme = cx.theme();
        let surface = theme.popover;
        let muted = theme.muted_foreground;
        let border = hairline_color(cx);
        let state_tone = game_state_tone(&game, kind, cx);
        let state_ink = irori_ui::style::legible(state_tone, &[surface], 4.5, cx);
        let status_color = irori_ui::play_status::color(status, cx);
        let status_ink = irori_ui::style::legible(status_color, &[surface], 4.5, cx);
        let time_ink = irori_ui::style::legible(theme.chart_5, &[surface], 4.5, cx);
        let last_ink = irori_ui::style::legible(theme.info, &[surface], 4.5, cx);
        let fav_ink = irori_ui::style::legible(theme.warning, &[surface], 4.5, cx);

        let hero_art = game.hero_art().map(str::to_owned);
        let logo = StoreLogo::of_runner(game.runner()).map(|l| l.icon().xsmall().text_color(muted));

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

        let stat_pill = |icon: IconName, icon_col, text: SharedString| {
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .px_2p5()
                .py_1()
                .rounded_full()
                .bg(theme.secondary.opacity(0.45))
                .border_1()
                .border_color(border)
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
                        .text_xs()
                        .text_color(theme.foreground.opacity(0.9))
                        .child(text),
                )
        };

        let radius_lg = cx.theme().radius_lg;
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
                                        h_flex()
                                            .gap_1()
                                            .items_center()
                                            .px_2()
                                            .py(px(2.))
                                            .rounded_full()
                                            .bg(theme.secondary.opacity(0.45))
                                            .border_1()
                                            .border_color(border)
                                            .text_xs()
                                            .text_color(muted)
                                            .when_some(logo, |r, icon| r.child(icon))
                                            .child(game.runner().store_name()),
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
                            .child(stat_pill(
                                IconName::Clock,
                                time_ink,
                                match playtime {
                                    Some(time) => {
                                        t_args("shell.palette.preview_playtime", &[("time", &time)])
                                    }
                                    None => t("shell.palette.preview_never_played"),
                                },
                            ))
                            .when_some(last, |col, when| {
                                col.child(stat_pill(
                                    IconName::CalendarClock,
                                    last_ink,
                                    t_args("shell.palette.preview_last_played", &[("when", &when)]),
                                ))
                            })
                            .child(stat_pill(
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
                                                let b = backend(cx);
                                                let gid = fav_id.clone();
                                                let next = !favourite;
                                                irori_ui::state::run_infallible(cx, async move {
                                                    b.userdata.set_favourite(&gid, next);
                                                })
                                                .detach();
                                            });
                                        row_el.child(if favourite {
                                            btn.bg(theme.warning.opacity(0.16))
                                                .border_color(theme.warning.opacity(0.55))
                                        } else {
                                            btn
                                        })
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
        let theme = cx.theme();
        let surface = theme.popover;
        let muted = theme.muted_foreground;
        let border = hairline_color(cx);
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
                pane.child(icon_halo(icon, tone, 2.5, true, cx))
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
                        col.child(
                            div()
                                .self_start()
                                .px_2()
                                .py(px(2.))
                                .rounded_full()
                                .bg(theme.secondary.opacity(0.45))
                                .border_1()
                                .border_color(border)
                                .text_xs()
                                .text_color(muted)
                                .child(breadcrumb),
                        )
                    }),
            )
            .when_some(row.help.clone(), |pane, help| {
                pane.child(div().text_xs().text_color(muted).child(help))
            })
            .when_some(row.setting_path.zip(toggle_on), |pane, (path, is_on)| {
                let state_text = current_value.clone().unwrap_or_default();
                let status_col = if is_on {
                    irori_ui::style::legible(theme.success, &[surface], 4.5, cx)
                } else {
                    muted
                };
                pane.child(
                    h_flex()
                        .w_full()
                        .px_3()
                        .py_2()
                        .rounded_full()
                        .bg(if is_on {
                            theme.success.opacity(0.12)
                        } else {
                            theme.secondary.opacity(0.45)
                        })
                        .border_1()
                        .border_color(if is_on {
                            theme.success.opacity(0.35)
                        } else {
                            border
                        })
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
                    let info_ink = irori_ui::style::legible(theme.info, &[surface], 4.5, cx);
                    pane.child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .bg(theme.info.opacity(0.12))
                            .border_1()
                            .border_color(theme.info.opacity(0.32))
                            .text_xs()
                            .font_family(theme.mono_font_family.clone())
                            .text_color(info_ink)
                            .child(t_args(
                                "shell.palette.preview_current_value",
                                &[("value", value.as_ref())],
                            )),
                    )
                })
            })
            .when_some(row.badge_count.filter(|&n| n > 0), |pane, count| {
                pane.child(
                    h_flex()
                        .self_start()
                        .gap_1p5()
                        .items_center()
                        .px_2p5()
                        .py_1()
                        .rounded_full()
                        .bg(theme.secondary.opacity(0.45))
                        .border_1()
                        .border_color(border)
                        .font_family(theme.mono_font_family.clone())
                        .text_xs()
                        .text_color(muted)
                        .child(t_args(
                            "shell.palette.preview.games_count",
                            &[("count", &count.to_string())],
                        )),
                )
            })
            .when_some(key, |pane, key| {
                pane.child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .px_2p5()
                        .py_1p5()
                        .rounded_full()
                        .bg(theme.secondary.opacity(0.45))
                        .border_1()
                        .border_color(border)
                        .text_xs()
                        .text_color(muted)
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
        let border = hairline_color(cx);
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
            .border_color(border)
            .child(content)
    }
}
