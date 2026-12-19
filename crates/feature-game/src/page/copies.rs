//! The Copies card beside the details, for a game owned on several stores
//! (or several editions combined into one entry).

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Selectable as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement, ParentElement,
    SharedString, Stateful, Styled, div,
};
use irori_core::{GameId, GameInfo};
use irori_ui::copies::{CopyAction, CopyLabel};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::theme::UiColors;

use super::GamePage;
use super::ui::{between_row, trunc_sm, trunc_xs, xs};
use crate::i18n::playtime_label;

/// Each copy's own minutes, in the copies' order, and their sum.
pub(super) fn minutes(copies: &[GameId], minutes_of: impl Fn(&GameId) -> u64) -> (Vec<u64>, u64) {
    let each: Vec<u64> = copies.iter().map(minutes_of).collect();
    let total = each.iter().sum();
    (each, total)
}

fn copy_open_btn(
    id: (&'static str, usize),
    game_id: GameId,
    label: SharedString,
    current: bool,
) -> Button {
    Button::new(id)
        .ghost()
        .xsmall()
        .when(current, |b| b.selected(true))
        .label(label.clone())
        .tooltip(irori_ui::copies::open_label(&label))
        .on_click(move |_, _, cx| {
            if !current {
                irori_ui::navigate(irori_ui::Route::Game(game_id.clone()), cx)
            }
        })
}

impl GamePage {
    fn copies_card(&self, id: &'static str, cx: &App) -> Stateful<Div> {
        super::panel(self.ink.panel, cx)
            .id(id)
            .px_4()
            .pt_3()
            .pb_2()
            .gap_1()
            .border_color(UiColors::of(cx).border)
    }

    /// Store switcher when multiple copies exist, or plain caption otherwise.
    pub(super) fn render_store_line(&self, store: &str, cx: &mut Context<Self>) -> AnyElement {
        let copies = irori_ui::copies::labelled(&self.id, cx);
        if copies.len() < 2 {
            return super::caption(store.to_string(), self.ink.muted).into_any_element();
        }
        let group: Vec<GameId> = copies.iter().map(|(c, _)| c.id()).collect();
        h_flex()
            .gap_1()
            .flex_wrap()
            .children(copies.into_iter().map(|(copy, label)| {
                let (id, group) = (copy.id(), group.clone());
                let current = id == self.id;
                let text = label.text();
                let selector = format!("game-copy-{}", id.key());
                Button::new(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .xsmall()
                    .when_else(current, |b| b.outline(), |b| b.ghost())
                    .selected(current)
                    .when(copy.is_installed, |b| b.icon(IconName::HardDrive))
                    .label(text.clone())
                    .when(!current, |b| b.tooltip(irori_ui::copies::open_label(&text)))
                    .on_click(move |_, _, cx| {
                        if !current {
                            irori_ui::copies::make_default(id.clone(), group.clone(), cx);
                            irori_ui::navigate(irori_ui::Route::Game(id.clone()), cx);
                        }
                    })
            }))
            .into_any_element()
    }

    /// The card, for an entry of two or more copies.
    pub(super) fn render_copies(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let copies: Vec<(Arc<GameInfo>, CopyLabel)> = irori_ui::copies::labelled(&self.id, cx);
        if copies.len() < 2 {
            return None;
        }
        let ids: Vec<GameId> = copies.iter().map(|(c, _)| c.id()).collect();
        let (each, total) = {
            let library = models(cx).library.read(cx);
            minutes(&ids, |id| library.playtime_minutes(id))
        };
        let statuses = models(cx).statuses.read(cx);
        let busy: Vec<bool> = ids
            .iter()
            .map(|id| {
                statuses
                    .kind(id)
                    .is_some_and(irori_core::StatusKind::is_busy)
            })
            .collect();
        let (ink, c) = (self.ink, UiColors::of(cx));
        let default = ids.first().cloned();
        let rows = copies.into_iter().enumerate().map(|(i, (copy, label))| {
            let id = copy.id();
            let current = id == self.id;
            let is_default = default.as_ref() == Some(&id);
            let action = (!current)
                .then(|| irori_ui::copies::copy_action(&copy, busy[i]))
                .flatten();
            let (star_id, group) = (id.clone(), ids.clone());
            let star = Button::new(("copy-default", i))
                .ghost()
                .xsmall()
                .icon(if is_default {
                    IconName::StarFill
                } else {
                    IconName::Star
                })
                .tooltip(if is_default {
                    t("game.copies.is_default")
                } else {
                    irori_ui::copies::make_default_label()
                })
                .on_click(move |_, _, cx| {
                    if !is_default {
                        irori_ui::copies::make_default(star_id.clone(), group.clone(), cx)
                    }
                });
            let name = copy_open_btn(("copy-open", i), id.clone(), label.text().into(), current);
            let run = action.map(|action| {
                let run_id = id.clone();
                Button::new(("copy-run", i))
                    .xsmall()
                    .outline()
                    .icon(match action {
                        CopyAction::Play => IconName::Play,
                        CopyAction::Install => IconName::Download,
                    })
                    .tooltip(irori_ui::copies::action_label(action, &label))
                    .on_click(move |_, window, cx| {
                        irori_ui::copies::run_action(action, run_id.clone(), window, cx)
                    })
            });
            h_flex()
                .w_full()
                .gap_1()
                .child(star)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .items_start()
                        .child(div().max_w_full().min_w_0().child(name))
                        .child(
                            trunc_xs(playtime_label(each[i], each[i] > 0), ink.panel_muted).pl_2(),
                        ),
                )
                .children(run)
        });
        Some(
            self.copies_card("game-copies", cx)
                .child(div().pb_1().child(super::section_title(
                    irori_ui::copies::title_label(),
                    ink.text,
                )))
                .children(rows)
                .child(
                    between_row()
                        .pt_2()
                        .mt_1()
                        .border_t_1()
                        .border_color(c.border)
                        .text_sm()
                        .child(trunc_sm(t("game.copies.total"), ink.panel_muted))
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_semibold()
                                .child(playtime_label(total, total > 0)),
                        ),
                )
                .into_any_element(),
        )
    }

    /// Games that may be other copies of this one, each with Link and Keep apart.
    pub(super) fn render_possible_copies(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.possible_copies.is_empty() {
            return None;
        }
        let ink = self.ink;
        let mut group: Vec<GameId> = irori_ui::copies::of(&self.id, cx)
            .iter()
            .map(|c| c.id())
            .collect();
        if group.is_empty() {
            group.push(self.id.clone());
        }
        let rows = self.possible_copies.iter().enumerate().map(|(i, game)| {
            let id = game.id();
            let label: SharedString =
                format!("{} · {}", game.runner().store_name(), game.title).into();
            let mut ids = group.clone();
            ids.push(id.clone());
            let link = Button::new(("possible-copy-link", i))
                .xsmall()
                .outline()
                .icon(IconName::Link)
                .label(t("game.copies.link"))
                .tooltip(t_args("game.copies.link_tooltip", &[("copy", &label)]))
                .on_click(move |_, _, cx| irori_ui::copies::combine(ids.clone(), cx));
            let apart_id = id.clone();
            let apart = Button::new(("possible-copy-apart", i))
                .xsmall()
                .ghost()
                .icon(IconName::X)
                .tooltip(t("game.copies.keep_apart"))
                .on_click(move |_, _, cx| {
                    irori_ui::copies::separate(apart_id.clone(), vec![apart_id.clone()], cx)
                });
            let open = copy_open_btn(("possible-copy-open", i), id, label, false);
            h_flex()
                .w_full()
                .gap_1()
                .child(div().flex_1().min_w_0().child(open))
                .child(link)
                .child(apart)
        });
        Some(
            self.copies_card("game-possible-copies", cx)
                .child(super::section_title(t("game.copies.possible"), ink.text))
                .child(xs(t("game.copies.possible_help"), ink.panel_muted).pb_1())
                .children(rows)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::Runner;

    #[test]
    fn each_copy_keeps_its_time_and_the_total_adds_them() {
        let ids = [
            GameId::new(Runner::Steam, "1"),
            GameId::new(Runner::Gog, "2"),
            GameId::new(Runner::Legendary, "3"),
        ];
        let (each, total) = minutes(&ids, |id| match id.runner {
            Runner::Steam => 600,
            Runner::Gog => 45,
            _ => 0,
        });
        assert_eq!(each, [600, 45, 0]);
        assert_eq!(total, 645);
    }
}
