//! Compatibility panel: ProtonDB, Steam Deck, PCGamingWiki's PC facts,
//! anticheat, HowLongToBeat, review scores and known fixes, from the
//! installed compatibility provider.

use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::link::Link;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement, Role,
    SharedString, Styled, Window, div, rems,
};
use irori_core::GameInfo;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::ui::{pill_shell, skeleton_lines, sm, trunc_xs, xs};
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

fn opt_link(
    id: impl Into<gpui_kit::ElementId>,
    url: Option<&str>,
    label: impl Into<SharedString>,
) -> AnyElement {
    match url.and_then(irori_ui::web_url) {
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
pub(super) fn protondb_tier_accent(tier: &str, cx: &App) -> Hsla {
    let c = UiColors::of(cx);
    match tier.to_ascii_lowercase().as_str() {
        "platinum" | "gold" | "native" => c.success,
        "silver" | "bronze" => c.warning,
        "borked" => c.danger,
        _ => c.muted,
    }
}

/// Legible foreground colour for a ProtonDB tier over `surface`.
pub(super) fn protondb_tier_fg(tier: &str, surface: Hsla, cx: &App) -> Hsla {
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

enum BadgeAction {
    None,
    CompatTab,
    Url(String),
    Diagnostics,
}

impl GamePage {
    /// Read the compatibility data again (after the HowLongToBeat match changed).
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
            let (b, quick_game) = (backend(cx), game.clone());
            let steam_app = self.steam_link.app_id().map(|id| id.to_string());
            let quick_task = irori_ui::run(cx, async move {
                Ok(b.fetch_compat(&quick_game).await.and_then(|compat| {
                    crate::compat_source::quick_from_steam(
                        &quick_game.title,
                        steam_app.as_deref(),
                        &compat,
                    )
                }))
            });
            self.spawn_task(
                quick_task,
                |this, res, _, _| {
                    if let Ok(Some(quick)) = res
                        && this.compat.ready().is_none()
                    {
                        this.quick_compat = Some(quick);
                    }
                },
                window,
                cx,
            );
        }
        self.spawn_task(
            task,
            |this, result, _, cx| {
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
            },
            window,
            cx,
        );
    }

    /// Hero badge data: prefers full `compat`, falling back to `quick_compat`.
    pub(super) fn hero_compat(&self) -> HeroCompat<'_> {
        let (full, quick) = (self.compat.ready(), self.quick_compat.as_ref());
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

    /// Whether there is a Compatibility tab.
    pub(super) fn has_compat(&self) -> bool {
        self.compat
            .ready()
            .is_some_and(CompatibilityInfo::has_extra_details)
    }

    /// Compatibility and score chips for the Hero.
    pub(super) fn render_compat_badges(
        &self,
        game: &GameInfo,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let c = UiColors::of(cx);
        let hov = cx.theme().secondary_hover;
        let (ink, can_jump) = (self.ink, self.has_compat());
        let hc = self.hero_compat();
        let ink_fg = |color| legible(color, &[ink.panel], TEXT_CONTRAST, cx);
        let jump_or_url = |url: Option<&str>| {
            if can_jump {
                BadgeAction::CompatTab
            } else {
                url.and_then(irori_ui::web_url)
                    .map_or(BadgeAction::None, BadgeAction::Url)
            }
        };
        let mut out: Vec<AnyElement> = Vec::new();
        let mut push_badge = |id: &'static str,
                              lbl: SharedString,
                              tip: Option<SharedString>,
                              border: Hsla,
                              fg: Hsla,
                              lead: Option<AnyElement>,
                              action: BadgeAction| {
            let accessible = tip.clone().unwrap_or_else(|| lbl.clone());
            let mut el = pill_shell(ink.panel, border)
                .id(id)
                .debug_selector(move || id.into())
                .gap_1p5()
                .px_2p5()
                .py_0p5()
                .text_xs()
                .font_semibold()
                .text_color(fg)
                .children(lead)
                .child(lbl);
            if let Some(tip) = tip {
                el = el.tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx));
            }
            if !matches!(action, BadgeAction::None) {
                el = el
                    .role(Role::Button)
                    .aria_label(accessible)
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hov));
                el = match action {
                    BadgeAction::Url(u) => el.on_click(move |_, _, cx| cx.open_url(&u)),
                    BadgeAction::CompatTab => el.on_click(cx.listener(|this, _, w, cx| {
                        this.jump_to_tab(InfoTab::Compatibility, w, cx);
                    })),
                    BadgeAction::Diagnostics => {
                        let crash_id = self.id.clone();
                        el.on_click(move |_, w, cx| {
                            crate::open_diagnostics(crash_id.clone(), w, cx);
                        })
                    }
                    BadgeAction::None => el,
                };
            }
            out.push(el.into_any_element());
        };
        let ic = |name, color| {
            Some(
                Icon::new(name)
                    .xsmall()
                    .text_color(color)
                    .into_any_element(),
            )
        };
        if let Some(tier) = hc.protondb_tier {
            let acc = protondb_tier_accent(tier, cx);
            let t_s = tier_label(tier);
            let fg = ink_fg(acc);
            let pdb = irori_ui::components::protondb_icon()
                .size(rems(0.75))
                .text_color(fg)
                .into_any_element();
            push_badge(
                "hero-badge-protondb",
                t_s.clone().into(),
                Some(t_args("game.header.protondb", &[("tier", &t_s)])),
                acc.opacity(0.45),
                fg,
                Some(pdb),
                jump_or_url(hc.protondb_url),
            );
        }
        if let Some(deck) = hc.steam_deck.filter(|d| *d != SteamDeckStatus::Unknown) {
            let (icon, acc) = match deck {
                SteamDeckStatus::Verified => (IconName::CircleCheck, c.success),
                SteamDeckStatus::Playable => (IconName::Info, c.warning),
                SteamDeckStatus::Unsupported => (IconName::Ban, c.danger),
                SteamDeckStatus::Unknown => (IconName::Info, c.muted),
            };
            push_badge(
                "hero-badge-deck",
                t_args("game.header.deck", &[("status", &deck.label())]),
                None,
                c.border,
                ink.text,
                ic(icon, acc),
                jump_or_url(None),
            );
        }
        if let Some(ac) = hc.anticheat
            && matches!(ac.status, AnticheatStatus::Broken | AnticheatStatus::Denied)
        {
            let lbl = format!("{} · {}", t("game.compat.anticheat"), ac.status.label()).into();
            push_badge(
                "hero-badge-anticheat",
                lbl,
                None,
                c.danger.opacity(0.45),
                ink_fg(c.danger),
                None,
                jump_or_url(None),
            );
        }
        let e_sc = self
            .extra
            .ready()
            .and_then(|e| e.score.as_ref())
            .map(|s| s.score);
        if let Some(s) = hc.score.map(|(v, _)| v).or(e_sc).or(game.rating) {
            let acc = match s {
                75.. => c.success,
                50..75 => c.warning,
                _ => c.danger,
            };
            push_badge(
                "hero-badge-score",
                s.to_string().into(),
                None,
                acc.opacity(0.45),
                ink_fg(acc),
                None,
                jump_or_url(hc.score.and_then(|(_, u)| u)),
            );
        }
        let extra_has_vac = self.extra.ready().is_some_and(|e| e.has_vac);
        if let Some(reason) = backend(cx).steam_aurelia_vac_fallback(&self.id, extra_has_vac) {
            let fg = ink_fg(c.warning);
            let tip = match reason {
                irori_services::workshop::SteamVacFallback::Vac => {
                    t("game.hero.aurelia_vac_fallback_tip")
                }
                irori_services::workshop::SteamVacFallback::AntiCheat(products) => t_args(
                    "game.hero.aurelia_anticheat_fallback_tip",
                    &[("products", &products.join(", "))],
                ),
            };
            push_badge(
                "hero-badge-aurelia-vac-fallback",
                t("game.hero.aurelia_vac_fallback_badge"),
                Some(tip),
                c.warning.opacity(0.45),
                fg,
                ic(IconName::ShieldCheck, fg),
                BadgeAction::None,
            );
        }
        if backend(cx).last_crash_diagnosis(&self.id).is_some() {
            let fg = ink_fg(c.danger);
            push_badge(
                "hero-badge-last-crash",
                t("game.hero.last_crash_fix"),
                None,
                c.danger.opacity(0.5),
                fg,
                ic(IconName::Wrench, fg),
                BadgeAction::Diagnostics,
            );
        }
        out.extend(game.tags.iter().map(|tag| {
            Tag::secondary()
                .xsmall()
                .child(tag.clone())
                .into_any_element()
        }));
        out
    }

    /// Content of the Compatibility tab.
    pub(super) fn render_compat(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let muted = UiColors::of(cx).muted;
        let body: AnyElement = match &self.compat {
            Load::Idle => return None,
            Load::Loading => skeleton_lines(&[None, Some(12.)], rems(1.)),
            Load::Failed(e) => sm(
                t_args("game.compat.failed", &[("error", e.as_ref())]),
                muted,
            )
            .into_any_element(),
            Load::Ready(info) if info.is_empty() => {
                sm(t("game.compat.empty"), muted).into_any_element()
            }
            Load::Ready(info) => v_flex()
                .gap_2()
                .children(self.compat_rows(info, cx))
                .into_any_element(),
        };
        Some(div().max_w(rems(40.)).child(body).into_any_element())
    }

    fn compat_rows(&self, info: &CompatibilityInfo, cx: &App) -> Vec<AnyElement> {
        let c = UiColors::of(cx);
        let mut rows = Vec::new();
        if let Some(url) = &info.wiki_link {
            rows.push(
                h_flex()
                    .gap_2()
                    .text_sm()
                    .child(Icon::new(IconName::Info).small().text_color(c.info))
                    .child(opt_link(
                        "compat-wiki",
                        Some(url),
                        t("game.compat.wiki_notes"),
                    ))
                    .into_any_element(),
            );
        }
        if let Some(tier) = &info.protondb_tier {
            let val = opt_link(
                "compat-protondb",
                info.protondb_url.as_deref(),
                tier_label(tier),
            );
            rows.push(row("ProtonDB".into(), val, cx));
        } else if let Some(url) = &info.protondb_url {
            let val = opt_link("compat-protondb", Some(url), t("game.compat.reports"));
            rows.push(row("ProtonDB".into(), val, cx));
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
                AnticheatStatus::Broken | AnticheatStatus::Denied => c.danger,
                AnticheatStatus::Supported | AnticheatStatus::Running => c.fg,
                _ => c.warning,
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
                    xs(note.clone(), c.muted)
                        .id(("anticheat-note", ix))
                        .into_any_element(),
                );
            }
            if let Some(url) = &ac.reference {
                let l = opt_link(
                    "compat-anticheat-ref",
                    Some(url),
                    t("game.compat.anticheat_reference"),
                );
                rows.push(div().text_xs().child(l).into_any_element());
            }
        }
        if let Some(h) = &info.how_long_to_beat {
            let text = format!(
                "{} · {} · {}",
                hours(h.main),
                hours(h.main_extra),
                hours(h.completionist)
            );
            rows.push(row(
                t("game.compat.hltb"),
                opt_link("compat-hltb", h.url.as_deref(), text),
                cx,
            ));
            rows.push(xs(t("game.compat.hltb_legend"), c.muted).into_any_element());
        }
        if !info.scores.is_empty() {
            let line = h_flex()
                .gap_3()
                .flex_wrap()
                .children(info.scores.iter().enumerate().map(|(ix, s)| {
                    opt_link(
                        ("compat-score", ix),
                        s.url.as_deref(),
                        format!("{} {}", s.source, s.score),
                    )
                }));
            rows.push(row(t("game.compat.scores"), line, cx));
        }
        if let Some(url) = &info.pcgamingwiki_url {
            let val = opt_link("compat-pcgw", Some(url), t("game.compat.open_page"));
            rows.push(row("PCGamingWiki".into(), val, cx));
        }
        if !info.known_fixes.is_empty() {
            rows.push(
                v_flex()
                    .gap_1()
                    .pt_2()
                    .child(xs(t("game.compat.known_fixes"), c.muted).font_semibold())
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

    /// PCGamingWiki's PC facts.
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
            rows.push(row(
                t("game.compat.save_folder"),
                h_flex()
                    .gap_1()
                    .min_w_0()
                    .child(trunc_xs(path.clone(), UiColors::of(cx).fg))
                    .child(super::focus_body::copy_path_button(
                        "compat-copy-save-folder",
                        path.clone().into(),
                    )),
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
            rows.push(
                div()
                    .text_sm()
                    .child(opt_link("compat-pcgw-fixes", page, text))
                    .into_any_element(),
            );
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
