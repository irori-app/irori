//! Focus-mode body (`GamePanel::Focus`): unified Capsule Bento summary row
//! directly below the Hero banner, glanceable 1-row Screenshots filmstrip with
//! expandable inline trailer, and a balanced 2-column body pairing tabs /
//! timeline / related games with a streamlined Details inspector.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Hsla, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, px, rems,
};
use irori_core::GameInfo;
use irori_core::util::unix_now;
use irori_ui::components::{ArtImage, art_image};
use irori_ui::i18n::t;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::{backend, models};

use super::details::shorten_install_path;
use super::kpi::{hltb_kpi_body, hltb_status_text};
use super::{GamePage, InfoTab};
use crate::detail_rows::DetailRow;
use crate::i18n::{platform_label, playtime_label};
use crate::load::format_day;
use crate::ops;
use crate::state::completion_percent;

/// Page width (in rem) where the Focus Bento grid expands to 4 columns in 1 row.
const BENTO_FOUR_COL_REM: f32 = 72.0;
/// Page width (in rem) where the Focus Bento grid uses 2x2 columns.
const BENTO_TWO_COL_REM: f32 = 42.0;

fn mini_capsule(
    value: SharedString,
    label: SharedString,
    muted: Hsla,
    text: Hsla,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let hairline = irori_ui::surface::hairline_color(cx);
    v_flex()
        .flex_1()
        .min_w_0()
        .px_2p5()
        .py_1p5()
        .rounded(rems(0.6))
        .bg(theme.secondary.opacity(0.55))
        .border_1()
        .border_color(hairline)
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_xs()
                .font_bold()
                .font_family(mono)
                .text_color(text)
                .child(value),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(rems(0.66))
                .text_color(muted)
                .child(label),
        )
        .into_any_element()
}

pub(super) fn header_pill(
    label: SharedString,
    accent: Option<Hsla>,
    text: Hsla,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let border = accent.unwrap_or_else(|| irori_ui::surface::hairline_color(cx));
    div()
        .flex_shrink_0()
        .px_2()
        .py(px(1.))
        .rounded_full()
        .bg(theme.secondary.opacity(0.75))
        .border_1()
        .border_color(border)
        .text_xs()
        .font_bold()
        .font_family(mono)
        .text_color(text)
        .child(label)
        .into_any_element()
}

impl GamePage {
    /// Complete Focus-mode body rendered beneath the compact Hero banner.
    pub(super) fn render_focus_body(
        &mut self,
        game: &Arc<GameInfo>,
        tabs_bar: AnyElement,
        tab_content: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page = self
            .page_rem(window)
            .unwrap_or(super::PAGE_DEFAULT_WIDTH_REM);
        let bento = self.render_focus_bento(game, page, cx);
        let left_off = self.render_left_off_callout(game, cx);
        let screenshots = self.render_focus_screenshots_strip(window, cx);
        let timeline = self.render_timeline(window, cx);
        let related = self.render_related(game, window, cx);
        let details = self.render_details_panel(game, cx);
        let focus_news = self.render_focus_news_card(window, cx);
        let copies = self.render_copies(cx);
        let possible = self.render_possible_copies(cx);
        let sandbox = self.render_sandbox(cx);

        let main = v_flex()
            .flex_1()
            .min_w_0()
            .w_full()
            .gap_4()
            .children(left_off)
            .children(screenshots)
            .child(
                v_flex()
                    .w_full()
                    .gap_3p5()
                    .child(tabs_bar)
                    .child(tab_content),
            )
            .child(timeline)
            .children(related);

        let inspector = v_flex()
            .gap_4()
            .child(details)
            .children(focus_news)
            .children(sandbox)
            .children(copies)
            .children(possible)
            .children(self.overlay.clone());

        let two_col = page >= super::info::TWO_COLUMN_REM;
        let side_w = super::side_column_rem(page);
        let columns: AnyElement = if two_col {
            h_flex()
                .w_full()
                .items_start()
                .gap_5()
                .child(main)
                .child(inspector.w(rems(side_w)).flex_shrink_0())
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .items_start()
                .gap_5()
                .child(main)
                .child(inspector.w_full())
                .into_any_element()
        };

        let pad_x = super::page_pad_x_rem(page);
        v_flex()
            .id("game-body")
            .debug_selector(|| "game-focus-body".into())
            .w_full()
            .flex_shrink_0()
            .px(rems(pad_x))
            .pt_4()
            .pb_8()
            .gap_5()
            .child(bento)
            .child(columns)
            .into_any_element()
    }

    /// Above-the-fold Capsule Bento row: Playtime, Achievements, On this PC,
    /// and HowLongToBeat.
    fn render_focus_bento(
        &self,
        game: &Arc<GameInfo>,
        page_rem: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let show_hltb = DetailRow::HowLongToBeat.shown_in(&crate::detail_rows::hidden(cx));
        let playtime = self.render_bento_playtime(cx);
        let achievements = self.render_bento_achievements(cx);
        let install = game
            .is_installed
            .then(|| self.render_bento_install(game, cx));
        let hltb = show_hltb.then(|| self.render_bento_hltb(game, page_rem, cx));

        let card_count: u16 = 2 + u16::from(install.is_some()) + u16::from(show_hltb);
        let cols: u16 = if page_rem >= BENTO_FOUR_COL_REM {
            card_count
        } else if page_rem >= BENTO_TWO_COL_REM {
            2
        } else {
            1
        };

        div()
            .id("focus-bento-grid")
            .debug_selector(|| "focus-bento-grid".into())
            .w_full()
            .min_w_0()
            .grid()
            .grid_cols(cols)
            .gap_3()
            .child(playtime)
            .child(achievements)
            .children(install)
            .children(hltb)
            .into_any_element()
    }

    fn render_bento_playtime(&self, cx: &mut Context<Self>) -> AnyElement {
        let (pm, tx) = (self.ink.panel_muted, self.ink.text);
        let mono = cx.theme().mono_font_family.clone();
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

        super::panel(self.ink.panel, cx)
            .id("focus-bento-playtime")
            .debug_selector(|| "focus-bento-playtime".into())
            .p_3p5()
            .gap_2p5()
            .justify_between()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(pm)
                            .child(t("game.info.playtime")),
                    )
                    .child(edit),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_lg()
                    .font_extrabold()
                    .font_family(mono)
                    .text_color(tx)
                    .child(playtime_label(mins, played)),
            )
            .child(
                h_flex()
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
                    )),
            )
            .into_any_element()
    }

    fn render_bento_achievements(&self, cx: &mut Context<Self>) -> AnyElement {
        let (pm, tx) = (self.ink.panel_muted, self.ink.text);
        let (mono, success, primary, sec_bg) = {
            let theme = cx.theme();
            (
                theme.mono_font_family.clone(),
                theme.success,
                theme.primary,
                theme.secondary,
            )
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
                    .child(
                        div()
                            .text_lg()
                            .font_extrabold()
                            .font_family(mono.clone())
                            .text_color(tx)
                            .child(format!("{done} / {}", items.len())),
                    )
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
                            .size(rems(1.55))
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
                    let mut row = h_flex()
                        .w_full()
                        .items_center()
                        .gap_1p5()
                        .children(unlocked_icons);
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
        let card = super::panel(self.ink.panel, cx)
            .id("focus-bento-achievements")
            .debug_selector(|| "focus-bento-achievements".into())
            .p_3p5()
            .gap_2p5()
            .justify_between()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(pm)
                            .child(t("game.header.achievements")),
                    )
                    .child(pct_pill),
            )
            .child(center)
            .children(footer);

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

    fn render_bento_install(&self, game: &Arc<GameInfo>, cx: &mut Context<Self>) -> AnyElement {
        let (pm, tx) = (self.ink.panel_muted, self.ink.text);
        let theme = cx.theme();
        let hairline = irori_ui::surface::hairline_color(cx);

        let size_pill = self
            .install_size_badge(game)
            .map(|b| header_pill(b, None, tx, cx));

        let settings_btn = ops::settings_section(&self.id).map(|section| {
            let id = self.id.clone();
            Button::new("bento-open-settings")
                .xsmall()
                .outline()
                .rounded_full()
                .icon(IconName::Settings)
                .label(t("game.hero.settings"))
                .on_click(move |_, _, cx| ops::open_settings(&id, section, cx))
        });

        let path_pill = game
            .install_path()
            .filter(|_| game.is_installed)
            .map(|path| {
                let full = path.display().to_string();
                let short = shorten_install_path(&path);
                let id = self.id.clone();
                Button::new("bento-open-folder")
                    .xsmall()
                    .ghost()
                    .rounded_full()
                    .w_full()
                    .icon(IconName::FolderOpen)
                    .label(short)
                    .tooltip(full)
                    .on_click(move |_, w, cx| ops::open_install_folder(&id, w, cx))
            });

        let runtime_val: SharedString = match &game.install {
            Some(install) if game.is_installed => {
                if install.platform.needs_wine() {
                    let settings = backend(cx).settings.game(&self.id);
                    if settings.wine_version.is_set() {
                        settings.wine_version.name.clone().into()
                    } else {
                        t("game.info.not_set")
                    }
                } else {
                    platform_label(install.platform)
                }
            }
            _ => t("game.info.not_set"),
        };

        let launcher_val: SharedString = game.runner().store_name().into();

        super::panel(self.ink.panel, cx)
            .id("focus-bento-install")
            .debug_selector(|| "focus-bento-install".into())
            .p_3p5()
            .gap_2p5()
            .justify_between()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_1p5()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_semibold()
                            .text_color(pm)
                            .child(t("game.focus.on_this_pc")),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .children(size_pill)
                            .children(settings_btn),
                    ),
            )
            .children(path_pill.map(|btn| {
                div()
                    .w_full()
                    .min_w_0()
                    .rounded_full()
                    .bg(theme.secondary.opacity(0.6))
                    .border_1()
                    .border_color(hairline)
                    .px_1()
                    .child(btn)
            }))
            .child(
                h_flex()
                    .w_full()
                    .gap_1p5()
                    .child(mini_capsule(
                        runtime_val,
                        t("game.common.platform"),
                        pm,
                        tx,
                        cx,
                    ))
                    .child(mini_capsule(
                        launcher_val,
                        t("game.info.launcher"),
                        pm,
                        tx,
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn render_bento_hltb(
        &self,
        game: &Arc<GameInfo>,
        page_rem: f32,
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
        let wide = page_rem >= BENTO_TWO_COL_REM;
        let body = h_ref.and_then(|h| hltb_kpi_body(h, played_h, wide, self.ink.panel, pm, tx, cx));
        let status_pill = h_ref
            .and_then(|h| hltb_status_text(h, played_h))
            .map(|s| header_pill(s, None, tx, cx));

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

        let content: AnyElement = match body {
            Some(el) => el,
            None if compat_ready => div()
                .text_sm()
                .text_color(pm)
                .child(t("game.hltb.none_found"))
                .into_any_element(),
            None => div().text_sm().text_color(pm).child("—").into_any_element(),
        };

        super::panel(self.ink.panel, cx)
            .id("focus-bento-hltb")
            .debug_selector(|| "focus-bento-hltb".into())
            .p_3p5()
            .gap_2p5()
            .justify_between()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_1p5()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_semibold()
                            .text_color(pm)
                            .child("HowLongToBeat"),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .children(status_pill)
                            .children(edit_btn),
                    ),
            )
            .child(content)
            .into_any_element()
    }
}
