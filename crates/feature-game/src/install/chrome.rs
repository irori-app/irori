//! Pinned modal chrome views ([`InstallHeader`] and [`InstallFooter`])
//! observing [`InstallSheet`].

use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, Hsla, InteractiveElement as _, IntoElement, ParentElement,
    Render, SharedString, Styled, Subscription, Window, div, linear_color_stop, linear_gradient,
    rems,
};
use irori_core::GameInfo;
use irori_core::util::format_bytes;
use irori_ui::components::{
    GameCover, Pill, PillTone, pill_div, protondb_badge_pill, protondb_tier_label,
};
use irori_ui::copies::{StorePillSpec, install_switch_copies, store_pill_or_switcher};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{art_tint, caption};
use irori_ui::surface::icon_halo;
use irori_ui::theme::{UiColors, reduce_transparency};

use super::InstallSheet;
use crate::hooks::{CompatibilityInfo, SteamDeckStatus};
pub(super) use crate::page::compat::CompatBadgeTone;
use crate::sizes::{DiskSpace, DiskVerdict, InstallSize};

fn tone_to_pill(tone: CompatBadgeTone) -> PillTone {
    match tone {
        CompatBadgeTone::Success => PillTone::Success,
        CompatBadgeTone::Warning => PillTone::Warning,
        CompatBadgeTone::Danger => PillTone::Danger,
        CompatBadgeTone::Neutral => PillTone::Neutral,
    }
}

/// Pinned Hero Header of the install / modify modal: artwork cover, title,
/// badges, ambient art tint, close button and live 3-metric storage summary.
pub(super) struct InstallHeader {
    sheet: Entity<InstallSheet>,
    images: Entity<irori_ui::art::LruImageCache>,
    _observe: Vec<Subscription>,
}

fn compat_pill(
    id: &'static str,
    tone: CompatBadgeTone,
    icon: Option<IconName>,
    label: SharedString,
    tip: SharedString,
    cx: &App,
) -> AnyElement {
    pill_div(label, tone_to_pill(tone), icon, false, cx)
        .id(id)
        .debug_selector(move || id.into())
        .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
        .into_any_element()
}

fn render_compat_pills(compat: Option<&CompatibilityInfo>, cx: &App) -> Vec<AnyElement> {
    let mut pills = Vec::new();
    if cfg!(target_os = "linux")
        && let Some(comp) = compat
    {
        let c = UiColors::of(cx);
        if let Some(tier) = &comp.protondb_tier {
            let text = protondb_tier_label(tier);
            let tip = t_args("game.header.protondb", &[("tier", &text)]);
            pills.push(
                protondb_badge_pill(tier, Some(text.into()), None, cx)
                    .id("install-protondb-badge")
                    .debug_selector(|| "install-protondb-badge".into())
                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                    .into_any_element(),
            );
        }
        if let Some(ac) = &comp.anticheat
            && let Some(badge) = crate::page::compat::anticheat_badge(ac)
        {
            pills.push(compat_pill(
                "install-anticheat-badge",
                badge.tone,
                Some(badge.icon),
                badge.label,
                badge.tooltip,
                cx,
            ));
        }
        if let Some(deck) = comp.steam_deck.filter(|d| *d != SteamDeckStatus::Unknown) {
            let label = deck.label();
            let (icon, accent) = match deck {
                SteamDeckStatus::Verified => (IconName::CircleCheck, c.success),
                SteamDeckStatus::Playable => (IconName::Info, c.warning),
                SteamDeckStatus::Unsupported => (IconName::Ban, c.danger),
                SteamDeckStatus::Unknown => (IconName::Info, c.muted),
            };
            let tip = t_args("game.header.deck", &[("status", &label)]);
            pills.push(
                h_flex()
                    .id("install-deck-badge")
                    .debug_selector(|| "install-deck-badge".into())
                    .flex_shrink_0()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .bg(cx.theme().muted.opacity(0.48))
                    .border_1()
                    .border_color(c.hairline)
                    .text_xs()
                    .font_medium()
                    .whitespace_nowrap()
                    .text_color(c.fg)
                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                    .child(Icon::new(icon).xsmall().flex_shrink_0().text_color(accent))
                    .child("Steam Deck")
                    .into_any_element(),
            );
        }
    }
    pills
}

impl InstallHeader {
    pub(super) fn new(sheet: Entity<InstallSheet>, cx: &mut Context<Self>) -> Self {
        let art = irori_ui::art::art_store(cx);
        let library = irori_ui::models(cx).library.clone();
        Self {
            _observe: vec![
                cx.observe(&sheet, |_, _, cx| cx.notify()),
                cx.observe(&art, |_, _, cx| cx.notify()),
                cx.observe(&library, |_, _, cx| cx.notify()),
            ],
            sheet,
            images: irori_ui::art::LruImageCache::new(8, cx),
        }
    }

    fn render_store_pill(game: &GameInfo, modify: bool, cx: &mut App) -> AnyElement {
        let (runner, c, id) = (game.runner(), UiColors::of(cx), game.id());
        let copies = if modify {
            Vec::new()
        } else {
            install_switch_copies(&id, cx)
        };
        store_pill_or_switcher(
            id,
            copies,
            StorePillSpec {
                id: "install-store-badge",
                static_selector: "install-store-badge",
                switcher_selector: "install-store-switcher",
                item_selector_prefix: "install-store-copy",
                bg: c.secondary.opacity(0.65),
                fg: c.fg,
                border: c.hairline,
                static_tip: runner.store_name().into(),
                switch_tip: t("game.install.switch_store"),
                installed_label: t("game.copies.installed"),
                fallback_text: runner.short_name().into(),
                icon_px: Some(20.),
                compact_height: None,
            },
            |target_id, window, cx| {
                window.close_dialog(cx);
                crate::open_install_sheet(target_id, window, cx);
            },
            cx,
        )
    }

    fn render_metric(
        icon: IconName,
        accent: Hsla,
        label: SharedString,
        value: Option<(SharedString, Hsla)>,
        cx: &App,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let val_el: AnyElement = match value {
            Some((text, color)) => div()
                .text_lg()
                .font_bold()
                .text_color(color)
                .truncate()
                .child(text)
                .into_any_element(),
            None => Skeleton::new()
                .h_5()
                .w(rems(5.))
                .rounded_sm()
                .into_any_element(),
        };
        h_flex()
            .flex_1()
            .min_w(rems(8.))
            .items_center()
            .gap_3()
            .px_3p5()
            .py_2p5()
            .rounded(cx.theme().radius_lg)
            .bg(c.secondary.opacity(0.45))
            .border_1()
            .border_color(c.hairline)
            .child(icon_halo(icon, accent, rems(1.8), cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(caption(label, cx).truncate())
                    .child(val_el),
            )
            .into_any_element()
    }

    fn render_metrics(
        info_loading: bool,
        disk_loading: bool,
        size: InstallSize,
        space: Option<DiskSpace>,
        verdict: DiskVerdict,
        c: UiColors,
        cx: &App,
    ) -> AnyElement {
        let size_val = |bytes: u64| {
            (!info_loading).then(|| {
                let text = if bytes == 0 {
                    t("game.install.unknown")
                } else {
                    format_bytes(bytes).into()
                };
                (text, c.fg)
            })
        };
        let free: SharedString = space
            .map(|s| format_bytes(s.free).into())
            .unwrap_or_else(|| t("game.install.unknown"));
        let free_label = t("game.install.free_after");
        let (icon, accent, label, value) = match verdict {
            _ if info_loading || disk_loading => {
                (IconName::CircleCheck, c.success, free_label, None)
            }
            DiskVerdict::Fits { left_after } => (
                IconName::CircleCheck,
                c.success,
                free_label,
                Some((format_bytes(left_after).into(), c.success_fg)),
            ),
            DiskVerdict::TooSmall { missing } => (
                IconName::TriangleAlert,
                c.danger,
                t("game.install.short_by"),
                Some((format_bytes(missing).into(), c.danger_fg)),
            ),
            DiskVerdict::NotWritable => (
                IconName::TriangleAlert,
                c.danger,
                free_label,
                Some((free, c.danger_fg)),
            ),
            DiskVerdict::Unknown => {
                let (ac, fg) = if space.is_some() {
                    (c.success, c.success_fg)
                } else {
                    (c.muted, c.muted)
                };
                (IconName::CircleCheck, ac, free_label, Some((free, fg)))
            }
        };
        let metric = |ic, ac, lbl, val| Self::render_metric(ic, ac, lbl, val, cx);
        h_flex()
            .w_full()
            .items_stretch()
            .gap_3()
            .child(metric(
                IconName::CloudDownload,
                c.info,
                t("game.install.download"),
                size_val(size.download),
            ))
            .child(metric(
                IconName::HardDriveDownload,
                c.primary,
                t("game.install.size_on_disk"),
                size_val(size.disk),
            ))
            .child(metric(icon, accent, label, value))
            .into_any_element()
    }
}

impl Render for InstallHeader {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.sheet.read(cx);
        let game = state.game.clone();
        let (modify, info_loading, disk_loading) = (
            state.is_modify(),
            state.info.is_loading(),
            state.disk.is_loading(),
        );
        let (size, space, verdict, compat) = (
            state.size(),
            state.disk.ready().copied(),
            state.disk_verdict(),
            state.compat.clone(),
        );
        let tint = (!reduce_transparency(cx))
            .then(|| {
                game.hero_art()
                    .and_then(|url| irori_ui::art::ambient(url, cx))
                    .map(|a| art_tint(a.rgb, cx))
            })
            .flatten();
        let c = UiColors::of(cx);
        let (dark, radius) = (cx.theme().mode.is_dark(), cx.theme().radius);

        let subtitle: Option<SharedString> = if modify {
            let base = t("game.install.subtitle_modify");
            let ver = game
                .install
                .as_ref()
                .map(|i| i.version.trim())
                .filter(|v| !v.is_empty());
            Some(ver.map_or(base.clone(), |v| format!("{base} · {v}").into()))
        } else {
            game.developer
                .as_deref()
                .or(game.publisher.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| SharedString::from(s.to_string()))
        };
        let compat_pills = render_compat_pills(compat.as_ref(), cx);
        let meta_row = (!compat_pills.is_empty() || subtitle.is_some()).then(|| {
            h_flex()
                .min_w_0()
                .items_center()
                .gap_2()
                .flex_wrap()
                .children(compat_pills)
                .when_some(subtitle, |row, sub| {
                    row.child(
                        div()
                            .min_w_0()
                            .text_sm()
                            .font_medium()
                            .text_color(c.muted)
                            .truncate()
                            .child(sub),
                    )
                })
        });
        let title_row = h_flex()
            .items_center()
            .gap_2p5()
            .flex_wrap()
            .child(
                div()
                    .min_w_0()
                    .text_2xl()
                    .font_extrabold()
                    .text_color(c.fg)
                    .line_clamp(2)
                    .child(game.title.clone()),
            )
            .child(Self::render_store_pill(&game, modify, cx))
            .when(modify, |row| {
                row.child(Pill::tonal(
                    t("game.install.modify_badge"),
                    PillTone::Primary,
                ))
            });
        let close_btn = Button::new("install-modal-close")
            .flex_shrink_0()
            .small()
            .ghost()
            .rounded_full()
            .icon(IconName::X)
            .accessibility_label(t("game.install.close"))
            .tooltip(t("game.install.close"))
            .on_click(|_, w, cx| w.close_dialog(cx));
        let cover = div()
            .flex_shrink_0()
            .rounded(radius)
            .border_1()
            .border_color(c.border)
            .overflow_hidden()
            .shadow_md()
            .child(GameCover::new(game).width(rems(6.)).radius(radius));
        let metrics = Self::render_metrics(info_loading, disk_loading, size, space, verdict, c, cx);

        div()
            .image_cache(self.images.clone())
            .id("install-header")
            .debug_selector(|| "install-header".into())
            .relative()
            .w_full()
            .bg(c.bg)
            .border_b_1()
            .border_color(c.border)
            .overflow_hidden()
            .when_some(tint, |el, tint| {
                let top_alpha = if dark { 0.24 } else { 0.13 };
                el.child(div().absolute().inset_0().bg(linear_gradient(
                    140.,
                    linear_color_stop(tint.opacity(top_alpha), 0.),
                    linear_color_stop(tint.opacity(0.), 0.78),
                )))
            })
            .child(
                h_flex()
                    .relative()
                    .w_full()
                    .px_6()
                    .py_5()
                    .gap_5()
                    .items_stretch()
                    .child(cover)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .justify_between()
                            .gap_3()
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_start()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_1p5()
                                            .child(title_row)
                                            .children(meta_row),
                                    )
                                    .child(close_btn),
                            )
                            .child(metrics),
                    ),
            )
    }
}

/// Modal footer: secondary actions and the primary `Install · <size>` / `Save changes` button.
pub struct InstallFooter {
    sheet: Entity<InstallSheet>,
    _observe: Subscription,
}

impl InstallFooter {
    pub(crate) fn new(sheet: Entity<InstallSheet>, cx: &mut Context<Self>) -> Self {
        Self {
            _observe: cx.observe(&sheet, |_, _, cx| cx.notify()),
            sheet,
        }
    }
}

impl Render for InstallFooter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.sheet.read(cx);
        let (blocker, label, modify, has_changes, submitting) = (
            state.blocker(cx),
            state.primary_label(),
            state.is_modify(),
            state.has_changes(),
            state.submitting,
        );
        let (can_offline, can_import, offline_busy) = (
            state.can_run_offline_installer(),
            !crate::is_romm_game(&state.id),
            state.offline.is_busy(),
        );
        let (id, sheet, offline_sheet) = (state.id.clone(), self.sheet.clone(), self.sheet.clone());
        let c = UiColors::of(cx);
        let offline_tooltip = if irori_core::InstallPlatform::Windows.needs_wine() {
            "game.install.run_offline_installer_tooltip_wine"
        } else {
            "game.install.run_offline_installer_tooltip"
        };

        let left = h_flex()
            .gap_2()
            .flex_wrap()
            .items_center()
            .when(!modify && can_import, |row| {
                row.child(
                    Button::new("import-instead")
                        .debug_selector(|| "import-instead".into())
                        .ghost()
                        .rounded_full()
                        .icon(IconName::FolderInput)
                        .label(t("game.install.import_existing"))
                        .disabled(offline_busy || submitting)
                        .on_click(move |_, w, cx| {
                            w.close_dialog(cx);
                            crate::manage::open_import_dialog(id.clone(), w, cx);
                        }),
                )
            })
            .when(!modify && can_offline, |row| {
                row.child(
                    Button::new("run-offline-installer")
                        .debug_selector(|| "run-offline-installer".into())
                        .ghost()
                        .rounded_full()
                        .icon(IconName::PackageOpen)
                        .label(t("game.install.run_offline_installer"))
                        .tooltip(t(offline_tooltip))
                        .loading(offline_busy)
                        .disabled(offline_busy || submitting)
                        .on_click(move |_, w, cx| {
                            offline_sheet.update(cx, |s, cx| s.run_offline_installer(w, cx));
                        }),
                )
            })
            .when(modify && has_changes && blocker.is_none(), |row| {
                row.child(
                    div()
                        .text_xs()
                        .text_color(c.muted)
                        .child(t("game.install.changes_ready")),
                )
            });

        let right = h_flex()
            .min_w_0()
            .items_center()
            .gap_2()
            .when_some(blocker.filter(|_| !submitting), |row, reason| {
                row.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(c.muted)
                        .child(t(reason)),
                )
            })
            .when(modify, |row| {
                row.child(
                    Button::new("install-cancel")
                        .outline()
                        .rounded_full()
                        .label(t("game.common.cancel"))
                        .on_click(|_, w, cx| w.close_dialog(cx)),
                )
            })
            .child(
                Button::new("install-submit")
                    .primary()
                    .rounded_full()
                    .when(!modify, |b| b.icon(Icon::new(IconName::Download)))
                    .label(label)
                    .loading(submitting)
                    .disabled(blocker.is_some())
                    .on_click(move |_, w, cx| sheet.update(cx, |s, cx| s.submit(w, cx))),
            );

        h_flex()
            .w_full()
            .px_6()
            .py_4()
            .gap_3()
            .flex_wrap()
            .items_center()
            .justify_between()
            .border_t_1()
            .border_color(c.border)
            .bg(c.bg)
            .child(left)
            .child(right)
    }
}
