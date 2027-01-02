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
use irori_extras::pc_check::Verdict;
use irori_services_mods::ModsServiceExt as _;
use irori_services_mods::workshop::SteamVacFallback;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

mod badges;

use self::badges::AnticheatBadge;
pub(crate) use self::badges::{CompatBadgeTone, anticheat_badge, tier_label};
pub(super) use self::badges::{protondb_tier_accent, protondb_tier_fg};
use super::ui::{pill_shell, skeleton_lines, sm, trunc_xs, xs};
use super::{GamePage, InfoTab};
use crate::hooks::{
    self, AnticheatReport, AnticheatStatus, CompatibilityInfo, PcFeatures, SteamDeckStatus,
};
use crate::load::Load;

/// Whether ProtonDB and Steam Deck ratings should be shown on Game Pages,
/// the sticky bar, and the Library drawer (`iroriUi.showGamePageCompatBadges`).
pub(super) fn show_compat_ratings(cx: &App) -> bool {
    models(cx)
        .settings
        .read(cx)
        .app
        .ui
        .show_game_page_compat_badges
}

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
        Some(h) if h > 0.0 => crate::i18n::format_playtime((h * 60.).round() as u64).to_string(),
        _ => "–".into(),
    }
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
    RequirementsTab,
    Url(String),
    Diagnostics,
}

struct BadgeSpec {
    id: &'static str,
    label: SharedString,
    tooltip: Option<SharedString>,
    border: Hsla,
    fg: Hsla,
    lead: Option<AnyElement>,
    action: BadgeAction,
}

impl GamePage {
    /// Read the compatibility data again (after the HowLongToBeat match changed).
    pub(super) fn reload_compat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.compat = Load::Idle;
        self.quick_compat = None;
        self.load_compat(window, cx);
        self.load_ext_slots(window, cx);
        cx.notify();
    }

    pub(super) fn load_compat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game) = self.game.clone() else {
            return;
        };
        self.compat_generation = self.compat_generation.wrapping_add(1);
        let generation = self.compat_generation;
        let linked = matches!(self.steam_link, irori_services::SteamLink::Chosen(_));
        if game.runner() == irori_core::Runner::Emulation
            || (game.runner() == irori_core::Runner::Sideload && !linked)
        {
            self.compat = Load::Loading;
            let b = backend(cx);
            let task = irori_ui::run(cx, async move {
                let wiki = b.metadata.wiki_info(&game).await?;
                Ok(crate::compat_source::assemble(
                    &game.title,
                    Some(&wiki),
                    None,
                    None,
                    &[],
                ))
            });
            self.spawn_task(
                task,
                move |this, res, _, _| {
                    if this.compat_generation == generation {
                        this.compat = Load::from_result(res);
                    }
                },
                window,
                cx,
            );
            return;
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
                Ok(b.metadata
                    .fetch_compat(&quick_game)
                    .await
                    .and_then(|compat| {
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
            move |this, result, _, cx| {
                if this.compat_generation != generation {
                    return;
                }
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
            || self.has_ext_slots()
    }

    fn build_badge(&self, spec: BadgeSpec, cx: &mut Context<Self>) -> AnyElement {
        let hov = cx.theme().secondary_hover;
        let id = spec.id;
        let accessible = spec.tooltip.clone().unwrap_or_else(|| spec.label.clone());
        let mut el = pill_shell(self.ink.panel, spec.border)
            .id(id)
            .debug_selector(move || id.into())
            .gap_1p5()
            .px_2p5()
            .py_0p5()
            .text_xs()
            .font_semibold()
            .text_color(spec.fg)
            .children(spec.lead)
            .child(spec.label);
        if let Some(tip) = spec.tooltip {
            el = el.tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx));
        }
        if !matches!(spec.action, BadgeAction::None) {
            el = el
                .role(Role::Button)
                .aria_label(accessible)
                .keyboard_focusable(cx)
                .cursor_pointer()
                .hover(move |s| s.bg(hov));
            el = match spec.action {
                BadgeAction::Url(u) => el.on_click(move |_, _, cx| cx.open_url(&u)),
                BadgeAction::CompatTab => el.on_click(cx.listener(|this, _, w, cx| {
                    this.jump_to_tab(InfoTab::Compatibility, w, cx);
                })),
                BadgeAction::RequirementsTab => el.on_click(cx.listener(|this, _, w, cx| {
                    this.jump_to_tab(InfoTab::Requirements, w, cx);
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
        el.into_any_element()
    }

    /// Wrapping Hero badge row directly below the title, or `None` when empty.
    pub(super) fn render_hero_badge_row(
        &self,
        game: &GameInfo,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let badges = self.render_hero_badges(game, cx);
        (!badges.is_empty()).then(|| {
            h_flex()
                .id("hero-compat-badges")
                .debug_selector(|| "hero-compat-badges".into())
                .w_full()
                .items_center()
                .gap_1p5()
                .flex_wrap()
                .children(badges)
                .into_any_element()
        })
    }

    /// Compatibility, anti-cheat, pre-download PC fit, and safety chips shown in
    /// the Hero directly below the title.
    pub(super) fn render_hero_badges(
        &self,
        game: &GameInfo,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let show_ratings = show_compat_ratings(cx);
        let c = UiColors::of(cx);
        let (ink, can_jump) = (self.ink, self.has_compat());
        let hc = self.hero_compat();
        let proton_tier = show_ratings
            .then(|| hc.protondb_tier.map(str::to_owned))
            .flatten();
        let proton_url = show_ratings
            .then(|| hc.protondb_url.map(str::to_owned))
            .flatten();
        let steam_deck = show_ratings.then_some(hc.steam_deck).flatten();
        let anticheat_info = hc.anticheat.and_then(|ac| {
            anticheat_badge(ac).map(|badge: AnticheatBadge| (badge, ac.reference.clone()))
        });
        let ink_fg = |color, cx: &App| legible(color, &[ink.panel], TEXT_CONTRAST, cx);
        let jump_or_url = |url: Option<&str>| {
            if can_jump {
                BadgeAction::CompatTab
            } else {
                url.and_then(irori_ui::web_url)
                    .map_or(BadgeAction::None, BadgeAction::Url)
            }
        };
        let ic = |name, color| {
            Some(
                Icon::new(name)
                    .xsmall()
                    .text_color(color)
                    .into_any_element(),
            )
        };
        let mut out: Vec<AnyElement> = Vec::new();
        if let Some(tier) = proton_tier {
            let acc = protondb_tier_accent(&tier, cx);
            let t_s = tier_label(&tier);
            let fg = ink_fg(acc, cx);
            let pdb = irori_ui::components::protondb_icon()
                .size(rems(0.75))
                .text_color(fg)
                .into_any_element();
            out.push(self.build_badge(
                BadgeSpec {
                    id: "hero-badge-protondb",
                    label: t_s.clone().into(),
                    tooltip: Some(t_args("game.header.protondb", &[("tier", &t_s)])),
                    border: acc.opacity(0.45),
                    fg,
                    lead: Some(pdb),
                    action: jump_or_url(proton_url.as_deref()),
                },
                cx,
            ));
        }
        if let Some((ac_badge, ac_ref)) = anticheat_info {
            let acc = ac_badge.tone.accent(cx);
            let (border, fg, icon_color) = if ac_badge.tone == CompatBadgeTone::Neutral {
                (c.border, ink.text, c.muted)
            } else {
                let fg = ink_fg(acc, cx);
                (acc.opacity(0.45), fg, fg)
            };
            out.push(self.build_badge(
                BadgeSpec {
                    id: "hero-badge-anticheat",
                    label: ac_badge.label,
                    tooltip: Some(ac_badge.tooltip),
                    border,
                    fg,
                    lead: ic(ac_badge.icon, icon_color),
                    action: jump_or_url(ac_ref.as_deref()),
                },
                cx,
            ));
        }
        if let Some(deck) = steam_deck.filter(|d| *d != SteamDeckStatus::Unknown) {
            let (icon, acc) = match deck {
                SteamDeckStatus::Verified => (IconName::CircleCheck, c.success),
                SteamDeckStatus::Playable => (IconName::Info, c.warning),
                SteamDeckStatus::Unsupported => (IconName::Ban, c.danger),
                SteamDeckStatus::Unknown => (IconName::Info, c.muted),
            };
            out.push(self.build_badge(
                BadgeSpec {
                    id: "hero-badge-deck",
                    label: SharedString::new_static("Steam Deck"),
                    tooltip: Some(t_args("game.header.deck", &[("status", &deck.label())])),
                    border: c.border,
                    fg: ink.text,
                    lead: ic(icon, acc),
                    action: jump_or_url(None),
                },
                cx,
            ));
        }
        if !game.is_installed
            && let Some(check) = self.pc_check.as_ref()
            && let Some(label) = super::pc_check::verdict_badge_label(check.verdict)
        {
            let (border, fg, icon_color) = match check.verdict {
                Verdict::Below => {
                    let fg = ink_fg(c.danger, cx);
                    (c.danger.opacity(0.45), fg, fg)
                }
                Verdict::Minimum => (c.border, ink.text, c.warning),
                Verdict::Recommended => (c.border, ink.text, c.success),
                Verdict::Unknown => (c.border, ink.text, c.muted),
            };
            out.push(self.build_badge(
                BadgeSpec {
                    id: "hero-badge-pc-check",
                    label,
                    tooltip: Some(super::pc_check::verdict_badge_tooltip(check)),
                    border,
                    fg,
                    lead: ic(IconName::Cpu, icon_color),
                    action: BadgeAction::RequirementsTab,
                },
                cx,
            ));
        }
        let extra_has_vac = self.extra.ready().is_some_and(|e| e.has_vac);
        if let Some(reason) = backend(cx).steam_aurelia_vac_fallback(&self.id, extra_has_vac) {
            let fg = ink_fg(c.warning, cx);
            let tip = match reason {
                SteamVacFallback::Vac => t("game.hero.aurelia_vac_fallback_tip"),
                SteamVacFallback::AntiCheat(p) => t_args(
                    "game.hero.aurelia_anticheat_fallback_tip",
                    &[("products", &p.join(", "))],
                ),
            };
            out.push(self.build_badge(
                BadgeSpec {
                    id: "hero-badge-aurelia-vac-fallback",
                    label: t("game.hero.aurelia_vac_fallback_badge"),
                    tooltip: Some(tip),
                    border: c.warning.opacity(0.45),
                    fg,
                    lead: ic(IconName::ShieldCheck, fg),
                    action: BadgeAction::None,
                },
                cx,
            ));
        }
        if backend(cx).last_crash_diagnosis(&self.id).is_some() {
            let fg = ink_fg(c.danger, cx);
            out.push(self.build_badge(
                BadgeSpec {
                    id: "hero-badge-last-crash",
                    label: t("game.hero.last_crash_fix"),
                    tooltip: None,
                    border: c.danger.opacity(0.5),
                    fg,
                    lead: ic(IconName::Wrench, fg),
                    action: BadgeAction::Diagnostics,
                },
                cx,
            ));
        }
        out
    }

    /// Score chip and store tags for the About card (compatibility badges live
    /// in the Hero so they aren't duplicated).
    pub(super) fn render_about_badges(
        &self,
        game: &GameInfo,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let c = UiColors::of(cx);
        let (ink, can_jump) = (self.ink, self.has_compat());
        let hc_score = self
            .hero_compat()
            .score
            .map(|(v, u)| (v, u.map(str::to_owned)));
        let e_sc = self
            .extra
            .ready()
            .and_then(|e| e.score.as_ref())
            .map(|s| s.score);
        let mut out: Vec<AnyElement> = Vec::new();
        if let Some(s) = hc_score.as_ref().map(|(v, _)| *v).or(e_sc).or(game.rating) {
            let acc = match s {
                75.. => c.success,
                50..75 => c.warning,
                _ => c.danger,
            };
            let action = if can_jump {
                BadgeAction::CompatTab
            } else {
                hc_score
                    .as_ref()
                    .and_then(|(_, u)| u.as_deref())
                    .and_then(irori_ui::web_url)
                    .map_or(BadgeAction::None, BadgeAction::Url)
            };
            let fg = legible(acc, &[ink.panel], TEXT_CONTRAST, cx);
            out.push(self.build_badge(
                BadgeSpec {
                    id: "hero-badge-score",
                    label: s.to_string().into(),
                    tooltip: None,
                    border: acc.opacity(0.45),
                    fg,
                    lead: None,
                    action,
                },
                cx,
            ));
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
        let ext_cards = self.render_ext_slots(cx);
        let has_ext = !ext_cards.is_empty();
        let compat_body: Option<AnyElement> = match &self.compat {
            Load::Idle => None,
            Load::Loading => Some(skeleton_lines(&[None, Some(12.)], rems(1.))),
            Load::Failed(e) => Some(
                sm(
                    t_args("game.compat.failed", &[("error", e.as_ref())]),
                    muted,
                )
                .into_any_element(),
            ),
            Load::Ready(info) if info.is_empty() => {
                (!has_ext).then(|| sm(t("game.compat.empty"), muted).into_any_element())
            }
            Load::Ready(info) => {
                let rows = self.compat_rows(info, cx);
                if rows.is_empty() {
                    (!has_ext).then(|| sm(t("game.compat.empty"), muted).into_any_element())
                } else {
                    Some(v_flex().gap_2().children(rows).into_any_element())
                }
            }
        };
        if compat_body.is_none() && !has_ext {
            return None;
        }
        let body = v_flex().gap_4().children(compat_body).children(ext_cards);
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
        let show_ratings = show_compat_ratings(cx);
        if show_ratings {
            if let Some(tier) = &info.protondb_tier {
                let mut pill = irori_ui::components::protondb_badge_pill(tier, None, None, cx)
                    .id("compat-protondb")
                    .debug_selector(|| "compat-protondb".into());
                if let Some(url) = info.protondb_url.as_deref().and_then(irori_ui::web_url) {
                    pill = pill
                        .cursor_pointer()
                        .on_click(move |_, _, cx| cx.open_url(&url));
                }
                rows.push(row("ProtonDB".into(), pill, cx));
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
                        .id("compat-deck")
                        .debug_selector(|| "compat-deck".into())
                        .gap_1()
                        .child(Icon::new(icon).small())
                        .child(deck.label()),
                    cx,
                ));
            }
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
        if crate::detail_rows::DetailRow::HowLongToBeat
            .shown_in(&self.install_display.hidden_detail_rows)
            && let Some(h) = &info.how_long_to_beat
        {
            let text = format!(
                "{} · {} · {}",
                hours(h.main),
                hours(h.main_extra),
                hours(h.completionist)
            );
            rows.push(
                div()
                    .debug_selector(|| "compat-hltb".into())
                    .w_full()
                    .child(row(
                        t("game.compat.hltb"),
                        opt_link("compat-hltb", h.url.as_deref(), text),
                        cx,
                    ))
                    .into_any_element(),
            );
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
        assert_eq!(hours(Some(12.4)), "12 h 24 min");
        assert_eq!(hours(None), "–");
    }
}
