//! The Copies card beside the details, for a game owned on several stores
//! (or several editions combined into one entry): each copy with what tells
//! it apart, its own time played, Play or Install, and which one the entry
//! plays by default; the time of every copy added up at the bottom.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement, SharedString, Styled,
    div,
};
use irori_core::{GameId, GameInfo};
use irori_ui::copies::{CopyAction, CopyLabel};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::GamePage;
use crate::i18n::playtime_label;

/// Each copy's own minutes, in the copies' order, and their sum.
pub(super) fn minutes(copies: &[GameId], minutes_of: impl Fn(&GameId) -> u64) -> (Vec<u64>, u64) {
    let each: Vec<u64> = copies.iter().map(minutes_of).collect();
    let total = each.iter().sum();
    (each, total)
}

impl GamePage {
    /// The store the page's game is from or, for an entry of several stores'
    /// copies, a switch between them: picking another copy opens its page
    /// (where Play, Install and the rest act on it) and remembers it as the
    /// entry's default copy.
    pub(super) fn render_store_line(&self, store: &str, cx: &mut Context<Self>) -> AnyElement {
        let ink = self.ink;
        // Each copy says what tells it apart: its store, its own title, a
        // ROM's emulator and file.
        let copies = irori_ui::copies::labelled(&self.id, cx);
        if copies.len() < 2 {
            return super::caption(store.to_string(), ink.muted).into_any_element();
        }
        let group: Vec<GameId> = copies.iter().map(|(c, _)| c.id()).collect();
        h_flex()
            .gap_1()
            .flex_wrap()
            .children(copies.into_iter().map(|(copy, label)| {
                let id = copy.id();
                let group = group.clone();
                let current = id == self.id;
                let text = label.text();
                let selector = format!("game-copy-{}", id.key());
                Button::new(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .xsmall()
                    .when(current, |b| b.outline())
                    .when(!current, |b| b.ghost())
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
        let ink = self.ink;
        let theme = cx.theme();
        let viewer = irori_ui::models::viewer_mode(cx);
        let default = ids.first().cloned();
        let rows = copies.into_iter().enumerate().map(|(i, (copy, label))| {
            let id = copy.id();
            let current = id == self.id;
            let is_default = default.as_ref() == Some(&id);
            // The page's own primary action plays or installs this copy.
            let action = (!current && !viewer)
                .then(|| irori_ui::copies::copy_action(&copy, busy[i]))
                .flatten();
            let text: SharedString = label.text().into();
            let star = {
                let (id, group) = (id.clone(), ids.clone());
                Button::new(("copy-default", i))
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
                            irori_ui::copies::make_default(id.clone(), group.clone(), cx)
                        }
                    })
            };
            let name = {
                let id = id.clone();
                Button::new(("copy-open", i))
                    .ghost()
                    .xsmall()
                    .when(current, |b| b.selected(true))
                    .label(text.clone())
                    .tooltip(irori_ui::copies::open_label(&text))
                    .on_click(move |_, _, cx| {
                        if !current {
                            irori_ui::navigate(irori_ui::Route::Game(id.clone()), cx)
                        }
                    })
            };
            let run = action.map(|action| {
                let id = id.clone();
                Button::new(("copy-run", i))
                    .xsmall()
                    .outline()
                    .icon(match action {
                        CopyAction::Play => IconName::Play,
                        CopyAction::Install => IconName::Download,
                    })
                    .tooltip(irori_ui::copies::action_label(action, &label))
                    .on_click(move |_, window, cx| {
                        irori_ui::copies::run_action(action, id.clone(), window, cx)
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
                            div()
                                .pl_2()
                                .text_xs()
                                .text_color(ink.panel_muted)
                                .truncate()
                                .child(playtime_label(each[i], each[i] > 0)),
                        ),
                )
                .children(run)
        });
        Some(
            v_flex()
                .id("game-copies")
                .w_full()
                .px_4()
                .pt_3()
                .pb_2()
                .gap_1()
                .rounded(theme.radius_lg)
                .bg(ink.panel)
                .border_1()
                .border_color(theme.border)
                .child(div().pb_1().child(super::section_title(
                    irori_ui::copies::title_label(),
                    ink.text,
                )))
                .children(rows)
                .child(
                    h_flex()
                        .w_full()
                        .pt_2()
                        .mt_1()
                        .gap_2()
                        .justify_between()
                        .border_t_1()
                        .border_color(theme.border)
                        .text_sm()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(ink.panel_muted)
                                .child(t("game.copies.total")),
                        )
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
}

impl GamePage {
    /// Games that may be other copies of this one (linked to the same Steam
    /// app, left apart), each with Link and Keep apart.
    pub(super) fn render_possible_copies(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.possible_copies.is_empty() {
            return None;
        }
        let ink = self.ink;
        let theme = cx.theme();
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
            let link = {
                let mut ids = group.clone();
                ids.push(id.clone());
                Button::new(("possible-copy-link", i))
                    .xsmall()
                    .outline()
                    .icon(IconName::Link)
                    .label(t("game.copies.link"))
                    .tooltip(t_args("game.copies.link_tooltip", &[("copy", &label)]))
                    .on_click(move |_, _, cx| irori_ui::copies::combine(ids.clone(), cx))
            };
            let apart = {
                let id = id.clone();
                Button::new(("possible-copy-apart", i))
                    .xsmall()
                    .ghost()
                    .icon(IconName::X)
                    .tooltip(t("game.copies.keep_apart"))
                    .on_click(move |_, _, cx| {
                        irori_ui::copies::separate(id.clone(), vec![id.clone()], cx)
                    })
            };
            let open = {
                let id = id.clone();
                Button::new(("possible-copy-open", i))
                    .ghost()
                    .xsmall()
                    .label(label.clone())
                    .tooltip(irori_ui::copies::open_label(&label))
                    .on_click(move |_, _, cx| {
                        irori_ui::navigate(irori_ui::Route::Game(id.clone()), cx)
                    })
            };
            h_flex()
                .w_full()
                .gap_1()
                .child(div().flex_1().min_w_0().child(open))
                .child(link)
                .child(apart)
        });
        Some(
            v_flex()
                .id("game-possible-copies")
                .w_full()
                .px_4()
                .pt_3()
                .pb_2()
                .gap_1()
                .rounded(theme.radius_lg)
                .bg(ink.panel)
                .border_1()
                .border_color(theme.border)
                .child(super::section_title(t("game.copies.possible"), ink.text))
                .child(
                    div()
                        .pb_1()
                        .text_xs()
                        .text_color(ink.panel_muted)
                        .child(t("game.copies.possible_help")),
                )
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
