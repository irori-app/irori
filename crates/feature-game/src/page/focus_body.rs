//! The game body, shared by the page and Focus mode (`GamePanel::Focus`), in
//! two columns that each flow on their own. The main column holds the About
//! card, the card row (Playtime, Achievements, HowLongToBeat), the
//! screenshots filmstrip with its expandable trailer, the tab bar over its
//! content, play history and related games; the inspector beside it holds
//! Details, Installation & setup and News.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, point, px, rems,
};
use irori_core::{GameInfo, util::unix_now};
use irori_ui::components::{ArtImage, art_image};
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::theme::UiColors;

use super::kpi::{hltb_kpi_body, hltb_status_text};
use super::ui::{ghost_icon_btn, pill_shell, sm, trunc_xs};
use super::{GamePage, InfoTab};
use crate::detail_rows::DetailRow;
use crate::i18n::playtime_label;
use crate::load::format_day;
use crate::ops;
use crate::state::completion_percent;

mod parts;
pub(super) use irori_ui::components::overview::CAPSULE_ROW_REM;
use irori_ui::components::overview::{Tracks, card, card_header, card_value, mini_capsule};
pub(super) use parts::{ach_pct_pill, copy_path_button, header_pill};
use parts::{path_pill, scummvm_target_pill};
const HLTB_LABELS_MIN_REM: f32 = 21.0;

impl GamePage {
    /// Select `tab` and scroll back to the top so the top capsule bar and tab
    /// content are immediately visible.
    pub(super) fn jump_to_tab(
        &mut self,
        tab: InfoTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_tab(tab, window, cx);
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.sticky = self.sticky_wanted();
        cx.notify();
    }

    pub(super) fn extension_group(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let widgets = self.render_ext_slots(cx);
        self.section_group(widgets)
    }
    pub(super) fn section_group(&self, widgets: Vec<AnyElement>) -> Option<AnyElement> {
        (!widgets.is_empty()).then(|| {
            v_flex()
                .id("game-extra-sections")
                .debug_selector(|| "game-extra-sections".into())
                .track_focus(&self.slot_focus)
                .w_full()
                .gap_4()
                .children(widgets)
                .into_any_element()
        })
    }

    /// The Overview body beneath the Hero banner and top tabs, shared by the
    /// full page and Focus mode.
    pub(super) fn render_focus_body(
        &mut self,
        game: &Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
        moved: &[irori_ui::pack_theme::scenes::Widget],
    ) -> AnyElement {
        use irori_ui::pack_theme::scenes::Widget;
        let page = self
            .page_rem(window)
            .unwrap_or(super::PAGE_DEFAULT_WIDTH_REM);
        let mut tracks = Tracks::new(
            page,
            super::page_pad_x_rem(page),
            super::side_column_rem(page),
        );
        if let Some(layout) = self.layout {
            let (wide, side) = layout.tracks(page);
            tracks.inspector = (wide && self.header_rem.is_none()).then_some(side);
        }
        let (bento, card_cols) = self.render_focus_bento(game, tracks, cx);
        let is_focus = self.panel == Some(super::GamePanel::Focus);
        let left_off = self.render_left_off_callout(game, cx);

        let timeline = (!is_focus && !moved.contains(&Widget::PlayHistory))
            .then(|| self.render_timeline(game, window, cx));
        let related = (!moved.contains(&Widget::Related))
            .then(|| self.render_related(game, window, cx))
            .flatten();
        let details =
            (!moved.contains(&Widget::DetailsPanel)).then(|| self.render_details_panel(game, cx));
        let focus_news = (!self.has_news_tab(cx))
            .then(|| self.render_focus_news_card(window, cx))
            .flatten();
        let copies = self.render_copies(cx);
        let possible = self.render_possible_copies(cx);
        let install_setup =
            (!game.runner().is_read_only()).then(|| self.render_install_setup_card(game, cx));

        let mut main = v_flex().w_full().gap_5().children(left_off).child(bento);
        let qf = irori_ui::hooks::addons::named_badge(&self.id, "__game_fields__:quick_facts", cx);
        if !qf.is_empty() {
            main = main.child(super::panel(self.ink.panel, cx).px_4().py_2().children(qf));
        }
        if self.scene_rem.is_some() {
            if !moved.contains(&Widget::AboutCard) {
                main = main.children(self.render_about_card(game, window, cx));
            }
        } else if let Some(layout) = self.layout {
            use super::Block;
            for region in layout.regions.iter().filter(|r| !r.hidden) {
                main = match region.block {
                    Block::Information => main.children(self.render_about_card(game, window, cx)),
                    Block::Media => main.children(self.render_focus_screenshots_strip(
                        card_cols * 2,
                        window,
                        cx,
                    )),
                    Block::Achievements
                        if self.achievements.ready().is_some_and(|a| !a.is_empty()) =>
                    {
                        main.child(self.render_bento_achievements(cx))
                    }
                    Block::Extensions if self.has_ext_slots() => {
                        main.children(self.extension_group(cx))
                    }
                    _ => main,
                };
            }
        } else {
            main = main
                .children(self.render_about_card(game, window, cx))
                .children(self.render_focus_screenshots_strip(card_cols * 2, window, cx));
        }
        let main = main.children(timeline).children(related);
        let mut inspector = v_flex().w_full().gap_4();
        inspector = if game.is_installed {
            inspector.children(install_setup).children(details)
        } else {
            inspector.children(details).children(install_setup)
        };
        let inspector = inspector
            .children(focus_news)
            .children(copies)
            .children(possible)
            .children(self.overlay.clone());
        let hints = irori_ui::controller_hint::current(cx).active && self.panel.is_none();
        tracks.body(main.into_any_element(), inspector.into_any_element(), hints)
    }

    /// The card row: Playtime, Achievements and HowLongToBeat, atop the main
    /// column. Returns the row and its column count.
    fn render_focus_bento(
        &self,
        game: &Arc<GameInfo>,
        tracks: Tracks,
        cx: &mut Context<Self>,
    ) -> (AnyElement, usize) {
        let show_ach = self.layout.is_none()
            && self.scene_rem.is_none()
            && self.achievements.ready().is_some_and(|a| !a.is_empty());
        let show_hltb =
            DetailRow::HowLongToBeat.shown_in(&crate::detail_rows::effective_hidden(&self.id, cx));
        let count = 1 + usize::from(show_ach) + usize::from(show_hltb);
        let cols = tracks.columns(count);
        let hltb_w = tracks.last_width(count);
        let cards: Vec<AnyElement> = [
            Some(self.render_bento_playtime(cx)),
            show_ach.then(|| self.render_bento_achievements(cx)),
            show_hltb.then(|| self.render_bento_hltb(game, hltb_w, cx)),
        ]
        .into_iter()
        .flatten()
        .collect();
        (tracks.grid(cards), cols)
    }

    fn render_bento_playtime(&self, cx: &mut Context<Self>) -> AnyElement {
        let (pm, tx) = (self.ink.panel_muted, self.ink.text);
        let rec = models(cx)
            .library
            .read(cx)
            .user
            .playtime
            .get(&self.id.key())
            .cloned();
        let mins = rec.as_ref().map_or(0, |r| r.total_minutes);
        let played = rec.as_ref().is_some_and(|r| r.last_played.is_some()) || mins > 0;
        let now = unix_now() as i64;
        let last_played: SharedString = rec
            .as_ref()
            .and_then(|r| r.last_played.as_deref())
            .map(|d| SharedString::from(format_day(d, now)))
            .unwrap_or_else(|| SharedString::from("—"));
        let sessions = self
            .timeline
            .data
            .ready()
            .map_or(0, |tl| tl.played)
            .to_string();

        let pt_id = self.id.clone();
        let edit = ghost_icon_btn(
            "bento-edit-playtime",
            IconName::Pencil,
            t("game.menu.edit_playtime"),
        )
        .on_click(move |_, w, cx| {
            crate::playtime_edit::open_playtime_dialog(pt_id.clone(), w, cx);
        });

        let capsules = h_flex()
            .w_full()
            .flex_wrap()
            .gap_1p5()
            .child(mini_capsule(
                last_played,
                t("game.info.last_played"),
                pm,
                tx,
                cx,
            ))
            .child(mini_capsule(
                sessions.into(),
                t("game.panel.sessions"),
                pm,
                tx,
                cx,
            ));
        let primary = UiColors::of(cx).primary;
        card(
            super::panel(self.ink.panel, cx),
            card_header(
                t("game.info.playtime"),
                Some((IconName::Clock, primary)),
                [edit.into_any_element()],
                pm,
                cx,
            ),
            card_value(playtime_label(mins, played), tx, cx),
            capsules.into_any_element(),
        )
        .id("focus-bento-playtime")
        .debug_selector(|| "focus-bento-playtime".into())
        .into_any_element()
    }

    /// Compact achievement preview row for Bento & Drawer footers: shows the
    /// latest unlocked achievement (`2.1rem` icon + name + `+{extra}` pill),
    /// or the most likely next achievement (`Up next`) when none are unlocked.
    pub(super) fn render_achievement_highlight_row(
        &self,
        items: &[irori_core::Achievement],
        done: usize,
        id_prefix: &'static str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (pm, tx) = (self.ink.panel_muted, self.ink.text);
        let c = UiColors::of(cx);
        let (row_ix, ach, locked, pill_text) = if done > 0 {
            let latest = super::achievements::latest_unlocked(items)?;
            let extra = done.saturating_sub(1);
            (
                0usize,
                latest,
                false,
                (extra > 0).then(|| SharedString::from(format!("+{extra}"))),
            )
        } else {
            let next = super::achievements::next_up_achievement(items)?;
            (
                1usize,
                next,
                true,
                (next.rarity > 0.0).then(|| SharedString::from(format!("{:.1}%", next.rarity))),
            )
        };
        let img_url = if locked && !ach.image_locked.is_empty() {
            ach.image_locked.as_str()
        } else {
            ach.image_unlocked.as_str()
        };
        let icon_el: AnyElement = (!img_url.is_empty())
            .then(|| match art_image(img_url, 96, true, cx) {
                ArtImage::Ready(img) => Some(
                    img.image_cache(&self.image_cache)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .when(locked, |i| i.opacity(0.65))
                        .into_any_element(),
                ),
                _ => None,
            })
            .flatten()
            .unwrap_or_else(|| {
                Icon::new(if locked {
                    IconName::Lock
                } else {
                    IconName::Trophy
                })
                .small()
                .text_color(if locked { pm } else { c.primary })
                .into_any_element()
            });
        let tile = div()
            .flex()
            .items_center()
            .justify_center()
            .relative()
            .size(rems(2.1))
            .flex_shrink_0()
            .rounded(rems(0.45))
            .overflow_hidden()
            .bg(c.secondary)
            .border_1()
            .border_color(c.hairline)
            .child(icon_el)
            .when(locked, |d| {
                d.child(
                    pill_shell(c.bg.opacity(0.9), c.hairline)
                        .absolute()
                        .bottom(px(1.))
                        .right(px(1.))
                        .size(rems(0.85))
                        .justify_center()
                        .child(Icon::new(IconName::Lock).size(rems(0.5)).text_color(pm)),
                )
            });
        let name_el = trunc_xs(ach.name.clone(), tx).font_semibold();
        let label_el: AnyElement = if locked {
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    trunc_xs(t("game.achievements.up_next"), pm)
                        .text_size(rems(0.65))
                        .font_semibold(),
                )
                .child(name_el)
                .into_any_element()
        } else {
            name_el.flex_1().into_any_element()
        };
        let pill = pill_text.map(|lbl| header_pill(lbl, None, pm, cx));
        Some(
            h_flex()
                .id((id_prefix, row_ix))
                .w_full()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(tile)
                .child(label_el)
                .children(pill)
                .into_any_element(),
        )
    }

    pub(super) fn render_bento_achievements(&self, cx: &mut Context<Self>) -> AnyElement {
        let (pm, tx) = (self.ink.panel_muted, self.ink.text);
        let c = UiColors::of(cx);
        let list = self.achievements.ready().filter(|a| !a.is_empty()).cloned();

        let (pct_pill, center, footer): (AnyElement, AnyElement, Option<AnyElement>) = match list {
            Some(ref items) if irori_core::Achievement::partial_list(items) => {
                let done = items.iter().filter(|a| a.is_unlocked()).count();
                (
                    header_pill(t("game.achievements.unlocked"), None, pm, cx),
                    card_value(done.to_string(), tx, cx).into_any_element(),
                    self.render_achievement_highlight_row(items, done, "bento-ach", cx),
                )
            }
            Some(ref items) => {
                let done = items.iter().filter(|a| a.is_unlocked()).count();
                let pct = completion_percent(done, items.len());
                let center = v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(card_value(format!("{done} / {}", items.len()), tx, cx))
                    .child(Progress::new("focus-bento-ach-bar").value(pct as f32))
                    .into_any_element();
                let footer = self.render_achievement_highlight_row(items, done, "bento-ach", cx);
                (ach_pct_pill(pct, tx, cx), center, footer)
            }
            None => (
                header_pill("—".into(), None, pm, cx),
                sm(t("game.kpi.no_achievements"), pm)
                    .font_semibold()
                    .into_any_element(),
                None,
            ),
        };

        let hbg = irori_ui::surface::hover_wash(cx);
        let footer = h_flex()
            .w_full()
            .min_h(rems(2.15))
            .items_center()
            .children(footer);
        let card = card(
            super::panel(self.ink.panel, cx),
            card_header(
                t("game.header.achievements"),
                Some((IconName::Trophy, c.warning)),
                [pct_pill],
                pm,
                cx,
            ),
            center,
            footer.into_any_element(),
        )
        .id("focus-bento-achievements")
        .debug_selector(|| "focus-bento-achievements".into());

        if list.is_some() {
            card.role(Role::Button)
                .aria_label(t("game.header.achievements"))
                .keyboard_focusable(cx)
                .cursor_pointer()
                .hover(move |s| s.bg(hbg))
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.jump_to_tab(InfoTab::Achievements, w, cx);
                }))
                .into_any_element()
        } else {
            card.into_any_element()
        }
    }

    /// The install folder and the Wine or Proton prefix, as path pills that
    /// open the folder or copy its path, for the Installation & setup card.
    pub(super) fn render_path_pills(
        &self,
        game: &Arc<GameInfo>,
        show_location: bool,
        show_prefix: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !game.is_installed || (!show_location && !show_prefix) {
            return None;
        }
        let install_pill = show_location
            .then(|| game.install_path())
            .flatten()
            .map(|path| {
                let id = self.id.clone();
                path_pill(
                    ("setup-open-folder", "setup-copy-folder"),
                    IconName::FolderOpen,
                    &path,
                    None,
                    None,
                    move |_, w, cx| ops::open_install_folder(&id, w, cx),
                    cx,
                )
            });
        let proton = cfg!(target_os = "linux") && self.id.runner == irori_core::Runner::Steam;
        let prefix = show_prefix
            .then(|| self.install_display.prefix_path.clone())
            .flatten();
        let prefix_pill = prefix.map(|path| {
            let id = self.id.clone();
            let managed_label = (!proton)
                .then(|| self.install_display.prefix_display_name.clone())
                .flatten();
            let nav_path = path.clone();
            path_pill(
                ("setup-open-prefix", "setup-copy-prefix"),
                IconName::Wine,
                &path,
                managed_label,
                self.needs_prepare.then(|| t("game.focus.prefix_pending")),
                move |_, w, cx| {
                    if proton {
                        ops::open_proton_prefix(&id, w, cx)
                    } else {
                        irori_ui::navigate(irori_ui::Route::WinePrefix(nav_path.clone()), cx);
                    }
                },
                cx,
            )
        });
        let muted = self.ink.panel_muted;
        let labelled = |label: SharedString, pill: AnyElement| {
            v_flex()
                .w_full()
                .min_w_0()
                .gap_1()
                .child(trunc_xs(label, muted).font_semibold())
                .child(pill)
        };
        let install = install_pill.map(|p| labelled(t("game.setup.install_path"), p));
        let scummvm_target = show_location
            .then(|| {
                game.install
                    .as_ref()
                    .and_then(|i| i.scummvm_target.as_deref())
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
            })
            .flatten()
            .map(|target| {
                labelled(
                    t("game.setup.scummvm_target"),
                    scummvm_target_pill(target, self.ink.text, cx),
                )
            });
        let prefix = prefix_pill.map(|p| labelled(t("game.setup.prefix_path"), p));
        (install.is_some() || scummvm_target.is_some() || prefix.is_some()).then(|| {
            v_flex()
                .id("game-setup-paths")
                .debug_selector(|| "game-setup-paths".into())
                .w_full()
                .min_w_0()
                .gap_2p5()
                .children(install)
                .children(scummvm_target)
                .children(prefix)
                .into_any_element()
        })
    }

    /// `card_w`: the card's width in rem, which decides whether the
    /// milestone capsules have room for their labels.
    fn render_bento_hltb(
        &self,
        game: &Arc<GameInfo>,
        card_w: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (pm, tx) = (self.ink.panel_muted, self.ink.text);
        let mins = models(cx).library.read(cx).playtime_minutes(&self.id);
        let played_h = mins as f32 / 60.;
        let compat_ready = self.compat.ready().is_some();
        let h_ref = self
            .compat
            .ready()
            .and_then(|c| c.how_long_to_beat.as_ref());
        let wide = card_w >= HLTB_LABELS_MIN_REM;
        let body = h_ref.and_then(|h| hltb_kpi_body(h, played_h, wide, self.ink.panel, pm, tx, cx));
        let status = h_ref.and_then(|h| hltb_status_text(h, played_h));

        let edit_btn =
            (compat_ready || matches!(self.compat, crate::load::Load::Failed(_))).then(|| {
                let (page, id, title) =
                    (cx.entity().downgrade(), self.id.clone(), game.title.clone());
                ghost_icon_btn(
                    "bento-hltb-edit",
                    IconName::Pencil,
                    t("game.hltb.change_match"),
                )
                .on_click(
                    move |_: &ClickEvent, w: &mut Window, cx: &mut gpui_kit::App| {
                        let p = page.clone();
                        let cb: crate::hltb_match::OnChosen = std::rc::Rc::new(move |w, cx| {
                            p.update(cx, |this, cx| this.reload_compat(w, cx)).ok();
                        });
                        crate::hltb_match::open_hltb_match_dialog(
                            id.clone(),
                            title.clone(),
                            cb,
                            w,
                            cx,
                        );
                    },
                )
            });

        let unplayed_target = h_ref.and_then(|h| {
            [
                (h.main, "game.details.hltb_main"),
                (h.main_extra, "game.details.hltb_extra"),
                (h.completionist, "game.details.hltb_complete"),
            ]
            .into_iter()
            .find_map(|(v, key)| v.filter(|&x| x > 0.).map(|x| (x, key)))
        });
        let value = match (&body, status) {
            (Some(_), Some(status)) => card_value(status, tx, cx),
            (Some(_), None) => match unplayed_target {
                Some((hrs, key)) => h_flex()
                    .w_full()
                    .items_baseline()
                    .gap_2()
                    .child(card_value(super::compat::hours(Some(hrs)), tx, cx))
                    .child(trunc_xs(t(key), pm).font_medium())
                    .into_any_element(),
                None => card_value("—", pm, cx),
            },
            (None, _) if matches!(self.compat, crate::load::Load::Failed(_)) => {
                if irori_ui::backend(cx).is_online() {
                    sm(t("game.hltb.search_failed"), pm)
                        .debug_selector(|| "focus-bento-hltb-search-failed".into())
                        .into_any_element()
                } else {
                    div()
                        .debug_selector(|| "focus-bento-hltb-offline".into())
                        .child(card_value("—", pm, cx))
                        .into_any_element()
                }
            }
            (None, _) if compat_ready => sm(t("game.hltb.none_found"), pm).into_any_element(),
            (None, _) => card_value("—", pm, cx),
        };
        let info_color = UiColors::of(cx).info;
        card(
            super::panel(self.ink.panel, cx),
            card_header(
                "HowLongToBeat",
                Some((IconName::Hourglass, info_color)),
                edit_btn.map(IntoElement::into_any_element),
                pm,
                cx,
            ),
            value,
            body.unwrap_or_else(|| div().into_any_element()),
        )
        .id("focus-bento-hltb")
        .debug_selector(|| "focus-bento-hltb".into())
        .into_any_element()
    }

    #[cfg(test)]
    pub(crate) fn scene_data_ready_for_test(&self) -> bool {
        self.extra.ready().is_some()
            && !self.achievements.is_loading()
            && !self.compat.is_loading()
            && !self.reception.is_loading()
    }

    #[cfg(test)]
    pub(crate) fn set_achievements_for_test(&mut self, items: Vec<irori_core::Achievement>) {
        self.achievements = crate::load::Load::Ready(Arc::new(items));
    }

    #[cfg(test)]
    pub(crate) fn set_compat_failed_for_test(&mut self, msg: &'static str) {
        self.compat = crate::load::Load::Failed(msg.into());
    }
}
