//! The game body, shared by the page and Focus mode (`GamePanel::Focus`), in
//! two columns that each flow on their own. The main column holds the About
//! card, the card row (Playtime, Achievements, HowLongToBeat), the
//! screenshots filmstrip with its expandable trailer, the tab bar over its
//! content, play history and related games; the inspector beside it holds
//! Details, Installation & setup and News.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, rems,
};
use irori_core::GameInfo;
use irori_core::util::unix_now;
use irori_ui::components::{ArtImage, art_image};
use irori_ui::i18n::t;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::{backend, models};

use super::kpi::{hltb_kpi_body, hltb_status_text};
use super::{GamePage, InfoTab};
use crate::detail_rows::DetailRow;
use crate::i18n::playtime_label;
use crate::load::format_day;
use crate::ops;
use crate::state::completion_percent;

mod parts;
pub(super) use parts::header_pill;
use parts::{card, card_header, card_value, focus_tracks, mini_capsule, path_pill};

/// Page width (in rem) where the stacked Focus cards use 2 columns.
const BENTO_TWO_COL_REM: f32 = 42.0;
/// Gap between the Focus body's tracks and cards (`gap_5`), in rem.
const TRACK_GAP_REM: f32 = 1.25;
/// Narrowest card (in rem) that fits the HowLongToBeat milestone labels.
const HLTB_LABELS_MIN_REM: f32 = 21.0;
/// Height of a card's header row, so a button, a pill or plain text take the
/// same room and every card's value starts at the same height.
const CARD_HEADER_REM: f32 = 1.5;
/// Height of a card's bottom row of capsules, shared by every card.
pub(super) const CAPSULE_ROW_REM: f32 = 1.75;

impl GamePage {
    /// The body beneath the Hero banner, on the page and in Focus mode alike.
    pub(super) fn render_focus_body(
        &mut self,
        game: &Arc<GameInfo>,
        tabs: Option<(AnyElement, AnyElement)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page = self
            .page_rem(window)
            .unwrap_or(super::PAGE_DEFAULT_WIDTH_REM);
        let two_col = page >= super::info::TWO_COLUMN_REM;
        let side_w = super::side_column_rem(page);
        let (bento, card_cols) = self.render_focus_bento(game, page, two_col, side_w, cx);
        // Twice the cards' columns: the gutters still meet the card edges,
        // and the thumbnails stay small.
        let shot_cols = card_cols * 2;
        let left_off = self.render_left_off_callout(game, cx);
        let screenshots = self.render_focus_screenshots_strip(shot_cols, window, cx);
        let timeline = self.render_timeline(window, cx);
        let related = self.render_related(game, window, cx);
        let details = self.render_details_panel(game, cx);
        let focus_news = self.render_focus_news_card(window, cx);
        let copies = self.render_copies(cx);
        let possible = self.render_possible_copies(cx);
        let install_setup =
            (!game.runner().is_read_only()).then(|| self.render_install_setup_card(game, cx));

        // Two columns that each flow on their own, so play history and
        // related games follow the tab content however tall the inspector is.
        let about = self.render_about_card(game, window, cx);
        let main = v_flex()
            .w_full()
            .gap_5()
            .child(about)
            .child(bento)
            .children(screenshots)
            .child(v_flex().w_full().gap_4().children(left_off).children(
                tabs.map(|(bar, content)| v_flex().w_full().gap_3p5().child(bar).child(content)),
            ))
            .child(timeline)
            .children(related);
        let inspector = v_flex()
            .w_full()
            .gap_4()
            .child(details)
            .children(install_setup)
            .children(focus_news)
            .children(copies)
            .children(possible)
            .children(self.overlay.clone());
        let columns = focus_tracks(
            two_col,
            side_w,
            main.into_any_element(),
            inspector.into_any_element(),
        );

        let pad_x = super::page_pad_x_rem(page);
        // Room for the controller hint bar, which only the page shows.
        let has_hints = irori_ui::controller_hint::current(cx).active && self.panel.is_none();
        v_flex()
            .id("game-body")
            .debug_selector(|| "game-focus-body".into())
            .w_full()
            .flex_shrink_0()
            .px(rems(pad_x))
            .pt_4()
            .when_else(has_hints, |d| d.pb_16(), |d| d.pb_8())
            .gap_5()
            .child(columns)
            .into_any_element()
    }

    /// The card row: Playtime, Achievements and HowLongToBeat, atop the main
    /// column. Returns the row and its column count.
    fn render_focus_bento(
        &self,
        game: &Arc<GameInfo>,
        page_rem: f32,
        two_col: bool,
        side_w: f32,
        cx: &mut Context<Self>,
    ) -> (AnyElement, usize) {
        let show_hltb = DetailRow::HowLongToBeat.shown_in(&crate::detail_rows::hidden(cx));
        let count = 2 + usize::from(show_hltb);
        let cols = if two_col {
            count
        } else if page_rem >= BENTO_TWO_COL_REM {
            2
        } else {
            1
        };
        let mut content_w = page_rem - 2. * super::page_pad_x_rem(page_rem);
        if two_col {
            content_w -= side_w + TRACK_GAP_REM;
        }
        let hltb_w = if cols == 2 && count % 2 == 1 {
            content_w
        } else {
            (content_w - TRACK_GAP_REM * (cols as f32 - 1.)) / cols as f32
        };
        let cards: Vec<AnyElement> = [
            Some(self.render_bento_playtime(cx)),
            Some(self.render_bento_achievements(cx)),
            show_hltb.then(|| self.render_bento_hltb(game, hltb_w, cx)),
        ]
        .into_iter()
        .flatten()
        .collect();
        let odd = cols == 2 && cards.len() % 2 == 1;
        let last = cards.len().saturating_sub(1);
        // A lone last card spans the row instead of leaving an empty cell.
        let cards = cards.into_iter().enumerate().map(|(ix, c)| {
            if odd && ix == last {
                v_flex().col_span(2).child(c).into_any_element()
            } else {
                c
            }
        });
        let grid = div()
            .id("focus-bento-grid")
            .debug_selector(|| "focus-bento-grid".into())
            .w_full()
            .min_w_0()
            .grid()
            .grid_cols(cols as u16)
            .gap_5()
            .children(cards);
        (grid.into_any_element(), cols)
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

        let (pt_id, tip) = (self.id.clone(), t("game.menu.edit_playtime"));
        let edit = Button::new("bento-edit-playtime")
            .ghost()
            .xsmall()
            .rounded_full()
            .icon(IconName::Pencil)
            .accessibility_label(tip.clone())
            .tooltip(tip)
            .on_click(move |_, w, cx| {
                crate::playtime_edit::open_playtime_dialog(pt_id.clone(), w, cx);
            });

        let capsules = h_flex()
            .w_full()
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
        card(
            super::panel(self.ink.panel, cx),
            card_header(t("game.info.playtime"), [edit.into_any_element()], pm),
            card_value(playtime_label(mins, played), tx, cx),
            capsules.into_any_element(),
        )
        .id("focus-bento-playtime")
        .debug_selector(|| "focus-bento-playtime".into())
        .into_any_element()
    }

    fn render_bento_achievements(&self, cx: &mut Context<Self>) -> AnyElement {
        let (pm, tx) = (self.ink.panel_muted, self.ink.text);
        let (success, primary, sec_bg) = {
            let theme = cx.theme();
            (theme.success, theme.primary, theme.secondary)
        };
        let hairline = irori_ui::surface::hairline_color(cx);
        let list = self.achievements.ready().filter(|a| !a.is_empty()).cloned();

        let (pct_pill, center, footer): (AnyElement, AnyElement, Option<AnyElement>) = match list {
            Some(ref items) => {
                let done = items.iter().filter(|a| a.is_unlocked()).count();
                let pct = completion_percent(done, items.len());
                let complete = pct >= 100;
                let pill = header_pill(
                    if complete {
                        format!("{pct}% ✓").into()
                    } else {
                        format!("{pct}%").into()
                    },
                    Some(if complete {
                        success.opacity(0.55)
                    } else {
                        primary.opacity(0.45)
                    }),
                    if complete { success } else { tx },
                    cx,
                );
                let center = v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(card_value(format!("{done} / {}", items.len()), tx, cx))
                    .child(Progress::new("focus-bento-ach-bar").value(pct as f32))
                    .into_any_element();

                let unlocked_icons: Vec<AnyElement> = items
                    .iter()
                    .filter(|a| a.is_unlocked())
                    .take(4)
                    .enumerate()
                    .map(|(i, ach)| {
                        let icon_el: AnyElement = (!ach.image_unlocked.is_empty())
                            .then(|| match art_image(&ach.image_unlocked, 64, true, cx) {
                                ArtImage::Ready(img) => Some(
                                    img.image_cache(&self.image_cache)
                                        .size_full()
                                        .object_fit(ObjectFit::Cover)
                                        .into_any_element(),
                                ),
                                _ => None,
                            })
                            .flatten()
                            .unwrap_or_else(|| {
                                Icon::new(IconName::Trophy)
                                    .xsmall()
                                    .text_color(primary)
                                    .into_any_element()
                            });
                        div()
                            .id(("bento-ach-icon", i))
                            .size(rems(1.4))
                            .rounded(rems(0.4))
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(sec_bg)
                            .border_1()
                            .border_color(hairline)
                            .child(icon_el)
                            .into_any_element()
                    })
                    .collect();
                let extra_count = done.saturating_sub(unlocked_icons.len());
                let footer = (!unlocked_icons.is_empty()).then(|| {
                    let mut row = h_flex().items_center().gap_1p5().children(unlocked_icons);
                    if extra_count > 0 {
                        row =
                            row.child(header_pill(format!("+{extra_count}").into(), None, pm, cx));
                    }
                    row.into_any_element()
                });
                (pill, center, footer)
            }
            None => (
                header_pill("—".into(), None, pm, cx),
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(pm)
                    .child(t("game.kpi.no_achievements"))
                    .into_any_element(),
                None,
            ),
        };

        let hbg = irori_ui::surface::hover_wash(cx);
        // Kept even when empty, so the bar lines up with the other cards.
        let footer = h_flex()
            .w_full()
            .h(rems(CAPSULE_ROW_REM))
            .items_center()
            .children(footer);
        let card = card(
            super::panel(self.ink.panel, cx),
            card_header(t("game.header.achievements"), [pct_pill], pm),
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
                .on_click(cx.listener(|this, _, w, cx| {
                    this.select_tab(InfoTab::Achievements, w, cx);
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
                    "setup-open-folder",
                    "setup-copy-folder",
                    IconName::FolderOpen,
                    &path,
                    false,
                    None,
                    move |_, w, cx| ops::open_install_folder(&id, w, cx),
                    cx,
                )
            });
        let b = backend(cx);
        // Irori's own prefix for Wine games; Steam's Proton prefix for Steam's.
        let proton = cfg!(target_os = "linux") && self.id.runner == irori_core::Runner::Steam;
        let prefix = if !show_prefix {
            None
        } else if super::menu::offers_wine_submenu(
            self.id.runner,
            game.installed_platform(),
            irori_core::HostPlatform::current(),
        ) {
            let settings = b.settings.game(&self.id);
            Some(irori_runtime::prefix_path(
                &b.settings.app(),
                &settings,
                game,
            ))
        } else if proton {
            game.install_path()
                .and_then(|p| irori_runtime::protontricks::prefix_of(&p, &self.id.app_name))
        } else {
            None
        };
        let prefix_pill = prefix.map(|path| {
            let pending = self.needs_prepare;
            let id = self.id.clone();
            path_pill(
                "setup-open-prefix",
                "setup-copy-prefix",
                IconName::Wine,
                &path,
                pending,
                pending.then(|| t("game.focus.prefix_pending")),
                move |_, w, cx| {
                    if proton {
                        ops::open_proton_prefix(&id, w, cx)
                    } else {
                        ops::open_prefix_folder(&id, w, cx)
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
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_semibold()
                        .text_color(muted)
                        .child(label),
                )
                .child(pill)
        };
        let install = install_pill.map(|p| labelled(t("game.setup.install_path"), p));
        let prefix = prefix_pill.map(|p| labelled(t("game.setup.prefix_path"), p));
        (install.is_some() || prefix.is_some()).then(|| {
            v_flex()
                .id("game-setup-paths")
                .debug_selector(|| "game-setup-paths".into())
                .w_full()
                .min_w_0()
                .gap_2p5()
                .children(install)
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

        let edit_btn = compat_ready.then(|| {
            let (page, id, title) = (cx.entity().downgrade(), self.id.clone(), game.title.clone());
            let tip = t("game.hltb.change_match");
            Button::new("bento-hltb-edit")
                .ghost()
                .xsmall()
                .rounded_full()
                .icon(IconName::Pencil)
                .accessibility_label(tip.clone())
                .tooltip(tip)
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

        let value = match (&body, status) {
            (Some(_), Some(status)) => card_value(status, tx, cx),
            (Some(_), None) => card_value("—", pm, cx),
            (None, _) if compat_ready => div()
                .text_sm()
                .text_color(pm)
                .child(t("game.hltb.none_found"))
                .into_any_element(),
            (None, _) => card_value("—", pm, cx),
        };
        let footer = body.unwrap_or_else(|| div().into_any_element());
        card(
            super::panel(self.ink.panel, cx),
            card_header(
                "HowLongToBeat",
                edit_btn.map(IntoElement::into_any_element),
                pm,
            ),
            value,
            footer,
        )
        .id("focus-bento-hltb")
        .debug_selector(|| "focus-bento-hltb".into())
        .into_any_element()
    }
}
