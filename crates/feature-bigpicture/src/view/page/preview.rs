//! Right-hand tabbed preview pane of the Big Picture game page: `LB`/`RB`
//! tabs switching between Overview & Media, Achievements, Compatibility, and
//! Details, using cached data loaded off the UI thread.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, rems,
};
use irori_core::{ControllerSupport, GameInfo, InstallPlatform};
use irori_services::Unlock;
use irori_ui::components::{ArtImage, art_image, art_img, art_loading, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::theme::reduce_transparency;

use super::{compat_pill, deck_badge, genres, protondb_color, release_date};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::model::{GameState, PagePaneTab};
use crate::text::{self, store_name};
use crate::view::chrome::{active_kind, glyph};
use crate::view::{BigPictureView, Colors};

/// Maximum recent achievements listed in the preview card.
const MAX_ACHIEVEMENTS: usize = 4;
/// Achievement icon side in rem.
const ACH_ICON_REM: f32 = 2.25;

/// Best landscape artwork for the Overview 16:9 preview: screenshot first,
/// then hero art, falling back to wide cover art.
pub(super) fn preview_art(game: &GameInfo) -> Option<&str> {
    game.extra
        .as_ref()
        .and_then(|e| e.screenshots.first().map(String::as_str))
        .filter(|s| !s.is_empty())
        .or_else(|| game.hero_art())
        .or_else(|| game.wide_cover_art())
}

/// Shorten a long install path to its last two segments (`.../common/Crisol`).
pub(super) fn shorten_path(path: &str) -> String {
    let trimmed = path.trim().trim_end_matches(['/', '\\']);
    let sep = if trimmed.contains('\\') && !trimmed.contains('/') {
        '\\'
    } else {
        '/'
    };
    let parts: Vec<&str> = trimmed
        .split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .collect();
    match parts.as_slice() {
        [.., parent, leaf] if parts.len() > 2 => format!("...{sep}{parent}{sep}{leaf}"),
        _ => trimmed.to_string(),
    }
}

/// Formatted install size when store metadata or byte count provides one.
fn raw_install_size(game: &GameInfo) -> Option<String> {
    let install = game.install.as_ref()?;
    let size = install.install_size.trim();
    if !size.is_empty() {
        Some(size.to_string())
    } else {
        (install.install_size_bytes > 0)
            .then(|| irori_core::util::format_bytes(install.install_size_bytes))
    }
}

fn col() -> Div {
    v_flex().w_full().min_w_0()
}

fn trunc(text: impl Into<SharedString>) -> Div {
    div().min_w_0().truncate().child(text.into())
}

fn card_box(c: Colors) -> Div {
    let dark = c.background.l < 0.5;
    let fill = if dark {
        c.background.opacity(0.42)
    } else {
        c.muted.opacity(0.85)
    };
    let border = c.foreground.opacity(if dark { 0.08 } else { 0.10 });
    col()
        .rounded(rems(0.75))
        .bg(fill)
        .border_1()
        .border_color(border)
}

fn kv_table(rows: Vec<(SharedString, AnyElement)>, label_w: f32, c: Colors) -> AnyElement {
    let len = rows.len();
    col()
        .children(rows.into_iter().enumerate().map(|(ix, (label, val))| {
            let label_el = trunc(label).w(rems(label_w)).flex_shrink_0().text_sm();
            h_flex()
                .w_full()
                .min_w_0()
                .gap_4()
                .py_1p5()
                .items_center()
                .when(ix + 1 < len, |d| {
                    d.border_b_1().border_color(c.foreground.opacity(0.08))
                })
                .child(label_el.text_color(c.muted_foreground))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .text_sm()
                        .font_medium()
                        .child(val),
                )
        }))
        .into_any_element()
}

fn kpi_tile(icon: IconName, label: SharedString, value: SharedString, c: Colors) -> AnyElement {
    card_box(c)
        .flex_1()
        .px_3()
        .py_2p5()
        .gap_1()
        .child(
            h_flex()
                .min_w_0()
                .gap_1p5()
                .items_center()
                .text_xs()
                .font_semibold()
                .text_color(c.muted_foreground)
                .child(Icon::new(icon).xsmall())
                .child(trunc(label)),
        )
        .child(trunc(value).text_base().font_bold())
        .into_any_element()
}

impl BigPictureView {
    /// Tabbed right preview pane showing Overview & Media, Achievements,
    /// Compatibility, or Details.
    pub(super) fn render_preview(
        &self,
        game: &Arc<GameInfo>,
        state: GameState,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = self
            .page
            .as_ref()
            .map_or(PagePaneTab::Overview, |p| p.pane_tab);
        let is_dark = c.background.l < 0.5;
        let pane_bg = if reduce_transparency(cx) {
            c.popover
        } else {
            c.popover.opacity(if is_dark { 0.82 } else { 0.92 })
        };
        let body = match active {
            PagePaneTab::Overview => self.render_overview_tab(game, state, c, m, window, cx),
            PagePaneTab::Achievements => self.render_achievements_tab(c, window, cx),
            PagePaneTab::Compatibility => self.render_compatibility_tab(game, c, m, cx),
            PagePaneTab::Details => self.render_details_tab(game, c, m, cx),
        };
        v_flex()
            .id("bp-page-details")
            .role(Role::Region)
            .flex_1()
            .min_w_0()
            .h_full()
            .p_4()
            .gap_3()
            .rounded(c.radius_lg)
            .bg(pane_bg)
            .border_1()
            .border_color(c.border.opacity(if is_dark { 0.85 } else { 1.0 }))
            .overflow_hidden()
            .child(self.render_pane_tabs(active, c, cx))
            .child(
                v_flex()
                    .id("bp-pane-body")
                    .role(Role::TabPanel)
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .into_any_element()
    }

    fn render_pane_tabs(
        &self,
        active: PagePaneTab,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = active_kind(cx);
        let ach = self
            .page
            .as_ref()
            .and_then(|p| p.extras.achievements.as_ref())
            .filter(|a| a.total > 0);
        let (track_bg, active_bg, active_border) = if c.background.l < 0.5 {
            (
                c.background.opacity(0.55),
                c.primary.opacity(0.2),
                c.primary.opacity(0.48),
            )
        } else {
            (c.muted.opacity(0.95), c.background, c.primary.opacity(0.5))
        };
        let shoulder = |id: &'static str, input: GamepadInput| {
            div()
                .id(id)
                .flex_shrink_0()
                .cursor_pointer()
                .child(glyph(input, kind, c, cx))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.on_input(input, window, cx);
                    this.focus.focus(window, cx);
                }))
        };
        let tabs = h_flex()
            .min_w_0()
            .flex_wrap()
            .gap_1()
            .p_1()
            .rounded(c.radius)
            .bg(track_bg)
            .border_1()
            .border_color(c.border.opacity(0.7))
            .children(PagePaneTab::ALL.into_iter().map(|tab| {
                let selected = tab == active;
                let label = match (tab, ach) {
                    (PagePaneTab::Achievements, Some(a)) => t_args(
                        "bigpicture.page.tab.achievements_count",
                        &[
                            ("unlocked", &a.unlocked.to_string()),
                            ("total", &a.total.to_string()),
                        ],
                    ),
                    _ => tab.label(),
                };
                div()
                    .id(tab.id())
                    .role(Role::Tab)
                    .aria_selected(selected)
                    .px_3()
                    .py_1()
                    .rounded(c.radius)
                    .border_1()
                    .cursor_pointer()
                    .text_sm()
                    .map(|d| {
                        if selected {
                            d.bg(active_bg)
                                .border_color(active_border)
                                .font_bold()
                                .text_color(c.foreground)
                        } else {
                            d.border_color(gpui_kit::transparent_black())
                                .font_semibold()
                                .text_color(c.muted_foreground)
                                .hover(|s| {
                                    s.bg(c.foreground.opacity(0.08)).text_color(c.foreground)
                                })
                        }
                    })
                    .child(label)
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.set_pane_tab(tab, window, cx)),
                    )
            }));
        h_flex()
            .id("bp-pane-tabs")
            .role(Role::TabList)
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(shoulder("bp-pane-prev", GamepadInput::PrevPage))
            .child(tabs)
            .child(shoulder("bp-pane-next", GamepadInput::NextPage))
            .into_any_element()
    }

    fn render_overview_tab(
        &self,
        game: &Arc<GameInfo>,
        state: GameState,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let library = models(cx).library.read(cx);
        let id = game.id();
        let minutes = library.playtime_minutes(&id);
        let playtime = if minutes > 0 {
            text::playtime(minutes)
        } else {
            t("bigpicture.info.never_played")
        };
        let hltb = self
            .page
            .as_ref()
            .and_then(|p| p.extras.hltb_main_hours)
            .filter(|&h| h > 0);
        let (mid_label, mid_val) = match hltb {
            Some(hours) => (
                SharedString::new_static("HowLongToBeat"),
                t_args(
                    "bigpicture.page.hltb_main",
                    &[("hours", &hours.to_string())],
                ),
            ),
            None => (
                t("bigpicture.details.last_played"),
                library
                    .last_played(&id)
                    .and_then(text::last_played)
                    .unwrap_or_else(|| t("bigpicture.info.never_played")),
            ),
        };
        let size_label = t(if state.installed {
            "bigpicture.page.install_size"
        } else {
            "bigpicture.chip.status"
        });
        let size_val = raw_install_size(game).map(Into::into).unwrap_or_else(|| {
            t(if state.installed {
                "bigpicture.state.installed"
            } else {
                "bigpicture.state.not_installed"
            })
        });
        let media_w = if m.compact {
            16.0
        } else {
            (m.width * 0.24).clamp(16.0, 22.0)
        };
        let media_h = media_w * 9.0 / 16.0;
        let media = preview_art(game).and_then(|url| {
            let width_px = physical_width(rems(media_w), window);
            let inner: AnyElement = match art_image(url, width_px, false, cx) {
                ArtImage::Ready(img) => img
                    .image_cache(&self.image_cache)
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                ArtImage::Loading => art_loading(),
                ArtImage::Missing => return None,
            };
            Some(
                div()
                    .id("bp-overview-media")
                    .w(rems(media_w))
                    .h(rems(media_h))
                    .flex_shrink_0()
                    .rounded(c.radius)
                    .overflow_hidden()
                    .border_1()
                    .border_color(c.border.opacity(0.75))
                    .bg(c.muted)
                    .child(inner),
            )
        });
        let clean_desc =
            text::description(game).filter(|d| !d.trim().eq_ignore_ascii_case(game.title.trim()));
        let g_tags = genres(game);
        let synopsis_block = v_flex()
            .flex_1()
            .min_w_0()
            .gap_2p5()
            .child(match clean_desc {
                Some(desc) => div()
                    .text_base()
                    .line_height(rems(1.5))
                    .line_clamp(if m.compact { 3 } else { 5 })
                    .text_color(c.foreground.opacity(0.88))
                    .child(desc),
                None => div()
                    .text_sm()
                    .text_color(c.muted_foreground)
                    .child(t("bigpicture.page.no_description")),
            })
            .when(!g_tags.is_empty(), |d| {
                d.child(
                    h_flex()
                        .flex_wrap()
                        .gap_1p5()
                        .children(g_tags.iter().take(5).map(|genre| {
                            div()
                                .px_2p5()
                                .py_0p5()
                                .rounded(c.radius)
                                .bg(c.foreground.opacity(0.08))
                                .text_xs()
                                .font_semibold()
                                .text_color(c.muted_foreground)
                                .child(genre.clone())
                        })),
                )
            });
        let mid_icon = if hltb.is_some() {
            IconName::Hourglass
        } else {
            IconName::Clock
        };
        let kpis = h_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .child(kpi_tile(
                IconName::Clock,
                t("bigpicture.details.playtime"),
                playtime,
                c,
            ))
            .child(kpi_tile(mid_icon, mid_label, mid_val, c))
            .child(kpi_tile(IconName::HardDrive, size_label, size_val, c));
        let lower: AnyElement = match media {
            Some(media_el) if !m.compact => h_flex()
                .w_full()
                .min_w_0()
                .gap_4()
                .items_start()
                .child(media_el)
                .child(synopsis_block)
                .into_any_element(),
            Some(media_el) => col()
                .gap_3()
                .child(media_el)
                .child(synopsis_block)
                .into_any_element(),
            None => synopsis_block.into_any_element(),
        };
        col().gap_4().child(kpis).child(lower).into_any_element()
    }

    fn render_achievements_tab(
        &self,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cached = self
            .page
            .as_ref()
            .and_then(|p| p.extras.achievements.as_ref());
        let Some(ach) = cached.filter(|a| a.total > 0) else {
            let key = if cached.is_some() {
                "bigpicture.overlay.no_achievements"
            } else {
                "bigpicture.page.tab.achievements"
            };
            return col()
                .py_8()
                .items_center()
                .gap_2()
                .text_color(c.muted_foreground)
                .child(Icon::new(IconName::Trophy).size(rems(2.0)))
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .text_color(c.foreground)
                        .child(t(key)),
                )
                .when(cached.is_none(), |d| {
                    d.child(
                        div()
                            .text_sm()
                            .text_center()
                            .child(t("bigpicture.page.achievements_empty_hint")),
                    )
                })
                .into_any_element();
        };
        let fraction = (ach.unlocked as f32 / ach.total as f32).clamp(0.0, 1.0);
        let pct = SharedString::from(format!("{}%", (fraction * 100.0).round() as u32));
        let heading = t_args(
            "bigpicture.overlay.achievements_progress",
            &[
                ("unlocked", &ach.unlocked.to_string()),
                ("total", &ach.total.to_string()),
            ],
        );
        let source = if ach.recent.is_empty() {
            &ach.history
        } else {
            &ach.recent
        };
        let unlocks: Vec<Unlock> = source.iter().take(MAX_ACHIEVEMENTS).cloned().collect();
        let header = h_flex()
            .w_full()
            .min_w_0()
            .justify_between()
            .items_baseline()
            .gap_3()
            .child(trunc(heading).text_base().font_bold())
            .child(
                div()
                    .flex_shrink_0()
                    .text_sm()
                    .font_bold()
                    .text_color(c.muted_foreground)
                    .child(pct),
            );
        let bar = div()
            .w_full()
            .h(rems(0.5))
            .rounded_full()
            .bg(c.foreground.opacity(0.14))
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .w(gpui_kit::relative(fraction))
                    .rounded_full()
                    .bg(c.primary),
            );
        let list = if unlocks.is_empty() {
            card_box(c)
                .p_4()
                .text_sm()
                .text_color(c.muted_foreground)
                .child(t("bigpicture.page.achievements_start"))
                .into_any_element()
        } else {
            let n = unlocks.len();
            card_box(c)
                .overflow_hidden()
                .children(
                    unlocks
                        .into_iter()
                        .enumerate()
                        .map(|(ix, u)| self.render_unlock_row(ix, &u, ix + 1 == n, c, window, cx)),
                )
                .into_any_element()
        };
        col()
            .gap_3()
            .child(col().gap_2().child(header).child(bar))
            .child(list)
            .into_any_element()
    }

    fn render_unlock_row(
        &self,
        ix: usize,
        unlock: &Unlock,
        last: bool,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let icon_px = physical_width(rems(ACH_ICON_REM), window);
        let image = (!unlock.icon.is_empty())
            .then(|| art_img(&unlock.icon, icon_px, true, cx))
            .flatten();
        let subtitle = text::last_played(&unlock.at);
        let rarity = (unlock.rarity > 0.0).then(|| {
            t_args(
                "bigpicture.overlay.notice.rarity",
                &[("percent", &format!("{:.1}", unlock.rarity))],
            )
        });
        let badge = div()
            .size(rems(ACH_ICON_REM))
            .flex_shrink_0()
            .rounded(c.radius)
            .overflow_hidden()
            .bg(c.primary.opacity(0.14))
            .border_1()
            .border_color(c.primary.opacity(0.35))
            .map(|d| match image {
                Some(img) => d.child(
                    img.image_cache(&self.image_cache)
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                ),
                None => d
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::Trophy).small().text_color(c.primary)),
            });
        let info = v_flex()
            .flex_1()
            .min_w_0()
            .child(trunc(unlock.name.clone()).text_sm().font_bold())
            .when_some(subtitle, |d, when| {
                d.child(trunc(when).text_xs().text_color(c.muted_foreground))
            });
        h_flex()
            .id(("bp-ach-row", ix))
            .w_full()
            .min_w_0()
            .px_3()
            .py_2()
            .gap_3()
            .items_center()
            .when(!last, |d| {
                d.border_b_1().border_color(c.foreground.opacity(0.08))
            })
            .child(badge)
            .child(info)
            .when_some(rarity, |d, r| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .font_semibold()
                        .text_color(c.muted_foreground)
                        .child(r),
                )
            })
            .into_any_element()
    }

    fn render_compatibility_tab(
        &self,
        game: &GameInfo,
        c: Colors,
        m: Metrics,
        cx: &App,
    ) -> AnyElement {
        let compat = self.page.as_ref().and_then(|p| p.extras.compat);
        let mut rows: Vec<(SharedString, AnyElement)> = Vec::new();
        if let Some(tier) = compat.and_then(|cc| cc.protondb) {
            let pill = compat_pill(None, true, tier.into(), protondb_color(tier, c), c, cx);
            rows.push(("ProtonDB".into(), pill));
        }
        if let Some((icon, label, color)) = compat
            .and_then(|cc| cc.steam_deck)
            .and_then(|s| deck_badge(s, c))
        {
            rows.push((
                "Steam Deck".into(),
                compat_pill(Some(icon), false, label, color, c, cx),
            ));
        }
        let mut push = |k: &str, v: Option<SharedString>| {
            if let Some(val) = v {
                rows.push((t(k), trunc(val).into_any_element()));
            }
        };
        let multi: Vec<&str> = game
            .platforms
            .iter()
            .filter(|p| **p != InstallPlatform::Browser)
            .map(|p| p.label())
            .collect();
        let ctrl = t(match game.controller_support {
            Some(ControllerSupport::Full) => "bigpicture.details.controller_full",
            Some(ControllerSupport::Partial) => "bigpicture.details.controller_partial",
            None => "bigpicture.page.compat_controller_unknown",
        });
        let ok = t("bigpicture.page.compat_supported");
        push("bigpicture.details.controller", Some(ctrl));
        push(
            "bigpicture.page.compat_platform",
            Some(platform_compat_label(game)),
        );
        let multi_val =
            (game.platforms.len() > 1 && !multi.is_empty()).then(|| multi.join(", ").into());
        push("bigpicture.details.platform", multi_val);
        push(
            "bigpicture.page.compat_offline",
            game.can_run_offline.then(|| ok.clone()),
        );
        push(
            "bigpicture.page.compat_cloud_saves",
            game.cloud_save_enabled.then_some(ok),
        );
        push("bigpicture.details.store", Some(store_name(game.runner())));
        push(
            "bigpicture.details.system",
            system_name(game).map(Into::into),
        );
        push(
            "bigpicture.page.compat_rating",
            game.rating.map(|s| format!("{s} / 100").into()),
        );
        col()
            .gap_3()
            .child(kv_table(rows, 11.0_f32.min(m.width * 0.16), c))
            .when(compat.is_none(), |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(c.muted_foreground)
                        .child(t("bigpicture.page.compat_cache_note")),
                )
            })
            .into_any_element()
    }

    fn render_details_tab(&self, game: &GameInfo, c: Colors, m: Metrics, cx: &App) -> AnyElement {
        let library = models(cx).library.read(cx);
        let id = game.id();
        let minutes = library.playtime_minutes(&id);
        let g_list = genres(game);
        let install = game.install.as_ref();
        let mut rows: Vec<(SharedString, AnyElement)> = Vec::new();
        let mut push = |k: &str, v: Option<String>| {
            if let Some(v) = v.filter(|s| !s.trim().is_empty()) {
                rows.push((
                    t(k),
                    div()
                        .flex_1()
                        .min_w_0()
                        .line_clamp(2)
                        .child(v)
                        .into_any_element(),
                ));
            }
        };
        let released = release_date(game).map(|d| d.chars().take(10).collect());
        let played = library
            .last_played(&id)
            .and_then(text::last_played)
            .map(Into::into);
        let path = install
            .filter(|i| !i.install_path.trim().is_empty())
            .map(|i| shorten_path(&i.install_path));
        push("bigpicture.details.developer", game.developer.clone());
        push("bigpicture.details.publisher", game.publisher.clone());
        push("bigpicture.details.released", released);
        push(
            "bigpicture.details.genres",
            (!g_list.is_empty()).then(|| g_list.join(", ")),
        );
        push(
            "bigpicture.details.store",
            Some(store_name(game.runner()).to_string()),
        );
        push("bigpicture.details.system", system_name(game));
        push(
            "bigpicture.details.playtime",
            (minutes > 0).then(|| text::playtime(minutes).to_string()),
        );
        push("bigpicture.details.last_played", played);
        push(
            "bigpicture.details.version",
            install.map(|i| i.version.clone()),
        );
        push("bigpicture.details.size", raw_install_size(game));
        push(
            "bigpicture.details.platform",
            install.map(|i| i.platform.label().to_string()),
        );
        push("bigpicture.page.install_path", path);
        kv_table(rows, 10.0_f32.min(m.width * 0.15), c)
    }
}

fn system_name(game: &GameInfo) -> Option<String> {
    game.system
        .as_deref()
        .and_then(irori_engines::systems::get)
        .map(|s| s.name.clone())
}

/// Concise platform compatibility summary for the Compatibility tab.
fn platform_compat_label(game: &GameInfo) -> SharedString {
    if let Some(name) = system_name(game) {
        return name.into();
    }
    if game.is_linux_native || game.platforms.contains(&InstallPlatform::Linux) {
        return t("bigpicture.page.compat_linux_native");
    }
    if game.is_mac_native || game.platforms.contains(&InstallPlatform::Mac) {
        return t("bigpicture.page.compat_mac_native");
    }
    t("bigpicture.page.compat_windows_proton")
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::ExtraInfo;

    #[test]
    fn preview_art_prefers_screenshot_then_hero_then_wide() {
        let mut g = GameInfo {
            art_wide: Some("https://example.test/wide.jpg".into()),
            ..Default::default()
        };
        assert_eq!(preview_art(&g), Some("https://example.test/wide.jpg"));
        g.art_background = Some("https://example.test/hero.jpg".into());
        assert_eq!(preview_art(&g), Some("https://example.test/hero.jpg"));
        g.extra = Some(ExtraInfo {
            screenshots: vec!["https://example.test/shot.jpg".into()],
            ..Default::default()
        });
        assert_eq!(preview_art(&g), Some("https://example.test/shot.jpg"));
    }

    #[test]
    fn shorten_path_keeps_last_two_segments() {
        assert_eq!(
            shorten_path("/home/edward/.steam/steam/steamapps/common/Crisol"),
            ".../common/Crisol"
        );
        assert_eq!(
            shorten_path("C:\\Program Files\\Games\\Hades\\"),
            "...\\Games\\Hades"
        );
        assert_eq!(shorten_path("/games/Hades"), "/games/Hades");
        assert_eq!(shorten_path(""), "");
    }
}
