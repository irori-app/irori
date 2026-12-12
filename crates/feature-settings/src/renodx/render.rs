//! Revamped hero card rendering for `RenodxPanel`:
//! - Consistent `RenoDX HDR` identity with circular icon halo and `(i)` tooltip
//!   across all states (installed, auto-match, and manual).
//! - Installed: omits redundant `Active` pill next to the ON switch, displays
//!   mod name + metadata pills in tonal footer, and offers 1-click `Turn on`
//!   when ReShade is disabled.
//! - Auto-match: verified/engine pill, stability subtitle, 1-click `Install HDR`,
//!   and tonal footer with progressive disclosure for choosing another mod.
//! - Manual: keeps concise 1-line match warning, searchable mod picker, primary
//!   `Install`, and tonal footer links.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Window, div,
};
use irori_reshade::Manifest;
use irori_reshade::renodx::{MODS_PAGE, RenodxMod};
use irori_services::{RenodxChoice, RenodxMatchKind, RenodxStatus};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use super::{Busy, EnableReshadeRequested, Load, RenodxPanel};
use crate::graphics_mods::{mod_icon_halo, step_text};
use crate::widgets::{
    CAPSULE_RADIUS, RowState, capsule_input_shell, field_row, group_panel, info_tip_icon, muted,
    neutral_pill_tag, semantic_pill_tag,
};

fn stability_label(m: &RenodxMod) -> Option<SharedString> {
    let status = m.status.as_deref()?;
    Some(match status {
        "stable" => t("settings.renodx.status.stable"),
        "beta" => t("settings.renodx.status.beta"),
        "experimental" => t("settings.renodx.status.experimental"),
        other => SharedString::from(other.to_string()),
    })
}

fn anticheat_pill(status: &RenodxStatus, cx: &App) -> Option<AnyElement> {
    if status.anticheat.is_empty() {
        return None;
    }
    Some(semantic_pill_tag(status.anticheat.join(", "), cx.theme().warning, cx).into_any_element())
}

impl RenodxPanel {
    fn render_installing(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut text = self
            .step
            .map(step_text)
            .unwrap_or_else(|| t("settings.reshade.step.checking"))
            .to_string();
        if let Some(p) = self.percent {
            text = format!("{text} {}%", p.round() as u32);
        }
        let row = RowState {
            label: t("settings.renodx.title"),
            help: text.into(),
            ..Default::default()
        };
        let cancel = Button::new("renodx-cancel")
            .outline()
            .small()
            .rounded(CAPSULE_RADIUS)
            .label(t("settings.common.cancel"))
            .disabled(self.cancel.as_ref().is_none_or(|c| c.is_cancelled()))
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(c) = &this.cancel {
                    c.cancel();
                }
                cx.notify();
            }));
        let control = h_flex()
            .gap_2()
            .child(Button::new("renodx-installing").ghost().loading(true))
            .child(cancel)
            .into_any_element();
        field_row(row, control, cx).into_any_element()
    }

    fn render_installed(
        &self,
        status: &RenodxStatus,
        manifest: &Manifest,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (primary, muted_fg, danger, warning, secondary) = {
            let theme = cx.theme();
            (
                theme.primary,
                theme.muted_foreground,
                theme.danger,
                theme.warning,
                theme.secondary,
            )
        };
        let border = hairline_color(cx);
        let busy = self.busy.is_some();
        let incomplete = !manifest.complete;
        let name = manifest
            .source
            .as_ref()
            .map(|s| s.title.clone())
            .unwrap_or_else(|| manifest.dll.clone());
        let reshade_off = status.reshade.as_ref().is_some_and(|r| !r.enabled);
        let toggle = Switch::new("renodx-enabled")
            .checked(manifest.enabled)
            .disabled(busy || incomplete)
            .accessibility_label(t("settings.renodx.enabled"))
            .on_change(
                cx.listener(|this, on: &bool, window, cx| this.set_enabled(*on, window, cx)),
            );
        let update = status
            .update()
            .is_some()
            .then(|| manifest.source.as_ref().map(|s| s.id.clone()))
            .flatten();
        // Omit redundant "Active" pill when Switch is already ON.
        let status_badge = if incomplete {
            Some(semantic_pill_tag(
                t("settings.renodx.badge.incomplete"),
                danger,
                cx,
            ))
        } else if !manifest.enabled {
            Some(neutral_pill_tag(t("settings.renodx.badge.disabled"), cx))
        } else {
            None
        };

        let header = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_3p5()
            .bg(primary.opacity(0.06))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_3()
                    .child(mod_icon_halo(IconName::Sun, manifest.enabled, cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .child(t("settings.renodx.title")),
                                    )
                                    .child(info_tip_icon(
                                        "renodx-help-tip",
                                        t("settings.renodx.help"),
                                        cx,
                                    ))
                                    .children(status_badge),
                            )
                            .child(div().text_xs().text_color(muted_fg).truncate().child(name))
                            .when(incomplete, |col| {
                                col.child(
                                    div()
                                        .text_xs()
                                        .text_color(danger)
                                        .child(t("settings.renodx.incomplete")),
                                )
                            }),
                    ),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .flex_shrink_0()
                    .when_some(update, |row, mod_id| {
                        row.child(
                            Button::new("renodx-update")
                                .outline()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .label(t("settings.renodx.update"))
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.install(RenodxChoice::Mod(mod_id.clone()), window, cx)
                                })),
                        )
                    })
                    .child(
                        Button::new("renodx-remove")
                            .ghost()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("settings.common.remove"))
                            .loading(self.busy == Some(Busy::Removing))
                            .disabled(busy)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.confirm_remove(window, cx)),
                            ),
                    )
                    .when(!incomplete, |row| row.child(toggle)),
            );

        let date_chip = (!manifest.version.is_empty()).then(|| {
            neutral_pill_tag(
                t_args("settings.renodx.built", &[("date", &manifest.version)]),
                cx,
            )
        });
        let overlay_chip = neutral_pill_tag(
            t_args(
                "settings.renodx.overlay_chip",
                &[("key", self.overlay_key.as_ref())],
            ),
            cx,
        );
        let footer = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .px_4()
            .py_2p5()
            .bg(secondary.opacity(0.35))
            .border_t_1()
            .border_color(border)
            .child(neutral_pill_tag(manifest.dll.clone(), cx))
            .children(date_chip)
            .child(overlay_chip);

        let reshade_off_bar = reshade_off.then(|| {
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .px_4()
                .py_2p5()
                .bg(secondary.opacity(0.45))
                .border_t_1()
                .border_color(border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(warning)
                        .child(t("settings.renodx.reshade_off_short")),
                )
                .child(
                    Button::new("renodx-turn-on-reshade")
                        .outline()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .label(t("settings.renodx.turn_on_reshade"))
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(EnableReshadeRequested);
                        })),
                )
        });

        v_flex()
            .w_full()
            .child(header)
            .child(footer)
            .children(reshade_off_bar)
            .into_any_element()
    }

    fn render_suggested_hero(
        &self,
        status: &RenodxStatus,
        suggested_mod: &RenodxMod,
        match_kind: RenodxMatchKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (primary, muted_fg, success, info, secondary) = {
            let theme = cx.theme();
            (
                theme.primary,
                theme.muted_foreground,
                theme.success,
                theme.info,
                theme.secondary,
            )
        };
        let border = hairline_color(cx);
        let busy = self.busy.is_some();
        let mod_id = suggested_mod.id.clone();

        let match_badge = match match_kind {
            RenodxMatchKind::Exact => {
                semantic_pill_tag(t("settings.renodx.badge.verified"), success, cx)
            }
            RenodxMatchKind::Engine(engine) => semantic_pill_tag(
                t_args(
                    "settings.renodx.badge.engine",
                    &[("engine", engine.label())],
                ),
                info,
                cx,
            ),
        };

        let mut tip = match match_kind {
            RenodxMatchKind::Exact => t("settings.renodx.hero.exact_help").to_string(),
            RenodxMatchKind::Engine(engine) => t_args(
                "settings.renodx.hero.engine_help",
                &[("engine", engine.label())],
            )
            .to_string(),
        };
        if status.reshade.as_ref().is_some_and(|m| !m.addon) {
            tip.push(' ');
            tip.push_str(&t("settings.renodx.switch_note"));
        }

        let subtitle: SharedString = match stability_label(suggested_mod) {
            Some(stab) => format!("{} · {}", suggested_mod.label(), stab).into(),
            None => suggested_mod.label().into(),
        };

        let hero_band = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_3p5()
            .bg(primary.opacity(0.08))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_3()
                    .child(mod_icon_halo(IconName::Sun, true, cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .child(t("settings.renodx.title")),
                                    )
                                    .child(info_tip_icon("renodx-hero-tip", tip.into(), cx))
                                    .child(match_badge)
                                    .children(anticheat_pill(status, cx)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .truncate()
                                    .child(subtitle),
                            ),
                    ),
            )
            .child(
                Button::new("renodx-install")
                    .debug_selector(|| "renodx-install".into())
                    .primary()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Download)
                    .label(t("settings.renodx.install_hdr"))
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.ask_install(RenodxChoice::Mod(mod_id.clone()), window, cx);
                    })),
            );

        let footer = h_flex()
            .w_full()
            .px_4()
            .py_2()
            .gap_1p5()
            .flex_wrap()
            .items_center()
            .bg(secondary.opacity(0.35))
            .border_t_1()
            .border_color(border)
            .debug_selector(|| "renodx-actions".into())
            .child(
                Button::new("renodx-toggle-picker")
                    .ghost()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .label(if self.show_picker {
                        t("settings.renodx.hide_other_mods")
                    } else {
                        t("settings.renodx.other_mod")
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_picker = !this.show_picker;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("renodx-choose")
                    .debug_selector(|| "renodx-choose".into())
                    .ghost()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .label(t("settings.renodx.choose_file"))
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.choose_file(window, cx))),
            )
            .child(
                Button::new("renodx-list")
                    .debug_selector(|| "renodx-list".into())
                    .ghost()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::ExternalLink)
                    .label(t("settings.renodx.mod_list"))
                    .on_click(|_, _, cx| cx.open_url(MODS_PAGE)),
            );

        v_flex()
            .w_full()
            .child(hero_band)
            .child(footer)
            .when(self.show_picker, |col| {
                col.child(
                    h_flex()
                        .w_full()
                        .px_4()
                        .py_3()
                        .gap_2()
                        .items_center()
                        .border_t_1()
                        .border_color(border)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .debug_selector(|| "renodx-select-wrap".into())
                                .child(
                                    capsule_input_shell(cx).w_full().child(
                                        Select::new(&self.select)
                                            .id("renodx-mod")
                                            .appearance(false)
                                            .accessibility_label(t("settings.renodx.mod_label"))
                                            .placeholder(t("settings.renodx.select_placeholder"))
                                            .search_placeholder(t(
                                                "settings.renodx.search_placeholder",
                                            ))
                                            .disabled(busy)
                                            .w_full(),
                                    ),
                                ),
                        )
                        .child(
                            Button::new("renodx-install-picked")
                                .outline()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .label(t("settings.renodx.install_selected"))
                                .disabled(busy || self.picked.is_none())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.install_picked(window, cx)
                                })),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_not_installed(&self, status: &RenodxStatus, cx: &mut Context<Self>) -> AnyElement {
        if let Some(catalog) = status.catalog.as_ref()
            && let Some(suggested_id) = status.suggested.first()
            && let Some(suggested_mod) = catalog.get(suggested_id)
        {
            let kind = status.match_kind.unwrap_or(RenodxMatchKind::Exact);
            return self.render_suggested_hero(status, suggested_mod, kind, cx);
        }

        let (muted_fg, secondary) = {
            let th = cx.theme();
            (th.muted_foreground, th.secondary)
        };
        let border = hairline_color(cx);
        let busy = self.busy.is_some();
        let has_list = status.catalog.is_some();

        let subtitle: SharedString = if let Some(error) = &status.catalog_error {
            t_args("settings.renodx.catalog_failed", &[("error", error)])
        } else {
            t("settings.renodx.no_match_short")
        };

        let mut tip = t("settings.renodx.help").to_string();
        if status.reshade.as_ref().is_some_and(|m| !m.addon) {
            tip.push(' ');
            tip.push_str(&t("settings.renodx.switch_note"));
        }

        let picker_row = has_list.then(|| {
            h_flex()
                .w_full()
                .gap_2()
                .flex_wrap()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .max_w_80()
                        .debug_selector(|| "renodx-select-wrap".into())
                        .child(
                            capsule_input_shell(cx).w_full().child(
                                Select::new(&self.select)
                                    .id("renodx-mod")
                                    .appearance(false)
                                    .accessibility_label(t("settings.renodx.mod_label"))
                                    .placeholder(t("settings.renodx.select_placeholder"))
                                    .search_placeholder(t("settings.renodx.search_placeholder"))
                                    .disabled(busy)
                                    .w_full(),
                            ),
                        ),
                )
                .child(
                    Button::new("renodx-install")
                        .debug_selector(|| "renodx-install".into())
                        .primary()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .label(t("settings.postfx.pack.install"))
                        .disabled(busy || self.picked.is_none())
                        .on_click(
                            cx.listener(|this, _, window, cx| this.install_picked(window, cx)),
                        ),
                )
        });

        let footer = h_flex()
            .w_full()
            .px_4()
            .py_2()
            .gap_1p5()
            .flex_wrap()
            .items_center()
            .bg(secondary.opacity(0.35))
            .border_t_1()
            .border_color(border)
            .debug_selector(|| "renodx-actions".into())
            .child(
                Button::new("renodx-choose")
                    .debug_selector(|| "renodx-choose".into())
                    .ghost()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .label(t("settings.renodx.choose_file"))
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.choose_file(window, cx))),
            )
            .child(
                Button::new("renodx-list")
                    .debug_selector(|| "renodx-list".into())
                    .ghost()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::ExternalLink)
                    .label(t("settings.renodx.mod_list"))
                    .on_click(|_, _, cx| cx.open_url(MODS_PAGE)),
            );

        v_flex()
            .w_full()
            .child(
                v_flex()
                    .w_full()
                    .px_4()
                    .py_3p5()
                    .gap_2p5()
                    .child(
                        h_flex()
                            .items_start()
                            .gap_3()
                            .child(mod_icon_halo(IconName::Sun, false, cx))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .child(t("settings.renodx.title")),
                                            )
                                            .child(info_tip_icon(
                                                "renodx-manual-tip",
                                                tip.into(),
                                                cx,
                                            ))
                                            .child(neutral_pill_tag(
                                                t("settings.renodx.badge.manual"),
                                                cx,
                                            ))
                                            .children(anticheat_pill(status, cx)),
                                    )
                                    .child(div().text_xs().text_color(muted_fg).child(subtitle)),
                            ),
                    )
                    .children(picker_row),
            )
            .child(footer)
            .into_any_element()
    }
}

impl Render for RenodxPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.applies(cx) {
            return div()
                .py_3()
                .child(muted(t("settings.renodx.unsupported"), cx))
                .into_any_element();
        }
        let body: AnyElement = if self.busy == Some(Busy::Installing) {
            self.render_installing(cx)
        } else {
            match &self.load {
                Load::Idle | Load::Loading => div()
                    .px_4()
                    .py_3()
                    .child(muted(t("settings.renodx.checking"), cx))
                    .into_any_element(),
                Load::Failed(e) => {
                    let row = RowState {
                        label: t("settings.renodx.title"),
                        error: Some(e.clone()),
                        ..Default::default()
                    };
                    let retry = Button::new("renodx-retry")
                        .outline()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .label(t("settings.common.try_again"))
                        .on_click(cx.listener(|this, _, window, cx| this.reload(window, cx)))
                        .into_any_element();
                    field_row(row, retry, cx).into_any_element()
                }
                Load::Ready(status) => match &status.manifest {
                    Some(m) => self.render_installed(status, m, cx),
                    None => self.render_not_installed(status, cx),
                },
            }
        };
        group_panel(cx)
            .overflow_hidden()
            .debug_selector(|| "renodx-panel-card".into())
            .child(body)
            .into_any_element()
    }
}
