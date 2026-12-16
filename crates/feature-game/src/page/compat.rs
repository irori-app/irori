//! Compatibility panel: ProtonDB, Steam Deck, PCGamingWiki's PC facts,
//! anticheat, HowLongToBeat, review scores and known fixes, from the
//! installed compatibility provider.

use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::link::Link;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, InteractiveElement as _, IntoElement, ParentElement,
    Role, SharedString, Styled, Window, div, rems,
};
use irori_core::GameInfo;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};

use super::{GamePage, InfoTab};
use crate::hooks::{
    self, AnticheatReport, AnticheatStatus, CompatibilityInfo, PcFeatures, SteamDeckStatus,
};
use crate::load::Load;

fn row(label: SharedString, value: impl IntoElement, cx: &App) -> AnyElement {
    h_flex()
        .w_full()
        .gap_3()
        .justify_between()
        .text_sm()
        .child(
            div()
                .flex_shrink_0()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(div().min_w_0().child(value))
        .into_any_element()
}

fn link(id: &'static str, url: &str, label: impl Into<SharedString>) -> AnyElement {
    match irori_ui::web_url(url) {
        Some(url) => Link::new(id)
            .href(url)
            .child(label.into())
            .into_any_element(),
        None => div().child(label.into()).into_any_element(),
    }
}

pub(super) fn hours(h: Option<f32>) -> String {
    match h {
        Some(h) if h > 0.0 => {
            t_args("game.compat.hours", &[("hours", &format!("{h:.0}"))]).to_string()
        }
        _ => "–".into(),
    }
}

/// Short label of a ProtonDB tier ("gold" → "Gold").
pub(crate) fn tier_label(tier: &str) -> String {
    let mut c = tier.chars();
    match c.next() {
        Some(f) => f
            .to_uppercase()
            .chain(c.flat_map(|c| c.to_lowercase()))
            .collect(),
        None => String::new(),
    }
}

/// Accent colour for a ProtonDB tier string.
pub(super) fn protondb_tier_accent(tier: &str, cx: &App) -> gpui_kit::Hsla {
    let th = cx.theme();
    match tier.to_ascii_lowercase().as_str() {
        "platinum" | "gold" | "native" => th.success,
        "silver" | "bronze" => th.warning,
        "borked" => th.danger,
        _ => th.muted_foreground,
    }
}

/// Legible foreground colour for a ProtonDB tier over `surface`.
pub(super) fn protondb_tier_fg(tier: &str, surface: gpui_kit::Hsla, cx: &App) -> gpui_kit::Hsla {
    legible(
        protondb_tier_accent(tier, cx),
        &[surface],
        TEXT_CONTRAST,
        cx,
    )
}

/// Hero-facing compatibility fields merged from full `compat` (preferred) and
/// the fast-path `quick_compat` preview while full data is still loading.
pub(super) struct HeroCompat<'a> {
    pub(super) protondb_tier: Option<&'a str>,
    pub(super) protondb_url: Option<&'a str>,
    pub(super) steam_deck: Option<SteamDeckStatus>,
    pub(super) anticheat: Option<&'a AnticheatReport>,
    pub(super) score: Option<(u8, Option<&'a str>)>,
}

impl GamePage {
    /// Read the compatibility data again (after the HowLongToBeat match
    /// changed).
    pub(super) fn reload_compat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.compat = Load::Idle;
        self.quick_compat = None;
        self.load_compat(window, cx);
        cx.notify();
    }

    pub(super) fn load_compat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game) = self.game.clone() else {
            return;
        };
        // PC compatibility data (ProtonDB, Steam Deck) says nothing about
        // emulated games, and for an added game a title match would be
        // another game, unless the user linked it to its Steam app.
        let linked = matches!(self.steam_link, irori_services::SteamLink::Chosen(_));
        match game.runner() {
            irori_core::Runner::Emulation => return,
            irori_core::Runner::Sideload if !linked => return,
            _ => {}
        }
        let Some(task) = hooks::fetch_compatibility(game.clone(), cx) else {
            return;
        };
        self.compat = Load::Loading;
        self.quick_compat = None;
        if !hooks::has_custom_compatibility(cx) {
            let b = backend(cx);
            let quick_game = game.clone();
            let steam_app = self.steam_link.app_id().map(|id| id.to_string());
            let quick_task = irori_ui::run(cx, async move {
                let quick = b.fetch_compat(&quick_game).await.and_then(|compat| {
                    crate::compat_source::quick_from_steam(
                        &quick_game.title,
                        steam_app.as_deref(),
                        &compat,
                    )
                });
                Ok(quick)
            });
            cx.spawn_in(window, async move |this, cx| {
                if let Ok(Some(quick)) = quick_task.await {
                    let _ = this.update(cx, |this, cx| {
                        if this.compat.ready().is_none() {
                            this.quick_compat = Some(quick);
                            cx.notify();
                        }
                    });
                }
            })
            .detach();
        }
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                let result = match result {
                    Ok(mut info) => {
                        crate::recomp_setup::merge_compat(&this.id, &mut info, cx);
                        Ok(info)
                    }
                    Err(err) => {
                        let mut fallback = CompatibilityInfo::default();
                        if crate::recomp_setup::merge_compat(&this.id, &mut fallback, cx) {
                            Ok(fallback)
                        } else {
                            Err(err)
                        }
                    }
                };
                this.compat = Load::from_result(result);
                if this.compat.ready().is_some() {
                    this.quick_compat = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Hero badge data: prefers full `compat`, falling back to `quick_compat`
    /// so ProtonDB and Steam Deck pills render before HLTB/PCGamingWiki finish.
    pub(super) fn hero_compat(&self) -> HeroCompat<'_> {
        let full = self.compat.ready();
        let quick = self.quick_compat.as_ref();
        HeroCompat {
            protondb_tier: full
                .and_then(|c| c.protondb_tier.as_deref())
                .or_else(|| quick.and_then(|q| q.protondb_tier.as_deref())),
            protondb_url: full
                .and_then(|c| c.protondb_url.as_deref())
                .or_else(|| quick.and_then(|q| q.protondb_url.as_deref())),
            steam_deck: full
                .and_then(|c| c.steam_deck)
                .or_else(|| quick.and_then(|q| q.steam_deck)),
            anticheat: full.and_then(|c| c.anticheat.as_ref()),
            score: full
                .and_then(|c| c.scores.first())
                .map(|s| (s.score, s.url.as_deref())),
        }
    }

    /// Whether there is a Compatibility tab: only when the loaded report adds
    /// details beyond the Hero badges and HowLongToBeat summary (PCGamingWiki
    /// facts, anti-cheat report, known fixes, or wiki notes).
    pub(super) fn has_compat(&self) -> bool {
        self.compat
            .ready()
            .is_some_and(CompatibilityInfo::has_extra_details)
    }

    /// Compatibility and score chips for the Hero: jump to
    /// [`InfoTab::Compatibility`] when extra details exist, or open external
    /// ProtonDB/score links directly.
    pub(super) fn render_compat_badges(
        &self,
        game: &GameInfo,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let th = cx.theme();
        let (ok, warn, bad, mfg) = (th.success, th.warning, th.danger, th.muted_foreground);
        let (bdr, hov) = (th.border, th.secondary_hover);
        let (ink, can_jump) = (self.ink, self.has_compat());
        let hc = self.hero_compat();
        let link = |url: Option<&str>| {
            if can_jump {
                Some(None)
            } else {
                url.and_then(irori_ui::web_url).map(Some)
            }
        };
        let mut specs = Vec::new();
        if let Some(tier) = hc.protondb_tier {
            let accent = protondb_tier_accent(tier, cx);
            let t_s = tier_label(tier);
            let aria = t_args("game.header.protondb", &[("tier", &t_s)]);
            let fg = legible(accent, &[ink.panel], TEXT_CONTRAST, cx);
            let icon = irori_ui::components::protondb_icon()
                .size(rems(0.75))
                .text_color(fg)
                .into_any_element();
            specs.push((
                "hero-badge-protondb",
                SharedString::from(t_s),
                Some(aria),
                accent.opacity(0.45),
                fg,
                Some(icon),
                link(hc.protondb_url),
            ));
        }
        if let Some(deck) = hc.steam_deck.filter(|d| *d != SteamDeckStatus::Unknown) {
            let (icon, acc) = match deck {
                SteamDeckStatus::Verified => (IconName::CircleCheck, ok),
                SteamDeckStatus::Playable => (IconName::Info, warn),
                SteamDeckStatus::Unsupported => (IconName::Ban, bad),
                SteamDeckStatus::Unknown => (IconName::Info, mfg),
            };
            let lbl = t_args("game.header.deck", &[("status", &deck.label())]);
            let ic = Icon::new(icon).xsmall().text_color(acc).into_any_element();
            specs.push((
                "hero-badge-deck",
                lbl,
                None,
                bdr,
                ink.text,
                Some(ic),
                can_jump.then_some(None),
            ));
        }
        if let Some(ac) = hc.anticheat
            && matches!(ac.status, AnticheatStatus::Broken | AnticheatStatus::Denied)
        {
            let fg = legible(bad, &[ink.panel], TEXT_CONTRAST, cx);
            let lbl = format!("{} · {}", t("game.compat.anticheat"), ac.status.label()).into();
            specs.push((
                "hero-badge-anticheat",
                lbl,
                None,
                bad.opacity(0.45),
                fg,
                None,
                can_jump.then_some(None),
            ));
        }
        let e_sc = self
            .extra
            .ready()
            .and_then(|e| e.score.as_ref())
            .map(|s| s.score);
        if let Some(s) = hc.score.map(|(v, _)| v).or(e_sc).or(game.rating) {
            let acc = match s {
                75.. => ok,
                50..75 => warn,
                _ => bad,
            };
            let fg = legible(acc, &[ink.panel], TEXT_CONTRAST, cx);
            let act = link(hc.score.and_then(|(_, u)| u));
            specs.push((
                "hero-badge-score",
                s.to_string().into(),
                None,
                acc.opacity(0.45),
                fg,
                None,
                act,
            ));
        }
        let mut out = Vec::new();
        for (id, lbl, tip, b, fg, lead, action) in specs {
            let accessible = tip.clone().unwrap_or_else(|| lbl.clone());
            let mut el = h_flex().id(id).items_center().gap_1p5();
            el = el.debug_selector(move || id.into());
            el = el.px_2p5().py_0p5().rounded_full().bg(ink.panel);
            el = el.border_1().border_color(b).text_xs().font_semibold();
            el = el.text_color(fg).children(lead).child(lbl);
            if let Some(tip) = tip {
                el = el.tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                });
            }
            if let Some(url) = action {
                el = el
                    .role(Role::Button)
                    .aria_label(accessible)
                    .keyboard_focusable(cx);
                el = el.cursor_pointer().hover(move |s| s.bg(hov));
                el = match url {
                    Some(u) => el.on_click(move |_, _, cx| cx.open_url(&u)),
                    None => el.on_click(cx.listener(|this, _, w, cx| {
                        this.jump_to_tab(InfoTab::Compatibility, w, cx);
                    })),
                };
            }
            out.push(el.into_any_element());
        }
        let extra_has_vac = self.extra.ready().is_some_and(|e| e.has_vac);
        if let Some(reason) = backend(cx).steam_aurelia_vac_fallback(&self.id, extra_has_vac) {
            let fg = legible(warn, &[ink.panel], TEXT_CONTRAST, cx);
            let lbl = t("game.hero.aurelia_vac_fallback_badge");
            let tip = match reason {
                irori_services::workshop::SteamVacFallback::Vac => {
                    t("game.hero.aurelia_vac_fallback_tip")
                }
                irori_services::workshop::SteamVacFallback::AntiCheat(products) => t_args(
                    "game.hero.aurelia_anticheat_fallback_tip",
                    &[("products", &products.join(", "))],
                ),
            };
            let ic = Icon::new(IconName::ShieldCheck)
                .xsmall()
                .text_color(fg)
                .into_any_element();
            out.push(
                h_flex()
                    .id("hero-badge-aurelia-vac-fallback")
                    .debug_selector(|| "hero-badge-aurelia-vac-fallback".into())
                    .items_center()
                    .gap_1p5()
                    .px_2p5()
                    .py_0p5()
                    .rounded_full()
                    .bg(ink.panel)
                    .border_1()
                    .border_color(warn.opacity(0.45))
                    .text_xs()
                    .font_semibold()
                    .text_color(fg)
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                    .child(ic)
                    .child(lbl)
                    .into_any_element(),
            );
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
            el = el.px_2p5().py_0p5().rounded_full().bg(ink.panel);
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
                    crate::open_diagnostics(crash_id.clone(), w, cx);
                });
            out.push(el.into_any_element());
        }
        for tag in &game.tags {
            let t = Tag::secondary().xsmall().child(tag.clone());
            out.push(t.into_any_element());
        }
        out
    }

    /// Content of the Compatibility tab.
    pub(super) fn render_compat(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let muted = cx.theme().muted_foreground;
        let note = |text: SharedString| div().text_sm().text_color(muted).child(text);
        let body = match &self.compat {
            Load::Idle => return None,
            Load::Loading => v_flex()
                .gap_2()
                .child(Skeleton::new().h_4().w_full())
                .child(Skeleton::new().h_4().w(rems(12.))),
            Load::Failed(e) => {
                v_flex().child(note(t_args("game.compat.failed", &[("error", e.as_ref())])))
            }
            Load::Ready(info) if info.is_empty() => v_flex().child(note(t("game.compat.empty"))),
            Load::Ready(info) => v_flex().gap_2().children(self.compat_rows(info, cx)),
        };
        Some(body.max_w(rems(40.)).into_any_element())
    }

    fn compat_rows(&self, info: &CompatibilityInfo, cx: &App) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        if let Some(url) = &info.wiki_link {
            rows.push(
                h_flex()
                    .gap_2()
                    .text_sm()
                    .child(
                        Icon::new(IconName::Info)
                            .small()
                            .text_color(cx.theme().info),
                    )
                    .child(link("compat-wiki", url, t("game.compat.wiki_notes")))
                    .into_any_element(),
            );
        }
        if let Some(tier) = &info.protondb_tier {
            let value: AnyElement = match &info.protondb_url {
                Some(url) => link("compat-protondb", url, tier_label(tier)),
                None => div().child(tier_label(tier)).into_any_element(),
            };
            rows.push(row("ProtonDB".into(), value, cx));
        } else if let Some(url) = &info.protondb_url {
            rows.push(row(
                "ProtonDB".into(),
                link("compat-protondb", url, t("game.compat.reports")),
                cx,
            ));
        }
        if let Some(deck) = info.steam_deck {
            let icon = match deck {
                SteamDeckStatus::Verified => IconName::CircleCheck,
                SteamDeckStatus::Playable => IconName::Info,
                SteamDeckStatus::Unsupported => IconName::Ban,
                SteamDeckStatus::Unknown => IconName::CircleQuestionMark,
            };
            rows.push(row(
                "Steam Deck".into(),
                h_flex()
                    .gap_1()
                    .child(Icon::new(icon).small())
                    .child(deck.label()),
                cx,
            ));
        }
        if let Some(pc) = &info.pc {
            rows.extend(self.pc_rows(pc, info.pcgamingwiki_url.as_deref(), cx));
        }
        if let Some(ac) = &info.anticheat {
            let color = match ac.status {
                AnticheatStatus::Broken | AnticheatStatus::Denied => cx.theme().danger,
                AnticheatStatus::Supported | AnticheatStatus::Running => cx.theme().foreground,
                _ => cx.theme().warning,
            };
            let names = if ac.anticheats.is_empty() {
                t("game.compat.anticheat_removed").to_string()
            } else {
                ac.anticheats.join(", ")
            };
            rows.push(row(
                t("game.compat.anticheat"),
                div()
                    .text_color(color)
                    .child(format!("{} · {names}", ac.status.label())),
                cx,
            ));
            if let Some(note) = ac.online_only_note() {
                rows.push(div().text_xs().child(note).into_any_element());
            }
            for (ix, note) in ac.notes.iter().enumerate().take(3) {
                rows.push(
                    div()
                        .id(("anticheat-note", ix))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(note.clone())
                        .into_any_element(),
                );
            }
            if let Some(url) = &ac.reference {
                rows.push(
                    div()
                        .text_xs()
                        .child(link(
                            "compat-anticheat-ref",
                            url,
                            t("game.compat.anticheat_reference"),
                        ))
                        .into_any_element(),
                );
            }
        }
        if let Some(h) = &info.how_long_to_beat {
            let text = format!(
                "{} · {} · {}",
                hours(h.main),
                hours(h.main_extra),
                hours(h.completionist)
            );
            let value: AnyElement = match &h.url {
                Some(url) => link("compat-hltb", url, text),
                None => div().child(text).into_any_element(),
            };
            rows.push(row(t("game.compat.hltb"), value, cx));
            rows.push(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(t("game.compat.hltb_legend"))
                    .into_any_element(),
            );
        }
        if !info.scores.is_empty() {
            let mut line = h_flex().gap_3().flex_wrap();
            for (ix, s) in info.scores.iter().enumerate() {
                let text = format!("{} {}", s.source, s.score);
                line = line.child(match s.url.as_deref().and_then(irori_ui::web_url) {
                    Some(url) => Link::new(("compat-score", ix))
                        .href(url)
                        .child(text)
                        .into_any_element(),
                    None => div().child(text).into_any_element(),
                });
            }
            rows.push(row(t("game.compat.scores"), line, cx));
        }
        if let Some(url) = &info.pcgamingwiki_url {
            rows.push(row(
                "PCGamingWiki".into(),
                link("compat-pcgw", url, t("game.compat.open_page")),
                cx,
            ));
        }
        if !info.known_fixes.is_empty() {
            rows.push(
                v_flex()
                    .gap_1()
                    .pt_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground)
                            .child(t("game.compat.known_fixes")),
                    )
                    .children(
                        info.known_fixes
                            .iter()
                            .enumerate()
                            .map(|(ix, f)| div().id(("known-fix", ix)).text_xs().child(f.clone())),
                    )
                    .into_any_element(),
            );
        }
        rows
    }

    /// PCGamingWiki's PC facts: the features as chips, the engines, the
    /// save folder with a copy button and the page's fixes.
    fn pc_rows(&self, pc: &PcFeatures, page: Option<&str>, cx: &App) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        if !pc.features.is_empty() {
            rows.push(row(
                t("game.compat.pc_features"),
                h_flex().gap_1().flex_wrap().justify_end().children(
                    pc.features
                        .iter()
                        .map(|(f, s)| Tag::secondary().xsmall().child(f.label_with(*s))),
                ),
                cx,
            ));
        }
        if !pc.engines.is_empty() {
            rows.push(row(
                t("game.compat.engine"),
                div().truncate().child(pc.engines.join(", ")),
                cx,
            ));
        }
        if let Some(path) = &pc.save_folder {
            let copied = path.clone();
            rows.push(row(
                t("game.compat.save_folder"),
                h_flex()
                    .gap_1()
                    .min_w_0()
                    .child(div().min_w_0().truncate().text_xs().child(path.clone()))
                    .child(
                        Button::new("compat-copy-save-folder")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Copy)
                            .tooltip(t("game.compat.copy_path"))
                            .on_click(move |_, window, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                                window.push_notification(
                                    Notification::success(t("game.compat.path_copied")),
                                    cx,
                                );
                            }),
                    ),
                cx,
            ));
        }
        if pc.fixes > 0 {
            let count = pc.fixes.to_string();
            let text = t_args(
                if pc.fixes == 1 {
                    "game.compat.wiki_fixes_one"
                } else {
                    "game.compat.wiki_fixes_other"
                },
                &[("count", &count)],
            );
            rows.push(match page {
                Some(url) => div()
                    .text_sm()
                    .child(link("compat-pcgw-fixes", url, text))
                    .into_any_element(),
                None => div().text_sm().child(text).into_any_element(),
            });
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers_and_hours() {
        assert_eq!(tier_label("platinum"), "Platinum");
        assert_eq!(tier_label("GOLD"), "Gold");
        assert_eq!(tier_label(""), "");
        crate::i18n::register();
        assert_eq!(hours(Some(12.4)), "12 h");
        assert_eq!(hours(None), "–");
    }
}
