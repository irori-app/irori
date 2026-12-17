//! "Edit time played…": set a game's playtime by hand, in hours and
//! minutes, or go back to the time Irori counted. The edit is kept apart
//! from what was counted (`UserData::playtime_adjust`), so sessions played
//! later add to it and sync never counts it twice
//! (`Backend::set_playtime`).

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Sizable as _, Size, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Window, div,
};
use irori_core::GameId;
use irori_ui::components::{CapsuleBtn, Pill, modal_footer};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::i18n::format_playtime;
use crate::ops::{muted_xs, open_entity_modal, title_of};

/// The seconds `hours` and `minutes` (as typed) stand for; `None` when
/// either isn't a whole number or minutes reach an hour.
fn parse(hours: &str, minutes: &str) -> Option<u64> {
    let read = |s: &str| match s.trim() {
        "" => Some(0),
        s => s.parse::<u64>().ok(),
    };
    let (h, m) = (read(hours)?, read(minutes)?);
    (m < 60 && h <= 1_000_000).then_some(h * 3600 + m * 60)
}

/// Open "Edit time played…" for `id`.
pub fn open_playtime_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let title = title_of(&id, cx);
    let library = models(cx).library.read(cx);
    let key = id.key();
    let total = library
        .user
        .playtime
        .get(&key)
        .map_or(0, irori_services::userdata::record_seconds);
    let counted = library.user.counted_seconds(&key);
    let edited = library.user.playtime_adjust.contains_key(&key);
    let dialog = cx.new(|cx| PlaytimeDialog::new(id, total, counted, edited, window, cx));
    let focus = dialog.read(cx).hours.focus_handle(cx);
    open_entity_modal(
        t_args("game.playtime_edit.title", &[("title", &title)]),
        26.0,
        dialog,
        window,
        cx,
    );
    window.defer(cx, move |w, cx| focus.focus(w, cx));
}

struct PlaytimeDialog {
    id: GameId,
    counted: u64,
    edited: bool,
    hours: Entity<InputState>,
    minutes: Entity<InputState>,
    invalid: bool,
    saving: bool,
    _subscriptions: Vec<Subscription>,
}

impl PlaytimeDialog {
    fn new(
        id: GameId,
        total: u64,
        counted: u64,
        edited: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let minutes_total = total / 60;
        let hours = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("0")
                .default_value((minutes_total / 60).to_string())
        });
        let minutes = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("0")
                .default_value((minutes_total % 60).to_string())
        });
        let enter =
            |this: &mut Self, e: &InputEvent, window: &mut Window, cx: &mut Context<Self>| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.save(window, cx);
                }
            };
        let subscriptions = vec![
            cx.subscribe_in(&hours, window, move |this, _, e, window, cx| {
                enter(this, e, window, cx)
            }),
            cx.subscribe_in(&minutes, window, move |this, _, e, window, cx| {
                enter(this, e, window, cx)
            }),
        ];
        Self {
            id,
            counted,
            edited,
            hours,
            minutes,
            invalid: false,
            saving: false,
            _subscriptions: subscriptions,
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hours = self.hours.read(cx).value().to_string();
        let minutes = self.minutes.read(cx).value().to_string();
        match parse(&hours, &minutes) {
            Some(seconds) => self.write(Some(seconds), window, cx),
            None => {
                self.invalid = true;
                cx.notify();
            }
        }
    }

    /// Keep the time (or the counted one, with `None`) off the UI thread,
    /// then close.
    fn write(&mut self, seconds: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.saving = true;
        self.invalid = false;
        cx.notify();
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move {
            let writer = b.clone();
            b.spawn_blocking(move || writer.set_playtime(&id, seconds))
                .await
                .map_err(anyhow::Error::from)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match result {
                    Ok(()) => window.close_dialog(cx),
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}")).title(t("game.playtime_edit.failed")),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for PlaytimeDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = UiColors::of(cx);
        let counted = format_playtime(self.counted / 60);
        let field = |input: &Entity<InputState>, unit: &'static str| {
            surface_box(cx)
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .p_3()
                .gap_1p5()
                .child(muted_xs(t(unit), cx).font_semibold())
                .child(Input::new(input).small())
        };
        v_flex()
            .gap_3p5()
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .child(field(&self.hours, "game.playtime_edit.hours"))
                    .child(field(&self.minutes, "game.playtime_edit.minutes")),
            )
            .when(self.invalid, |c| {
                c.child(
                    div()
                        .text_xs()
                        .text_color(colors.danger)
                        .child(t("game.playtime_edit.invalid")),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Pill::neutral(t_args("game.playtime_edit.counted", &[("time", &counted)]))
                            .icon(IconName::Clock),
                    )
                    .when(self.edited, |row| {
                        row.child(CapsuleBtn {
                            icon: Some(IconName::RotateCcw),
                            size: Size::XSmall,
                            disabled: self.saving,
                            on_click: Some(Box::new(
                                cx.listener(|this, _, window, cx| this.write(None, window, cx)),
                            )),
                            ..CapsuleBtn::ghost("playtime-reset", t("game.playtime_edit.reset"))
                        })
                    }),
            )
            .child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(colors.hairline)
                    .child(modal_footer(
                        None,
                        vec![
                            CapsuleBtn {
                                disabled: self.saving,
                                on_click: Some(Box::new(|_, window, cx| window.close_dialog(cx))),
                                ..CapsuleBtn::outline("playtime-cancel", t("game.common.cancel"))
                            }
                            .into_any_element(),
                            CapsuleBtn {
                                icon: Some(IconName::Check),
                                loading: self.saving,
                                on_click: Some(Box::new(
                                    cx.listener(|this, _, window, cx| this.save(window, cx)),
                                )),
                                ..CapsuleBtn::primary("playtime-save", t("game.playtime_edit.save"))
                            }
                            .into_any_element(),
                        ],
                        cx,
                    )),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn hours_and_minutes_read_as_seconds() {
        assert_eq!(parse("12", "30"), Some(12 * 3600 + 30 * 60));
        assert_eq!(parse(" 3 ", ""), Some(3 * 3600));
        assert_eq!(parse("", ""), Some(0));
        assert_eq!(parse("1.5", "0"), None);
        assert_eq!(parse("1", "60"), None);
        assert_eq!(parse("-1", "0"), None);
    }
}
