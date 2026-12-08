//! The body below the header: the screenshot strip across the page, then the
//! tabs (about, achievements, compatibility, requirements, changelog, extras)
//! beside a side column with the details table and the play history.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement,
    SharedString, Styled, Window, div, rems,
};
use irori_core::{GameId, GameInfo};
use irori_ui::components::{CapsuleTab, CapsuleTabs};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::{GamePage, InfoTab};
use irori_ui::rich_text::rich_text;

use crate::dlc;
use crate::i18n::status_label;
use crate::load::{Load, looks_like_html};
use crate::state::{ActionInputs, PrimaryAction, completion_percent};

/// Pages at least this wide (in rem) use the two-column layout.
pub(super) const TWO_COLUMN_REM: f32 = 58.;

/// How the body's columns are arranged for the page's width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layout {
    /// Main content column beside the inspector sidebar.
    Two,
    /// Single column with the inspector below main content.
    Stacked,
}

impl Layout {
    fn for_page(page_rem: f32) -> Self {
        if page_rem >= TWO_COLUMN_REM {
            Layout::Two
        } else {
            Layout::Stacked
        }
    }
}

/// Characters of a changelog shown before "Show full changelog".
const CHANGELOG_EXCERPT_CHARS: usize = 12_000;

/// The start of `text` up to the first heading after `budget` characters, and
/// whether anything was cut. Cutting at a heading keeps entries whole.
pub(super) fn changelog_excerpt(text: &str, budget: usize) -> (&str, bool) {
    if text.len() <= budget {
        return (text, false);
    }
    let html = looks_like_html(text);
    let heading_at = |i: usize| {
        let rest = &text[i..];
        if html {
            let b = rest.as_bytes();
            b.len() > 3
                && b[0] == b'<'
                && (b[1] == b'h' || b[1] == b'H')
                && (b'1'..=b'6').contains(&b[2])
        } else {
            rest.starts_with('#') && (i == 0 || text.as_bytes()[i - 1] == b'\n')
        }
    };
    let cut = text
        .char_indices()
        .map(|(i, _)| i)
        .skip_while(|i| *i < budget)
        .find(|i| heading_at(*i));
    match cut {
        Some(i) => (&text[..i], true),
        None => (text, false),
    }
}

impl GamePage {
    pub(crate) fn tabs(&self, cx: &App) -> Vec<(InfoTab, SharedString)> {
        let mut tabs = vec![(InfoTab::About, t("game.info.tab_about"))];
        if let Some(list) = self.achievements.ready().filter(|a| !a.is_empty()) {
            let unlocked = list.iter().filter(|a| a.is_unlocked()).count();
            tabs.push((
                InfoTab::Achievements,
                t_args(
                    "game.info.tab_achievements",
                    &[(
                        "percent",
                        &completion_percent(unlocked, list.len()).to_string(),
                    )],
                ),
            ));
        }
        let extra = self.extra.ready();
        if self.has_compat() {
            tabs.push((InfoTab::Compatibility, t("game.compat.title")));
        }
        if extra.is_some_and(|e| !e.requirements.is_empty()) {
            tabs.push((InfoTab::Requirements, t("game.info.tab_requirements")));
        }
        if self.has_news_tab(cx) {
            tabs.push((InfoTab::News, t("game.info.tab_news")));
        }
        if extra.is_some_and(|e| e.changelog.as_ref().is_some_and(|c| !c.trim().is_empty())) {
            tabs.push((InfoTab::Changelog, t("game.info.tab_changelog")));
        }
        // GOG offers offline installers and goodies for every game it sells.
        if self.id.runner == irori_core::Runner::Gog {
            tabs.push((InfoTab::Extras, t("game.info.tab_extras")));
        }
        if self.game.as_ref().is_some_and(|g| crate::mods::applies(g)) {
            tabs.push((InfoTab::Mods, t("game.info.tab_mods")));
        }
        tabs
    }

    pub(super) fn render_body(
        &mut self,
        game: &Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tabs = self.tabs(cx);
        if !tabs.iter().any(|(t, _)| *t == self.tab) {
            self.tab = InfoTab::About;
        }
        let selected = tabs.iter().position(|(t, _)| *t == self.tab).unwrap_or(0);
        let kinds: Vec<InfoTab> = tabs.iter().map(|(t, _)| *t).collect();
        let bar = CapsuleTabs::new("game-tabs")
            .selected_index(selected)
            .children(tabs.into_iter().map(|(tab, label)| {
                let icon = match tab {
                    InfoTab::About => IconName::Info,
                    InfoTab::Achievements => IconName::Trophy,
                    InfoTab::Compatibility => IconName::ShieldCheck,
                    InfoTab::Requirements => IconName::Cpu,
                    InfoTab::News => IconName::Megaphone,
                    InfoTab::Changelog => IconName::ScrollText,
                    InfoTab::Extras => IconName::Package,
                    InfoTab::Mods => IconName::Puzzle,
                };
                CapsuleTab::new(label).icon(icon)
            }))
            .on_click(cx.listener(move |this, ix: &usize, window, cx| {
                if let Some(t) = kinds.get(*ix) {
                    this.select_tab(*t, window, cx);
                }
            }));
        let content = match self.tab {
            InfoTab::About => self.render_about(game, window, cx),
            InfoTab::Achievements => self.render_achievements(window, cx),
            InfoTab::Compatibility => self
                .render_compat(cx)
                .unwrap_or_else(|| div().into_any_element()),
            InfoTab::Requirements => self.render_requirements(cx),
            InfoTab::News => self.render_news(game, window, cx),
            InfoTab::Changelog => self.render_changelog(cx),
            InfoTab::Extras => self.render_extras(game, window, cx),
            InfoTab::Mods => self.render_mods(game, window, cx),
        };
        if self.panel == Some(irori_ui::hooks::GamePanel::Focus) {
            return self.render_focus_body(game, bar.into_any_element(), content, window, cx);
        }
        let left_off = self.render_left_off_callout(game, cx);
        let media = self.render_media_card(window, cx);
        let install_setup =
            (!game.runner().is_read_only()).then(|| self.render_install_setup_card(game, cx));
        let details = self.render_details_panel(game, cx);
        let copies = self.render_copies(cx);
        let possible = self.render_possible_copies(cx);
        let timeline = self.render_timeline(window, cx);
        let related = self.render_related(game, window, cx);
        let page = self
            .page_rem(window)
            .unwrap_or(super::PAGE_DEFAULT_WIDTH_REM);
        let layout = Layout::for_page(page);
        let main_rem = super::main_column_rem(page);
        let split_about =
            self.tab == InfoTab::About && main_rem >= super::media::ULTRAWIDE_MAIN_REM;
        let tabs_and_below: AnyElement = if split_about {
            let side_slot: AnyElement = if main_rem >= super::media::SUPERWIDE_MAIN_REM {
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_start()
                    .gap_6()
                    .child(div().flex_1().min_w(rems(22.)).child(timeline))
                    .when_some(related, |row, rel| {
                        row.child(div().flex_1().min_w(rems(22.)).child(rel))
                    })
                    .into_any_element()
            } else {
                v_flex()
                    .flex_1()
                    .min_w(rems(22.))
                    .gap_5()
                    .child(timeline)
                    .children(related)
                    .into_any_element()
            };
            let about_row = h_flex()
                .w_full()
                .items_start()
                .gap_6()
                .child(
                    div()
                        .flex_1()
                        .min_w(rems(26.))
                        .max_w(rems(52.))
                        .child(content),
                )
                .child(side_slot);
            v_flex()
                .w_full()
                .gap_4()
                .child(bar)
                .child(about_row)
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_5()
                .child(v_flex().w_full().gap_4().child(bar).child(content))
                .child(timeline)
                .children(related)
                .into_any_element()
        };
        let main = v_flex()
            .flex_1()
            .min_w_0()
            .w_full()
            .gap_5()
            .children(left_off)
            .children(media)
            .child(tabs_and_below);
        let side = v_flex()
            .gap_4()
            .children(install_setup)
            .child(details)
            .children(copies)
            .children(possible)
            .children(self.overlay.clone());
        let side_w = super::side_column_rem(page);
        let body = match layout {
            Layout::Two => div()
                .w_full()
                .flex()
                .flex_row()
                .items_start()
                .gap_6()
                .child(main)
                .child(side.w(rems(side_w)).flex_shrink_0()),
            Layout::Stacked => div()
                .w_full()
                .flex()
                .flex_col()
                .items_start()
                .gap_6()
                .child(main)
                .child(side.w_full()),
        };
        let has_hints = irori_ui::controller_hint::current(cx).active && self.panel.is_none();
        let pad_x = super::page_pad_x_rem(page);
        div()
            .id("game-body")
            .w_full()
            .flex_shrink_0()
            .px(rems(pad_x))
            .pt_5()
            .when_else(has_hints, |d| d.pb_16(), |d| d.pb_8())
            .child(body)
            .into_any_element()
    }

    fn render_about(
        &mut self,
        game: &Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let description = match &self.extra {
            Load::Ready(e) => e
                .description
                .clone()
                .or_else(|| e.short_description.clone())
                .or_else(|| game.description.clone()),
            _ => game.description.clone(),
        }
        .filter(|d| !d.trim().is_empty());
        let body: AnyElement = match (&self.extra, description) {
            (_, Some(text)) => rich_text("game-description", &self.id, &text),
            (Load::Loading, None) => v_flex()
                .gap_2()
                .child(Skeleton::new().h_4().w_full())
                .child(Skeleton::new().h_4().w_full())
                .child(Skeleton::new().h_4().w(rems(16.)))
                .into_any_element(),
            (Load::Failed(e), None) => v_flex()
                .gap_2()
                .items_start()
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(t_args(
                            "game.info.store_details_failed",
                            &[("error", e.as_ref())],
                        )),
                )
                .child(
                    Button::new("retry-extra")
                        .small()
                        .outline()
                        .icon(IconName::RefreshCw)
                        .label(t("game.common.retry"))
                        .on_click(cx.listener(|this, _, window, cx| this.load_extra(window, cx))),
                )
                .into_any_element(),
            _ => div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(t("game.info.no_description"))
                .into_any_element(),
        };
        let dlcs = self.render_dlcs(game, window, cx);
        let igdb = self.render_igdb_source(game, cx);
        let vndb = self.render_vndb_source(game, cx);
        v_flex()
            .max_w(rems(52.))
            .gap_6()
            .children(crate::recomp_setup::render_game_page_card(&self.id, cx))
            .child(v_flex().gap_2().child(body).children(igdb).children(vndb))
            .children(dlcs)
            .children(self.render_redmod(game, cx))
            .into_any_element()
    }

    /// While IGDB is on: whether it filled in this page, with "Change
    /// match".
    fn render_igdb_source(&self, game: &Arc<GameInfo>, cx: &Context<Self>) -> Option<AnyElement> {
        if !backend(cx).settings.app().igdb {
            return None;
        }
        let extra = self.extra.ready()?;
        let page = cx.entity().downgrade();
        let (id, title) = (self.id.clone(), game.title.clone());
        let text = if extra.filled_by(irori_extras::igdb::SOURCE_NAME) {
            t("game.igdb.details_from")
        } else {
            t("game.igdb.nothing_added")
        };
        Some(
            h_flex()
                .gap_2()
                .items_center()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(div().min_w_0().truncate().child(text))
                .child(
                    Button::new("igdb-change-match")
                        .ghost()
                        .xsmall()
                        .label(t("game.igdb.change_match"))
                        .on_click(move |_, window, cx| {
                            let page = page.clone();
                            let on_chosen: crate::igdb_match::OnChosen =
                                std::rc::Rc::new(move |window, cx| {
                                    page.update(cx, |this, cx| this.load_extra(window, cx)).ok();
                                });
                            crate::igdb_match::open_igdb_match_dialog(
                                id.clone(),
                                title.clone(),
                                on_chosen,
                                window,
                                cx,
                            );
                        }),
                )
                .into_any_element(),
        )
    }

    /// While VNDB is on: whether it filled in this page, with "Change VNDB
    /// match".
    fn render_vndb_source(&self, game: &Arc<GameInfo>, cx: &Context<Self>) -> Option<AnyElement> {
        if !backend(cx).settings.app().vndb {
            return None;
        }
        let extra = self.extra.ready()?;
        let page = cx.entity().downgrade();
        let (id, title) = (self.id.clone(), game.title.clone());
        let text = if extra.filled_by(irori_extras::vndb::SOURCE_NAME) {
            t("game.vndb.details_from")
        } else {
            t("game.vndb.nothing_added")
        };
        Some(
            h_flex()
                .gap_2()
                .items_center()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(div().min_w_0().truncate().child(text))
                .child(
                    Button::new("vndb-change-match")
                        .ghost()
                        .xsmall()
                        .label(t("game.vndb.change_match"))
                        .on_click(move |_, window, cx| {
                            let page = page.clone();
                            let on_chosen: crate::vndb_match::OnChosen =
                                std::rc::Rc::new(move |window, cx| {
                                    page.update(cx, |this, cx| this.load_extra(window, cx)).ok();
                                });
                            crate::vndb_match::open_vndb_match_dialog(
                                id.clone(),
                                title.clone(),
                                on_chosen,
                                window,
                                cx,
                            );
                        }),
                )
                .into_any_element(),
        )
    }

    fn render_mods(
        &mut self,
        game: &Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let panel = match &self.mods {
            Some(panel) => panel.clone(),
            None => {
                let game = game.clone();
                let panel = cx.new(|cx| crate::mods::ModsPanel::new(game, window, cx));
                self.mods = Some(panel.clone());
                panel
            }
        };
        panel.into_any_element()
    }

    /// Entry to REDmod management for Cyberpunk 2077 on GOG.
    fn render_redmod(&self, game: &GameInfo, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !crate::redmod::applies(game, cx) {
            return None;
        }
        let id = self.id.clone();
        Some(
            v_flex()
                .gap_2()
                .child(super::caption("REDmod", self.ink.muted))
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(t("game.info.redmod_description")),
                )
                .child(
                    h_flex().child(
                        Button::new("open-redmod")
                            .small()
                            .outline()
                            .icon(IconName::Puzzle)
                            .label(t("game.info.manage_mods"))
                            .on_click(move |_, window, cx| {
                                crate::redmod::open_redmod_sheet(id.clone(), window, cx)
                            }),
                    ),
                )
                .into_any_element(),
        )
    }

    fn render_dlcs(
        &self,
        game: &Arc<GameInfo>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if game.dlcs.is_empty() {
            return None;
        }
        let m = models(cx);
        let queue = &m.downloads.read(cx).queue;
        let statuses = m.statuses.read(cx);
        let base_inputs = ActionInputs::from_game(game, statuses.kind(&self.id), queue, false);
        let base_idle = PrimaryAction::from_inputs(&base_inputs).is_idle();
        let editable = game.is_installed && dlc::dlcs_editable(game);
        let mut col = v_flex().gap_2().child(super::caption(
            t_args(
                "game.info.dlc_title",
                &[("count", &game.dlcs.len().to_string())],
            ),
            self.ink.muted,
        ));
        if !game.is_installed {
            col = col.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(t("game.info.dlc_choose_on_install")),
            );
        } else if !editable {
            col = col.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(t_args(
                        "game.dlc.not_editable",
                        &[("store", game.runner().store_name())],
                    )),
            );
        }
        for d in &game.dlcs {
            let dlc_id = GameId::new(game.runner(), d.app_name.as_str());
            let busy = statuses.kind(&dlc_id).filter(|k| k.is_busy());
            let queued = queue.active.iter().any(|i| i.id == dlc_id);
            let state: Option<SharedString> = busy
                .map(status_label)
                .or_else(|| queued.then(|| status_label(irori_core::StatusKind::Queued)));
            let base = game.clone();
            let info = d.clone();
            col = col.child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .py_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(d.title.clone()),
                    )
                    .when_some(state, |row, s| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(s),
                        )
                    })
                    .when(editable, |row| {
                        row.child(
                            Switch::new(SharedString::from(format!("dlc-toggle-{}", d.app_name)))
                                .checked(d.is_installed)
                                .accessibility_label(t_args(
                                    "game.info.dlc_install_toggle",
                                    &[("title", &d.title)],
                                ))
                                .disabled(
                                    !base_idle
                                        || busy.is_some()
                                        || queued
                                        || !d.owned && !d.is_installed,
                                )
                                .on_change(move |on: &bool, window, cx| {
                                    dlc::toggle_dlc(&base, &info, *on, window, cx)
                                }),
                        )
                    })
                    .when(!editable, |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(if d.is_installed {
                                    t("game.info.dlc_installed")
                                } else if d.owned {
                                    t("game.info.dlc_owned")
                                } else {
                                    SharedString::default()
                                }),
                        )
                    }),
            );
        }
        Some(col.into_any_element())
    }

    fn render_requirements(&self, cx: &App) -> AnyElement {
        let Some(extra) = self.extra.ready() else {
            return div().into_any_element();
        };
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let header = h_flex()
            .w_full()
            .gap_4()
            .pb_2()
            .border_b_1()
            .border_color(border)
            .text_xs()
            .font_semibold()
            .text_color(muted)
            .child(div().w(rems(8.)).flex_shrink_0())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(t("game.info.requirements_minimum")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(t("game.info.requirements_recommended")),
            );
        v_flex()
            .gap_2()
            .children(self.render_pc_check(cx))
            .child(header)
            .children(extra.requirements.iter().map(|r| {
                h_flex()
                    .w_full()
                    .gap_4()
                    .items_start()
                    .text_sm()
                    .child(
                        div()
                            .w(rems(8.))
                            .flex_shrink_0()
                            .text_color(muted)
                            .child(r.title.clone()),
                    )
                    .child(div().flex_1().min_w_0().child(r.minimum.clone()))
                    .child(div().flex_1().min_w_0().child(r.recommended.clone()))
            }))
            .into_any_element()
    }

    fn render_changelog(&self, cx: &mut Context<Self>) -> AnyElement {
        let text = self
            .extra
            .ready()
            .and_then(|e| e.changelog.clone())
            .unwrap_or_default();
        // Long changelogs (GOG keeps a game's whole history) are slow to lay out,
        // so the latest entries come first and the rest on request.
        let (shown, cut) = if self.changelog_expanded {
            (text.as_str(), false)
        } else {
            changelog_excerpt(&text, CHANGELOG_EXCERPT_CHARS)
        };
        v_flex()
            .max_w(rems(48.))
            .gap_4()
            .items_start()
            .child(rich_text(
                if cut {
                    "game-changelog-latest"
                } else {
                    "game-changelog"
                },
                &self.id,
                shown,
            ))
            .when(cut, |col| {
                col.child(
                    Button::new("changelog-show-all")
                        .outline()
                        .label(t("game.info.changelog_show_all"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.changelog_expanded = true;
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Layout, changelog_excerpt};

    #[test]
    fn columns_follow_the_page_width() {
        assert_eq!(Layout::for_page(120.), Layout::Two);
        assert_eq!(Layout::for_page(58.), Layout::Two);
        assert_eq!(Layout::for_page(57.9), Layout::Stacked);
        assert_eq!(Layout::for_page(30.), Layout::Stacked);
    }

    #[test]
    fn responsive_bands_scale_padding_inspector_and_main_width() {
        assert_eq!(crate::page::page_pad_x_rem(40.), 1.0);
        assert_eq!(crate::page::page_pad_x_rem(92.), 2.0);
        assert_eq!(crate::page::page_pad_x_rem(128.), 2.5);
        assert_eq!(crate::page::page_pad_x_rem(177.), 3.0);

        assert_eq!(crate::page::side_column_rem(62.), 20.5);
        assert_eq!(crate::page::side_column_rem(92.), 22.5);
        assert_eq!(crate::page::side_column_rem(128.), 25.5);
        assert_eq!(crate::page::side_column_rem(177.), 28.5);

        assert!(crate::page::main_column_rem(62.) < 50.);
        assert!(crate::page::main_column_rem(93.) >= 50.);
        assert!(crate::page::main_column_rem(128.) >= crate::page::media::ULTRAWIDE_MAIN_REM);
        assert!(crate::page::main_column_rem(177.) >= crate::page::media::SUPERWIDE_MAIN_REM);
    }

    #[test]
    fn changelog_excerpt_cuts_at_a_heading() {
        let html = "<h4>2.0</h4><p>aaaa</p><h4>1.9</h4><p>bbbb</p><h4>1.8</h4>";
        assert_eq!(changelog_excerpt(html, 1000), (html, false));
        assert_eq!(
            changelog_excerpt(html, 10),
            ("<h4>2.0</h4><p>aaaa</p>", true)
        );
        let md = "# 2.0\nfixes\n# 1.9\nmore";
        assert_eq!(changelog_excerpt(md, 3), ("# 2.0\nfixes\n", true));
        assert!(!changelog_excerpt("no headings at all here", 3).1);
    }
}
