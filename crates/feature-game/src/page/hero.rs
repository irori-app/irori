//! The page's Hero banner, action bar, sticky bar, and Drawer tools.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::select::Select;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, StyledExt as _,
    WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, BoxShadow, Context, Div, Hsla, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement, Pixels, Role, SharedString, Styled, StyledImage as _, Window, canvas,
    div, linear_color_stop, linear_gradient, point, px, rems,
};
use irori_core::{GameInfo, StatusKind};
use irori_services::LaunchParams;
use irori_services::userdata::MAX_RATING;
use irori_ui::components::{ArtImage, GameCover, ProgressSummary, StoreLogo, art_image, art_img};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, art_tint, legible};
use irori_ui::{backend, models};

use super::{GamePage, InfoTab};
use crate::hooks::{AnticheatStatus, SteamDeckStatus};
use crate::state::PrimaryAction;
use crate::{manage, ops, saves};

/// How far the sticky bar slides down as it appears, in pixels.
const STICKY_DROP_PX: f32 = 24.0;
/// Genres shown in the header's line under the title.
const HEADER_GENRES: usize = 3;
/// Pixel width decoded for the full-bleed hero banner image.
const HERO_BANNER_WIDTH: u32 = 1600;
/// Page width (in rem) below which the hero stacks cover above identity and
/// collapses the KPI strip to 2x2.
const HERO_COMPACT_REM: f32 = 45.;

/// Radius that turns a button into a pill.
const PILL: Pixels = px(999.);

/// "Rate 3 stars", for a star button and the rating menu.
pub(super) fn rate_label(stars: u8) -> SharedString {
    let key = if stars == 1 {
        "game.rating.rate_one"
    } else {
        "game.rating.rate_other"
    };
    t_args(key, &[("count", &stars.to_string())])
}

impl GamePage {
    /// The colour of the game's backdrop art, once known.
    fn art_tint(&self, game: &GameInfo, cx: &mut Context<Self>) -> Option<Hsla> {
        let url = game
            .hero_art()
            .or_else(|| game.wide_cover_art())?
            .to_owned();
        irori_ui::art::ambient(&url, cx).map(|a| art_tint(a.rgb, cx))
    }

    /// Full-bleed Hero banner with fluid adaptive content, action bar, and KPI strip.
    pub(super) fn render_header(
        &mut self,
        game: &Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = self.ink;
        let (is_dark, bg, border, rad_lg) = {
            let t = cx.theme();
            (t.mode.is_dark(), t.background, t.border, t.radius_lg)
        };
        let page_rem = self
            .page_rem(window)
            .unwrap_or(super::PAGE_DEFAULT_WIDTH_REM);
        let compact = page_rem < HERO_COMPACT_REM;
        let tight = compact || self.panel == Some(super::GamePanel::Focus);
        let (cover_w, logo_h) = if tight {
            (6.0, 3.5)
        } else if page_rem >= super::ULTRAWIDE_REM {
            (9.25, 5.5)
        } else {
            (8.75, 5.25)
        };
        let art_url = (!irori_ui::theme::reduce_transparency(cx))
            .then(|| game.hero_art().or_else(|| game.wide_cover_art()))
            .flatten();
        let banner_art = art_url.and_then(|u| match art_image(u, HERO_BANNER_WIDTH, false, cx) {
            ArtImage::Ready(i) => Some(i),
            ArtImage::Loading | ArtImage::Missing => None,
        });
        // Store logos are drawn for dark backgrounds; light themes show text instead.
        let logo = game
            .art_logo
            .as_deref()
            .filter(|l| !l.is_empty() && is_dark);
        let heading: AnyElement = match logo.and_then(|u| art_img(u, 720, true, cx)) {
            Some(logo) => {
                let mut i = logo.image_cache(&self.image_cache).h(rems(logo_h));
                i = i.max_w(rems(24.)).object_fit(ObjectFit::Contain);
                let w = div().h(rems(logo_h)).max_w_full().overflow_hidden();
                w.child(i).into_any_element()
            }
            None => {
                let (ts, lh) = if tight { (1.75, 2.05) } else { (2.35, 2.65) };
                let mut d = div().text_size(rems(ts)).line_height(rems(lh));
                d = d.font_extrabold().text_color(ink.text).line_clamp(2);
                d.child(game.title.clone()).into_any_element()
            }
        };
        let (meta, badges) = (
            self.render_meta_line(game, cx),
            self.render_compat_badges(game, cx),
        );
        let store = game
            .system
            .as_deref()
            .and_then(irori_engines::systems::get)
            .map_or(game.runner().store_name(), |s| s.name.as_str());
        let top_left = match self.panel {
            Some(_) => open_page_button(&self.id),
            None => back_button(cx),
        };
        let top_left = top_left.outline().small().rounded(PILL);
        let top_right = self.render_hero_store_pill(game, store, cx);
        let action = self.primary_action(cx).unwrap_or(PrimaryAction::Install);
        let mut primary = div().rounded(PILL);
        if matches!(action, PrimaryAction::Play)
            && let Some(tint) = self.art_tint(game, cx)
        {
            primary = primary.shadow(vec![BoxShadow {
                color: tint.opacity(0.42),
                offset: point(px(0.), px(4.)),
                blur_radius: px(22.),
                spread_radius: px(0.),
                inset: false,
            }]);
        }
        let primary = primary.child(self.render_primary(action, game, false, cx));
        let tools = self.render_tools(game, cx);
        let (measure, scroll) = (Rc::clone(&self.header_height), self.scroll.clone());
        let marker = canvas(
            move |b, _, _| measure.set(b.bottom() - scroll.bounds().top() - scroll.offset().y),
            |_, _, _, _| {},
        )
        .w_full()
        .h(px(0.));
        let status = self.render_status_line(game, cx);
        let kpi = self.render_kpi_strip(game, page_rem, compact, cx);
        let mut cover = div().w(rems(cover_w)).flex_shrink_0().rounded(rad_lg);
        cover = cover.overflow_hidden().shadow_lg().border_1();
        cover = cover
            .border_color(border)
            .child(GameCover::new(game.clone()).width(rems(cover_w)));
        let meta_row = (meta.is_some() || !badges.is_empty()).then(|| {
            let m = meta.map(|s| div().text_sm().text_color(ink.muted).line_clamp(2).child(s));
            let mut r = h_flex().w_full().items_center().gap_2().flex_wrap();
            r = r.children(m).children(badges);
            r
        });
        let mut act = h_flex().id("game-action-bar").w_full().pt_1();
        act = act.items_center().gap_2p5().flex_wrap().child(primary);
        let mut id_col = v_flex().flex_1().min_w_0().gap_2p5();
        id_col = id_col
            .child(heading)
            .children(meta_row)
            .child(act.child(tools));
        id_col = id_col.child(marker).children(status);
        let mut main_row = if page_rem < 32. {
            v_flex().items_start().gap_3()
        } else {
            let d = h_flex().items_end();
            if tight { d.gap_4() } else { d.gap_6() }
        };
        main_row = main_row.w_full().child(cover).child(id_col);
        let mut top = h_flex().w_full().items_center().justify_between();
        top = top.gap_3().flex_wrap().child(top_left).child(top_right);
        let pad_x = if tight {
            1.0
        } else {
            super::page_pad_x_rem(page_rem)
        };
        let mut inner = v_flex().relative().w_full().gap_3().px(rems(pad_x));
        inner = if tight {
            inner.pt_2().pb_3()
        } else {
            inner.pt_3().pb_5()
        };
        inner = inner.child(top).child(main_row).child(kpi);
        let (menu_id, shortcuts) = (self.id.clone(), self.shortcuts_exist);
        let (store_url, page) = (self.store_url(game), cx.entity().downgrade());
        let mut root = div().id("game-header").relative().w_full();
        root = root.overflow_hidden().border_b_1().border_color(border);
        root = root.debug_selector(|| "game-hero-banner".into());
        if let Some(img) = banner_art {
            let layer = || div().absolute().top_0().left_0().size_full();
            let (dk, lt) = ((0.54, 0.34, 0.70), (0.24, 0.50, 0.82));
            let (op, t0, m0) = if is_dark { dk } else { lt };
            let mut im = img.image_cache(&self.image_cache);
            im = im.absolute().top_0().left_0().size_full();
            im = im.object_fit(ObjectFit::Cover).opacity(op);
            let s0 = linear_color_stop(bg.opacity(t0), 0.);
            let s1 = linear_color_stop(bg.opacity(m0), 0.64);
            let s2 = linear_color_stop(bg.opacity(0.), 0.45);
            let s3 = linear_color_stop(bg, 1.);
            let (g1, g2) = (linear_gradient(180., s0, s1), linear_gradient(180., s2, s3));
            root = root.child(im).child(layer().bg(g1)).child(layer().bg(g2));
        }
        root.child(inner)
            .context_menu(move |menu, window, cx| {
                let menu = super::menu::build_menu(
                    menu,
                    &menu_id,
                    super::menu::MenuOptions {
                        shortcuts_exist: shortcuts,
                        store_url: store_url.clone(),
                        page: Some(page.clone()),
                        in_recent: false,
                        anchor_bottom: None,
                    },
                    window,
                    cx,
                );
                super::menu::rating_submenu(menu, &menu_id, window, cx)
            })
            .into_any_element()
    }

    fn render_hero_store_pill(
        &self,
        game: &GameInfo,
        store: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if irori_ui::copies::labelled(&self.id, cx).len() >= 2 {
            return self.render_store_line(store, cx);
        }
        let mark = StoreLogo::of_runner(game.runner()).map(|logo| logo.icon().xsmall());
        let mut p = h_flex().items_center().gap_1p5().px_3().py_1();
        p = p.rounded(PILL).bg(self.ink.panel).border_1();
        p = p.border_color(cx.theme().border).text_xs().font_bold();
        p = p.text_color(self.ink.text).children(mark);
        let lbl: SharedString = store.to_uppercase().into();
        p.child(lbl).into_any_element()
    }

    /// The store the page's game is from or, for an entry of several stores'
    /// copies, a switch between them: each shows its own copy's page, where
    /// Play, Install and the rest act on that copy.
    pub(super) fn render_store_line(&self, store: &str, cx: &mut Context<Self>) -> AnyElement {
        let ink = self.ink;
        // Each copy says what tells it apart: its store, its own title, a
        // ROM's emulator and file.
        let copies = irori_ui::copies::labelled(&self.id, cx);
        if copies.len() < 2 {
            return super::caption(store.to_string(), ink.muted).into_any_element();
        }
        h_flex()
            .gap_1()
            .flex_wrap()
            .children(copies.into_iter().map(|(copy, label)| {
                let id = copy.id();
                let current = id == self.id;
                let text = label.text();
                Button::new(SharedString::from(format!("game-copy-{}", id.key())))
                    .xsmall()
                    .when(current, |b| b.outline())
                    .when(!current, |b| b.ghost())
                    .selected(current)
                    .when(copy.is_installed, |b| b.icon(IconName::HardDrive))
                    .label(text.clone())
                    .when(!current, |b| b.tooltip(irori_ui::copies::open_label(&text)))
                    .on_click(move |_, _, cx| {
                        if !current {
                            irori_ui::navigate(irori_ui::Route::Game(id.clone()), cx)
                        }
                    })
            }))
            .into_any_element()
    }

    /// "Feb 25, 2022 · Windows, Linux · Role-playing · Adventure".
    pub(super) fn render_meta_line(&self, game: &GameInfo, cx: &gpui_kit::App) -> Option<String> {
        let date = self.release_date(game);
        let platforms = match &game.install {
            Some(install) if game.is_installed => {
                Some(crate::i18n::platform_label(install.platform).to_string())
            }
            _ => Some(
                crate::install::installable_platforms(game)
                    .iter()
                    .map(|p| crate::i18n::platform_label(*p).to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        }
        .filter(|p| !p.is_empty() && game.runner() != irori_core::Runner::Emulation);
        let genres = self.shown_genres(game, cx);
        let parts: Vec<String> = date
            .into_iter()
            .chain(platforms)
            .chain(genres.into_iter().take(HEADER_GENRES))
            .collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    /// Clickable compatibility and score chips jumping to [`InfoTab::Compatibility`].
    fn render_compat_badges(&self, game: &GameInfo, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = cx.theme();
        let (ok, warn, bad, mfg) = (th.success, th.warning, th.danger, th.muted_foreground);
        let (bdr, rad, hov) = (th.border, th.radius, th.secondary_hover);
        let (ink, compat, can_jump) = (self.ink, self.compat.ready().cloned(), self.has_compat());
        let mut specs = Vec::new();
        if let Some(c) = &compat {
            if let Some(tier) = &c.protondb_tier {
                let dot = match tier.to_ascii_lowercase().as_str() {
                    "platinum" | "gold" | "native" => ok,
                    "silver" | "bronze" => warn,
                    "borked" => bad,
                    _ => mfg,
                };
                let t_s = super::compat::tier_label(tier);
                let lbl = t_args("game.header.protondb", &[("tier", &t_s)]);
                let fg = legible(dot, &[ink.panel], TEXT_CONTRAST, cx);
                let d = div().size(px(7.)).rounded_full().bg(dot).into_any_element();
                let b = dot.opacity(0.45);
                specs.push(("hero-badge-protondb", lbl, b, fg, Some(d), true));
            }
            if let Some(deck) = c.steam_deck.filter(|d| *d != SteamDeckStatus::Unknown) {
                let (icon, acc) = match deck {
                    SteamDeckStatus::Verified => (IconName::CircleCheck, ok),
                    SteamDeckStatus::Playable => (IconName::Info, warn),
                    SteamDeckStatus::Unsupported => (IconName::Ban, bad),
                    SteamDeckStatus::Unknown => (IconName::Info, mfg),
                };
                let lbl = t_args("game.header.deck", &[("status", &deck.label())]);
                let ic = Icon::new(icon).xsmall().text_color(acc).into_any_element();
                specs.push(("hero-badge-deck", lbl, bdr, ink.text, Some(ic), true));
            }
            if let Some(ac) = &c.anticheat
                && matches!(ac.status, AnticheatStatus::Broken | AnticheatStatus::Denied)
            {
                let fg = legible(bad, &[ink.panel], TEXT_CONTRAST, cx);
                let lbl = format!("{} · {}", t("game.compat.anticheat"), ac.status.label()).into();
                let b = bad.opacity(0.45);
                specs.push(("hero-badge-anticheat", lbl, b, fg, None, true));
            }
        }
        let c_sc = compat
            .as_ref()
            .and_then(|c| c.scores.first())
            .map(|s| s.score);
        let e_sc = self
            .extra
            .ready()
            .and_then(|e| e.score.as_ref())
            .map(|s| s.score);
        if let Some(s) = c_sc.or(e_sc).or(game.rating) {
            let acc = match s {
                75.. => ok,
                50..75 => warn,
                _ => bad,
            };
            let fg = legible(acc, &[ink.panel], TEXT_CONTRAST, cx);
            let (lbl, b) = (s.to_string().into(), acc.opacity(0.45));
            specs.push(("hero-badge-score", lbl, b, fg, None, can_jump));
        }
        let mut out = Vec::new();
        for (id, lbl, b, fg, lead, click) in specs {
            let mut el = h_flex().id(id).items_center().gap_1p5();
            el = el.debug_selector(move || id.into());
            el = el.px_2p5().py_0p5().rounded(rad).bg(ink.panel);
            el = el.border_1().border_color(b).text_xs().font_semibold();
            el = el.text_color(fg).children(lead).child(lbl.clone());
            if click {
                let f =
                    cx.listener(|this, _, w, cx| this.select_tab(InfoTab::Compatibility, w, cx));
                el = el.role(Role::Button).aria_label(lbl).keyboard_focusable(cx);
                el = el.cursor_pointer().hover(move |s| s.bg(hov)).on_click(f);
            }
            out.push(el.into_any_element());
        }
        if backend(cx).last_crash_diagnosis(&self.id).is_some() {
            let fg = legible(bad, &[ink.panel], TEXT_CONTRAST, cx);
            let lbl = t("game.hero.last_crash_fix");
            let ic = Icon::new(IconName::Wrench)
                .xsmall()
                .text_color(fg)
                .into_any_element();
            let crash_id = self.id.clone();
            let mut el = h_flex()
                .id("hero-badge-last-crash")
                .items_center()
                .gap_1p5();
            el = el.debug_selector(|| "hero-badge-last-crash".into());
            el = el.px_2p5().py_0p5().rounded(rad).bg(ink.panel);
            el = el
                .border_1()
                .border_color(bad.opacity(0.5))
                .text_xs()
                .font_semibold();
            el = el.text_color(fg).child(ic).child(lbl.clone());
            el = el.role(Role::Button).aria_label(lbl).keyboard_focusable(cx);
            el = el
                .cursor_pointer()
                .hover(move |s| s.bg(hov))
                .on_click(move |_, w, cx| {
                    crate::logs::open_log_sheet(crash_id.clone(), w, cx);
                });
            out.push(el.into_any_element());
        }
        if let Some(uw) = self.ultrawide_badge.clone() {
            let native_pcgw = compat
                .as_ref()
                .and_then(|c| c.pc.as_ref())
                .is_some_and(|p| {
                    p.features.iter().any(|(f, s)| {
                        *f == crate::hooks::PcFeature::Ultrawide
                            && *s == irori_extras::wiki::pcgamingwiki::Support::Full
                    })
                });
            if uw.installed_name.is_some() || !native_pcgw {
                let accent = if uw.installed_name.is_some() && uw.enabled {
                    cx.theme().success
                } else {
                    cx.theme().primary
                };
                let fg = legible(accent, &[ink.panel], TEXT_CONTRAST, cx);
                let pill_lbl = if uw.installed_name.is_some() && uw.enabled {
                    t_args(
                        "game.hero.ultrawide_active",
                        &[("aspect", uw.display.aspect_label.as_str())],
                    )
                } else {
                    t_args(
                        "game.hero.ultrawide_available",
                        &[("aspect", uw.display.aspect_label.as_str())],
                    )
                };
                let uw_id = self.id.clone();
                let res_label = format!(
                    "{}×{} ({})",
                    uw.display.width, uw.display.height, uw.display.aspect_label
                );
                let installed_name = uw.installed_name.clone();
                let enabled = uw.enabled;
                let popover_entity = cx.entity().downgrade();
                let pop = Popover::new("hero-badge-ultrawide-popover")
                    .anchor(Anchor::TopLeft)
                    .open(self.ultrawide_popover_open)
                    .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                        if this.ultrawide_popover_open != *open {
                            this.ultrawide_popover_open = *open;
                            cx.notify();
                        }
                    }))
                    .trigger(
                        Button::new("hero-badge-ultrawide")
                            .debug_selector(|| "hero-badge-ultrawide".into())
                            .ghost()
                            .xsmall()
                            .compact()
                            .rounded(rad)
                            .bg(ink.panel)
                            .border_1()
                            .border_color(accent.opacity(0.5))
                            .text_color(fg)
                            .icon(Icon::new(IconName::Monitor).xsmall().text_color(fg))
                            .label(pill_lbl),
                    )
                    .content(move |_, _, cx| {
                        let theme = cx.theme();
                        let settings_id = uw_id.clone();
                        let toggle_id = uw_id.clone();
                        let pop_for_toggle = popover_entity.clone();
                        let pop_for_settings = popover_entity.clone();
                        let summary = match &installed_name {
                            Some(name) if enabled => t_args(
                                "game.hero.ultrawide_popover.active",
                                &[("name", name.as_str()), ("res", res_label.as_str())],
                            ),
                            Some(name) => t_args(
                                "game.hero.ultrawide_popover.paused",
                                &[("name", name.as_str())],
                            ),
                            None => t_args(
                                "game.hero.ultrawide_popover.detected",
                                &[("res", res_label.as_str())],
                            ),
                        };
                        v_flex()
                            .w(rems(18.0))
                            .gap_2p5()
                            .p_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(theme.foreground)
                                    .child(t("game.hero.ultrawide_popover.title")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(summary),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .flex_wrap()
                                    .when(installed_name.is_some(), |this| {
                                        let next_enabled = !enabled;
                                        let btn_lbl = if enabled {
                                            t("game.hero.ultrawide_popover.pause")
                                        } else {
                                            t("game.hero.ultrawide_popover.enable")
                                        };
                                        this.child(
                                            Button::new("hero-uw-toggle")
                                                .outline()
                                                .small()
                                                .label(btn_lbl)
                                                .on_click(move |_, window, cx| {
                                                    let b = backend(cx).clone();
                                                    let id = toggle_id.clone();
                                                    let page = pop_for_toggle.clone();
                                                    let task = irori_ui::run(cx, async move {
                                                        b.set_ultrawide_enabled(&id, next_enabled)
                                                            .await
                                                    });
                                                    window
                                                        .spawn(cx, async move |cx| {
                                                            let res = task.await;
                                                            let _ = cx.update(|window, cx| match res {
                                                                Ok(_) => {
                                                                    let _ = page.update(cx, |p, cx| {
                                                                        p.ultrawide_popover_open =
                                                                            false;
                                                                        p.load_ultrawide_badge(
                                                                            window, cx,
                                                                        );
                                                                    });
                                                                }
                                                                Err(e) => {
                                                                    window.push_notification(
                                                                        Notification::error(format!(
                                                                            "{e:#}"
                                                                        )),
                                                                        cx,
                                                                    );
                                                                }
                                                            });
                                                        })
                                                        .detach();
                                                }),
                                        )
                                    })
                                    .child(
                                        Button::new("hero-uw-open-settings")
                                            .primary()
                                            .small()
                                            .label(t("game.hero.ultrawide_popover.configure"))
                                            .on_click(move |_, _window, cx| {
                                                let _ = pop_for_settings.update(cx, |p, cx| {
                                                    p.ultrawide_popover_open = false;
                                                    cx.notify();
                                                });
                                                irori_ui::navigate(
                                                    irori_ui::Route::GameSettings(
                                                        settings_id.clone(),
                                                        "ultrawide".into(),
                                                    ),
                                                    cx,
                                                );
                                            }),
                                    ),
                            )
                            .into_any_element()
                    });
                out.push(pop.into_any_element());
            }
        }
        for tag in &game.tags {
            let t = Tag::secondary().xsmall().child(tag.clone());
            out.push(t.into_any_element());
        }
        out
    }

    /// Favourite, settings, cloud saves, save backups and more actions,
    /// grouped so they never strand one behind the primary button.
    pub(super) fn render_tools(&self, game: &Arc<GameInfo>, cx: &mut Context<Self>) -> AnyElement {
        let fav = models(cx).library.read(cx).is_favourite(&self.id);
        let settings_id = self.id.clone();
        let saves_id = self.id.clone();
        let menu_id = self.id.clone();
        let shortcuts = self.shortcuts_exist;
        let store_url = self.store_url(game);
        let page = cx.entity().downgrade();
        let store_supports = backend(cx)
            .store(self.id.runner)
            .is_some_and(|s| s.supports_cloud_saves());
        let cloud = saves::CloudSupport::of(game, store_supports);
        let fav_color = legible(
            cx.theme().warning,
            &[cx.theme().secondary],
            ICON_CONTRAST,
            cx,
        );
        let show_left_off = self.panel != Some(super::GamePanel::Drawer);
        let has_note = models(cx)
            .library
            .read(cx)
            .user
            .left_off
            .contains_key(&self.id.key());
        let (lo_id, lo_title) = (self.id.clone(), game.title.clone());
        h_flex()
            .gap_2()
            .items_center()
            .flex_wrap()
            .child(irori_ui::play_status::button(
                "game-play-status",
                &self.id,
                cx,
            ))
            .child(
                Button::new("game-favourite")
                    .outline()
                    .rounded(PILL)
                    .icon(if fav {
                        Icon::new(IconName::StarFill).text_color(fav_color)
                    } else {
                        Icon::new(IconName::Star)
                    })
                    .accessibility_label(if fav {
                        t("game.hero.favourite")
                    } else {
                        t("game.hero.add_favourite")
                    })
                    .tooltip(if fav {
                        t("game.hero.favourite")
                    } else {
                        t("game.hero.add_favourite")
                    })
                    .selected(fav)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_favourite(cx))),
            )
            .when_some(ops::settings_section(&self.id), |row, section| {
                row.child(
                    Button::new("game-settings")
                        .outline()
                        .rounded(PILL)
                        .icon(IconName::Settings2)
                        .accessibility_label(t("game.hero.settings"))
                        .tooltip(t("game.hero.settings"))
                        .on_click(move |_, _, cx| ops::open_settings(&settings_id, section, cx)),
                )
            })
            .when(cloud.offers_sheet(), |row| {
                let tooltip = cloud
                    .explanation(game)
                    .unwrap_or_else(|| t("game.hero.cloud_saves").to_string());
                row.child(
                    Button::new("game-cloud-saves")
                        .outline()
                        .rounded(PILL)
                        .icon(IconName::Cloud)
                        .accessibility_label(t("game.hero.cloud_saves"))
                        .tooltip(tooltip)
                        .disabled(cloud != saves::CloudSupport::Supported)
                        .on_click(move |_, window, cx| {
                            saves::open_cloud_saves_sheet(saves_id.clone(), window, cx)
                        }),
                )
            })
            .when(irori_ui::save_backups::offers_backups(game), |row| {
                let id = self.id.clone();
                row.child(
                    Button::new("game-save-backups")
                        .outline()
                        .rounded(PILL)
                        .icon(IconName::DatabaseBackup)
                        .accessibility_label(t("game.hero.save_backups"))
                        .tooltip(t("game.hero.save_backups"))
                        .on_click(move |_, window, cx| {
                            irori_ui::save_backups::open_save_backups_sheet(id.clone(), window, cx)
                        }),
                )
            })
            .when(show_left_off, |row| {
                let k = if has_note {
                    "game.left_off.edit_short"
                } else {
                    "game.left_off.title"
                };
                let mut b = Button::new("game-left-off").outline().small().rounded(PILL);
                b = b
                    .icon(IconName::Bookmark)
                    .label(t(k))
                    .tooltip(t("game.left_off.edit"));
                row.child(b.on_click(move |_, w, cx| {
                    irori_ui::journal::open_left_off_editor(lo_id.clone(), &lo_title, w, cx);
                }))
            })
            .child({
                let anchor_bottom = self.more_anchor_bottom.clone();
                let measure_anchor = self.more_anchor_bottom.clone();
                let anchor_measure = canvas(
                    move |bounds, _, _| {
                        measure_anchor.set(Some(bounds.bottom()));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full();
                div()
                    .relative()
                    .debug_selector(|| "game-more-trigger".into())
                    .child(anchor_measure)
                    .child(
                        Button::new("game-more")
                            .outline()
                            .rounded(PILL)
                            .icon(IconName::Ellipsis)
                            .accessibility_label(t("game.hero.more_actions"))
                            .tooltip(t("game.hero.more_actions"))
                            .dropdown_menu(move |menu, window, cx| {
                                let menu = super::menu::build_menu(
                                    menu,
                                    &menu_id,
                                    super::menu::MenuOptions {
                                        shortcuts_exist: shortcuts,
                                        store_url: store_url.clone(),
                                        page: Some(page.clone()),
                                        in_recent: false,
                                        anchor_bottom: anchor_bottom.get(),
                                    },
                                    window,
                                    cx,
                                );
                                super::menu::rating_submenu(menu, &menu_id, window, cx)
                            }),
                    )
            })
            .into_any_element()
    }

    /// Interactive 5-star row shared by the KPI strip and Drawer.
    pub(super) fn rating_stars(
        &self,
        prefix: &'static str,
        surfaces: &[Hsla],
        cx: &Context<Self>,
    ) -> (u8, AnyElement) {
        let current = models(cx).library.read(cx).rating(&self.id).unwrap_or(0);
        let lit = legible(cx.theme().warning, surfaces, ICON_CONTRAST, cx);
        let unlit = legible(cx.theme().muted_foreground, surfaces, ICON_CONTRAST, cx);
        let stars = (1..=MAX_RATING).map(|stars| {
            let on = stars <= current;
            let id = self.id.clone();
            Button::new((prefix, stars as usize))
                .ghost()
                .xsmall()
                .icon(
                    Icon::new(if on {
                        IconName::StarFill
                    } else {
                        IconName::Star
                    })
                    .text_color(if on { lit } else { unlit }),
                )
                .accessibility_label(rate_label(stars))
                .tooltip(if stars == current {
                    t("game.rating.clear")
                } else {
                    rate_label(stars)
                })
                .on_click(move |_, _, cx| {
                    let next = (stars != current).then_some(stars);
                    ops::set_rating(&id, next, cx);
                })
        });
        (
            current,
            h_flex().gap_0p5().children(stars).into_any_element(),
        )
    }

    /// "Your rating" and five stars (kept for [`GamePanel::Drawer`]).
    pub(super) fn render_rating(&self, cx: &mut Context<Self>) -> AnyElement {
        let (_, stars) = self.rating_stars("game-rating", &self.ink.surfaces, cx);
        h_flex()
            .w_full()
            .gap_2()
            .justify_between()
            .flex_wrap()
            .child(
                div()
                    .text_xs()
                    .text_color(self.ink.muted)
                    .child(t("game.rating.label")),
            )
            .child(stars)
            .into_any_element()
    }

    /// Slim bar pinned to the top once the hero action bar scrolls away.
    pub(super) fn render_sticky_bar(
        &mut self,
        game: &Arc<GameInfo>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let action = self.primary_action(cx).unwrap_or(PrimaryAction::Install);
        let primary = match action {
            PrimaryAction::Play => self.render_play_pill(false, true, cx),
            other => self.render_primary(other, game, false, cx),
        };
        let thumb = game.cover_art().and_then(|u| art_img(u, 96, false, cx));
        let fav = models(cx).library.read(cx).is_favourite(&self.id);
        let th = cx.theme();
        let (bg, border, muted) = (th.background, th.border, th.muted_foreground);
        let fc = legible(th.warning, &[th.secondary], ICON_CONTRAST, cx);
        let (sid, sub) = (self.id.clone(), self.sticky_subtitle(game));
        let (on_k, off_k) = ("game.hero.favourite", "game.hero.add_favourite");
        let fk = if fav { on_k } else { off_k };
        let fi = if fav {
            IconName::StarFill
        } else {
            IconName::Star
        };
        let fi = Icon::new(fi).when(fav, |i| i.text_color(fc));
        let mut fav_btn = Button::new("sticky-favourite").outline().rounded(PILL);
        fav_btn = fav_btn.icon(fi).accessibility_label(t(fk)).selected(fav);
        let fav_btn = fav_btn.on_click(cx.listener(|this, _, _, cx| this.toggle_favourite(cx)));
        let mut title = div().min_w_0().truncate().text_sm().font_semibold();
        title = title.child(game.title.clone());
        let mut meta = v_flex().flex_1().min_w_0().child(title);
        if let Some(s) = sub {
            let m = div().min_w_0().truncate().text_xs().text_color(muted);
            meta = meta.child(m.child(s));
        }
        let mut acts = h_flex().flex_shrink_0().items_center().gap_2();
        acts = acts.child(fav_btn);
        if let Some(sec) = ops::settings_section(&self.id) {
            let mut b = Button::new("sticky-settings").outline().rounded(PILL);
            b = b.icon(IconName::Settings2);
            b = b.accessibility_label(t("game.hero.settings"));
            acts = acts.child(b.on_click(move |_, _, cx| ops::open_settings(&sid, sec, cx)));
        }
        let page_rem = self
            .page_rem(window)
            .unwrap_or(super::PAGE_DEFAULT_WIDTH_REM);
        let pad_x = super::page_pad_x_rem(page_rem);
        let mut inner = h_flex().w_full().px(rems(pad_x)).py_2();
        inner = inner.items_center().gap_3();
        if let Some(img) = thumb {
            let mut i = img.image_cache(&self.image_cache).flex_shrink_0();
            i = i.h(rems(2.75)).w(rems(1.85)).rounded_sm().border_1();
            inner = inner.child(i.border_color(border).object_fit(ObjectFit::Cover));
        }
        let mut bar = div().id("game-sticky-bar").absolute().top_0();
        bar = bar.left_0().right_0().bg(bg).border_b_1();
        bar = bar.border_color(border).shadow_md();
        bar = bar.child(inner.child(meta).child(acts.child(primary)));
        irori_ui::motion::drop_in("game-sticky-bar-in", bar, STICKY_DROP_PX)
    }

    fn sticky_subtitle(&self, game: &GameInfo) -> Option<String> {
        let mut parts = vec![game.runner().store_name().to_string()];
        if let Some(tier) = self.compat.ready().and_then(|c| c.protondb_tier.as_deref()) {
            let lbl = super::compat::tier_label(tier);
            parts.push(t_args("game.header.protondb", &[("tier", &lbl)]).to_string());
        }
        parts.extend(self.install_size_badge(game).map(String::from));
        Some(parts.join(" · "))
    }

    fn store_url(&self, game: &GameInfo) -> Option<String> {
        self.extra
            .ready()
            .and_then(|e| e.store_url.clone())
            .or_else(|| game.store_url.clone())
    }

    /// The primary action and its companions, side by side or, `stacked`,
    /// one above the other at the column's width.
    pub(super) fn render_primary(
        &mut self,
        action: PrimaryAction,
        game: &GameInfo,
        stacked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = self.id.clone();
        let row: Div = if stacked {
            v_flex().gap_2()
        } else {
            h_flex().gap_2()
        };
        match action {
            PrimaryAction::Install => row
                .child(
                    Button::new("primary-action")
                        .primary()
                        .large()
                        .icon(IconName::Download)
                        .label(if id.runner.manages_installs() {
                            t("game.common.install_ellipsis")
                        } else {
                            t_args(
                                "game.menu.install_in_client",
                                &[("store", id.runner.store_name())],
                            )
                        })
                        .on_click(cx.listener(|this, _, window, cx| this.run_primary(window, cx))),
                )
                .into_any_element(),
            PrimaryAction::Play => row
                .child(self.render_play_button(stacked, cx))
                .when(stacked && self.launch_options.len() > 1, |r| {
                    r.child(
                        Select::new(&self.launch_select)
                            .placeholder(t("game.hero.launch_option_placeholder")),
                    )
                })
                .into_any_element(),
            PrimaryAction::Update => row
                .child(
                    Button::new("primary-action")
                        .primary()
                        .large()
                        .icon(IconName::CloudDownload)
                        .label(t("game.action.update"))
                        .on_click(cx.listener(|this, _, window, cx| this.run_primary(window, cx))),
                )
                .child(
                    Button::new("play-without-update")
                        .large()
                        .outline()
                        .icon(IconName::Play)
                        .label(t("game.action.play"))
                        .tooltip(t("game.hero.play_without_update"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let params = LaunchParams {
                                option: this.selected_option.clone(),
                                skip_version_check: true,
                                ..Default::default()
                            };
                            this.play_with(params, window, cx);
                        })),
                )
                .into_any_element(),
            PrimaryAction::Stop => row
                .child({
                    let id = id.clone();
                    Button::new("back-to-game")
                        .debug_selector(|| "back-to-game".into())
                        .primary()
                        .large()
                        .icon(IconName::AppWindow)
                        .label(t("game.hero.back_to_game"))
                        .tooltip(t("game.hero.back_to_game_tooltip"))
                        .on_click(move |_, window, cx| {
                            irori_ui::game_window::back_to_game(id.clone(), window, cx)
                        })
                })
                .child(
                    Button::new("primary-action")
                        .large()
                        .icon(IconName::Square)
                        .label(t("game.action.stop"))
                        .loading(self.pending.contains("stop"))
                        .on_click(cx.listener(|this, _, window, cx| this.run_primary(window, cx))),
                )
                .child(
                    Button::new("running-log")
                        .large()
                        .ghost()
                        .icon(IconName::ScrollText)
                        .label(t("game.menu.open_log"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            crate::open_log_sheet(this.id.clone(), window, cx)
                        })),
                )
                .into_any_element(),
            PrimaryAction::Launching => row
                .child(
                    Button::new("primary-action")
                        .primary()
                        .large()
                        .label(t("game.action.launching"))
                        .loading(true)
                        .disabled(true),
                )
                .child(
                    Button::new("cancel-launch")
                        .debug_selector(|| "cancel-launch".into())
                        .large()
                        .ghost()
                        .icon(IconName::X)
                        .label(t("game.hero.cancel_launch"))
                        .tooltip(t("game.hero.cancel_launch_tooltip"))
                        .on_click(move |_, _, cx| ops::cancel_launch(&id, cx)),
                )
                .into_any_element(),
            PrimaryAction::Downloading { update } => row
                .child(
                    Button::new("primary-action")
                        .large()
                        .outline()
                        .icon(IconName::Pause)
                        .label(t("game.hero.pause"))
                        .tooltip(t("game.hero.pause_tooltip"))
                        .on_click(|_, _, cx| ops::pause_downloads(cx)),
                )
                .child(
                    Button::new("cancel-download")
                        .large()
                        .ghost()
                        .icon(IconName::X)
                        .label(if update {
                            t("game.hero.cancel_update")
                        } else {
                            t("game.hero.cancel_install")
                        })
                        .on_click(move |_, window, cx| {
                            if update {
                                ops::cancel_download(&id, true, cx);
                            } else {
                                manage::open_cancel_download_dialog(id.clone(), window, cx);
                            }
                        }),
                )
                .into_any_element(),
            PrimaryAction::Resume => {
                let installed = game.is_installed;
                row.child(
                    Button::new("primary-action")
                        .primary()
                        .large()
                        .icon(IconName::Play)
                        .label(t("game.action.resume"))
                        .on_click(cx.listener(|this, _, window, cx| this.run_primary(window, cx))),
                )
                .child(
                    Button::new("cancel-download")
                        .large()
                        .ghost()
                        .icon(IconName::X)
                        .label(t("game.hero.cancel_install"))
                        .on_click(move |_, window, cx| {
                            if installed {
                                ops::cancel_download(&id, true, cx);
                            } else {
                                manage::open_cancel_download_dialog(id.clone(), window, cx);
                            }
                        }),
                )
                .into_any_element()
            }
            PrimaryAction::Queued => {
                let position = models(cx)
                    .downloads
                    .read(cx)
                    .queue
                    .active
                    .iter()
                    .position(|i| i.id == self.id);
                row.child(
                    Button::new("primary-action")
                        .large()
                        .outline()
                        .icon(IconName::X)
                        .label(t("game.action.remove_from_queue"))
                        .on_click(cx.listener(|this, _, window, cx| this.run_primary(window, cx))),
                )
                .when_some(position, |r, p| {
                    r.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(t_args(
                                "game.hero.queue_position",
                                &[("position", &(p + 1).to_string())],
                            )),
                    )
                })
                .into_any_element()
            }
            PrimaryAction::Busy(kind) => row
                .child(
                    Button::new("primary-action")
                        .large()
                        .label(crate::i18n::status_label(kind))
                        .loading(true)
                        .disabled(true),
                )
                .into_any_element(),
            PrimaryAction::Missing => row
                .child(
                    Button::new("primary-action")
                        .primary()
                        .large()
                        .icon(IconName::FolderSearch)
                        .label(t("game.action.locate_files"))
                        .on_click(cx.listener(|this, _, window, cx| this.run_primary(window, cx))),
                )
                .into_any_element(),
            PrimaryAction::NotInstallable | PrimaryAction::Unsupported => row
                .child(
                    Button::new("primary-action")
                        .large()
                        .icon(IconName::Ban)
                        .label(action.label())
                        .disabled(true),
                )
                .into_any_element(),
        }
    }

    /// Play as a pill in the theme's text colour, the inverse of the page, so
    /// the main action stands out over any art in light themes and dark.
    /// gpui-kit's own buttons only take translucent custom fills.
    fn render_play_pill(&self, stacked: bool, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (fill, ink) = (theme.foreground, theme.background);
        let label = t("game.action.play");
        div()
            .id("primary-action")
            .role(Role::Button)
            .aria_label(label.clone())
            .keyboard_focusable(cx)
            .when_else(stacked, |d| d.flex_1().min_w_0(), |d| d.flex_shrink_0())
            .h(rems(if compact { 2.25 } else { 2.75 }))
            .when_else(compact, |d| d.px_4().text_sm(), |d| d.px_6())
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .rounded(PILL)
            .bg(fill)
            .text_color(ink)
            .font_semibold()
            .shadow_md()
            .cursor_pointer()
            .hover(|s| s.bg(fill.opacity(0.88)))
            .active(|s| s.bg(fill.opacity(0.76)))
            .child(Icon::new(IconName::Play).text_color(ink))
            .child(div().min_w_0().truncate().child(label))
            .on_click(cx.listener(|this, _, window, cx| this.run_primary(window, cx)))
            .into_any_element()
    }

    /// Play as a split button: launch options (when the store offers
    /// several), the user's own actions and one-off variants (verbose logs,
    /// no update check).
    fn render_play_button(&self, stacked: bool, cx: &mut Context<Self>) -> AnyElement {
        let play = self.render_play_pill(stacked, false, cx);
        let page = cx.entity();
        let options = if self.launch_options.len() > 1 {
            self.launch_options.clone()
        } else {
            Vec::new()
        };
        let has_actions = !irori_ui::user_actions::list(&self.id, cx).is_empty();
        if options.is_empty() && !has_actions && !self.id.runner.manages_installs() {
            return play;
        }
        let current = self.selected_option.clone();
        let emulated = self.id.runner == irori_core::Runner::Emulation;
        let id = self.id.clone();
        let more = Button::new("play-with")
            .outline()
            .rounded(PILL)
            .large()
            .icon(IconName::ChevronDown)
            .accessibility_label(t("game.hero.play_with"))
            .tooltip(t("game.hero.play_with"))
            .dropdown_menu(move |mut menu, _, cx| {
                menu = menu.label(t("game.hero.play_with"));
                for option in &options {
                    let page = page.clone();
                    let chosen = option.clone();
                    menu = menu.item(
                        PopupMenuItem::new(option.label())
                            .checked(current.as_ref() == Some(option))
                            .on_click(move |_, window, cx| {
                                let chosen = chosen.clone();
                                page.update(cx, |p, cx| p.play(Some(chosen), window, cx));
                            }),
                    );
                }
                if !options.is_empty() {
                    menu = menu.separator();
                }
                if emulated {
                    let id = id.clone();
                    menu = menu
                        .item(
                            PopupMenuItem::new(t("game.play_with.menu"))
                                .icon(IconName::Joystick)
                                .on_click(move |_, window, cx| {
                                    crate::open_play_with_dialog(id.clone(), window, cx)
                                }),
                        )
                        .separator();
                }
                menu = irori_ui::user_actions::menu_items(menu, &id, true, cx).separator();
                for (label, icon, params) in super::menu::PLAY_VARIANTS {
                    let page = page.clone();
                    let option = current.clone();
                    menu = menu.item(PopupMenuItem::new(t(label)).icon(icon).on_click(
                        move |_, window, cx| {
                            let p = params(LaunchParams {
                                option: option.clone(),
                                ..Default::default()
                            });
                            page.update(cx, |page, cx| page.play_with(p, window, cx));
                        },
                    ));
                }
                menu
            });
        h_flex()
            .when(stacked, |r| r.w_full())
            .items_center()
            .gap_2()
            .child(play)
            .child(more)
            .into_any_element()
    }

    /// Progress, busy detail or hints below the actions.
    pub(super) fn render_status_line(
        &self,
        game: &GameInfo,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let m = models(cx);
        let status = m.statuses.read(cx).get(&self.id).cloned();
        if let Some(status) = status.filter(|s| {
            s.kind.is_busy() && !matches!(s.kind, StatusKind::Playing | StatusKind::Queued)
        }) {
            return Some(
                div()
                    .max_w(rems(36.))
                    .child(ProgressSummary::new("game-progress", status))
                    .into_any_element(),
            );
        }
        let muted = cx.theme().muted_foreground;
        let online = m.accounts.read(cx).online;
        if game.is_installed && !online && !game.can_run_offline {
            return Some(
                h_flex()
                    .gap_2()
                    .text_sm()
                    .text_color(cx.theme().warning)
                    .child(Icon::new(IconName::WifiOff).small())
                    .child(t("game.page.offline_warning"))
                    .into_any_element(),
            );
        }
        if game.runner() == irori_core::Runner::Sideload
            && !game.is_installed
            && game.browser_url.is_none()
        {
            let path = game
                .install
                .as_ref()
                .map(|i| i.executable.clone())
                .unwrap_or_default();
            return Some(
                div()
                    .text_sm()
                    .text_color(cx.theme().warning)
                    .child(t_args("game.hero.program_missing", &[("path", &path)]))
                    .into_any_element(),
            );
        }
        if !self.files_available && game.is_installed {
            let path = game
                .install_path()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            return Some(
                div()
                    .text_sm()
                    .text_color(cx.theme().warning)
                    .child(t_args("game.hero.files_missing", &[("path", &path)]))
                    .into_any_element(),
            );
        }
        if game.is_installed && online && !game.can_run_offline {
            return Some(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(t("game.hero.needs_connection"))
                    .into_any_element(),
            );
        }
        None
    }
}

/// Opens the game's own page, from the library's views of it.
pub(super) fn open_page_button(id: &irori_core::GameId) -> Button {
    let id = id.clone();
    Button::new("game-open-page")
        .ghost()
        .icon(IconName::Maximize2)
        .label(t("game.panel.open_page"))
        .on_click(move |_, _, cx| irori_ui::navigate(irori_ui::Route::Game(id.clone()), cx))
}

/// Returns to where the page was opened from: the library when that is where
/// the user came from or there is no history (opened from a link), "Back"
/// otherwise.
fn back_button(cx: &App) -> Button {
    let previous = irori_ui::nav::navigator(cx).read(cx).previous().cloned();
    let button = Button::new("game-back").ghost().icon(IconName::ArrowLeft);
    match previous {
        None => button
            .label(t("game.page.library"))
            .tooltip(t("game.page.back_to_library"))
            .on_click(|_, _, cx| irori_ui::navigate(irori_ui::Route::Library, cx)),
        Some(route) => button
            .label(if route == irori_ui::Route::Library {
                t("game.page.library")
            } else {
                t("game.page.back")
            })
            .tooltip(t("game.page.back"))
            .on_click(|_, _, cx| irori_ui::nav::go_back(cx)),
    }
}
