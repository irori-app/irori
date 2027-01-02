//! Hero card rendering for `RenodxPanel` (installed, auto-match, and manual states).

use gpui_kit::assets::IconName;
use gpui_kit::component::h_flex;
use gpui_kit::component::select::Select;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Window, div,
};
use irori_reshade::Manifest;
use irori_reshade::renodx::{MODS_PAGE, RenodxMod};
use irori_services_media_tuning::{RenodxChoice, RenodxMatchKind, RenodxStatus};
use irori_ui::UiColors;
use irori_ui::components::{CapsuleBtn, Pill, PillTone, RowClickFn, SectionCard, SettingRow};
use irori_ui::i18n::{t, t_args};

use super::{EnableReshadeRequested, RenodxPanel};
use crate::graphics_mods::{
    CapsuleBtnExt as _, InstalledActionsSpec, ModBusy, ModStateLabels, anticheat_pill, hero_badges,
    installed_mod_actions, render_mod_state, tonal_strip,
};
use crate::reshade::card;
use irori_ui::settings_widgets::{capsule_input_shell, muted};

fn stability_label(m: &RenodxMod) -> Option<SharedString> {
    Some(match m.status.as_deref()? {
        "stable" => t("settings.renodx.status.stable"),
        "beta" => t("settings.renodx.status.beta"),
        "experimental" => t("settings.renodx.status.experimental"),
        other => SharedString::from(other.to_string()),
    })
}

fn with_switch_note(mut tip: String, status: &RenodxStatus) -> SharedString {
    if status.reshade.as_ref().is_some_and(|m| !m.addon) {
        tip.push(' ');
        tip.push_str(&t("settings.renodx.switch_note"));
    }
    tip.into()
}

fn renodx_card(
    tone: PillTone,
    badge: AnyElement,
    subtitle: SharedString,
    actions: Vec<AnyElement>,
    bands: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let accent = match tone {
        PillTone::Custom(color) => color,
        _ => c.warning,
    };
    let mut header_actions = vec![badge];
    header_actions.extend(actions);
    SectionCard::new()
        .debug_selector("renodx-panel-card".into())
        .row(card::header(
            IconName::Sun,
            accent,
            t("settings.renodx.title"),
            header_actions,
            cx,
        ))
        .row(
            div()
                .w_full()
                .px_4()
                .py_3()
                .text_sm()
                .text_color(c.muted)
                .child(subtitle)
                .into_any_element(),
        )
        .rows(bands)
        .into_any_element()
}

impl RenodxPanel {
    fn dependency_row(&self, status: &RenodxStatus, cx: &mut Context<Self>) -> AnyElement {
        let m = status.reshade.as_ref();
        let present = m.is_some_and(|m| m.complete);
        let on = m.is_some_and(|m| m.enabled && m.complete);
        let label = if on {
            t("settings.reshade.label")
        } else {
            t("settings.renodx.reshade_required")
        };
        let ctrl = if on {
            Pill::tonal(t("settings.optiscaler.status.active"), PillTone::Success)
                .into_any_element()
        } else if m.is_some() && !present {
            Pill::tonal(t("settings.renodx.badge.incomplete"), PillTone::Danger).into_any_element()
        } else {
            CapsuleBtn::outline(
                "renodx-turn-on-reshade",
                if present {
                    t("settings.renodx.turn_on_reshade")
                } else {
                    t("settings.reshade.install_button")
                },
            )
            .with_disabled(self.state.busy.is_some())
            .on_click_fn(cx.listener(|_, _, _, cx| cx.emit(EnableReshadeRequested)))
            .into_any_element()
        };
        let mut row = SettingRow::new(label, ctrl);
        if present && !on {
            row = row.help(t("settings.renodx.reshade_off_short"));
        } else if !present && m.is_some() {
            row = row.help(t("settings.reshade.incomplete"));
        } else if m.is_some_and(|m| !m.addon) {
            row = row.help(t("settings.renodx.switch_note"));
        }
        div().py_1().child(row).into_any_element()
    }

    fn render_picker_band(&self, manual: bool, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let select = div()
            .flex_1()
            .min_w(gpui_kit::rems(11.))
            .when(manual, |d| d.max_w_80())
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
            );
        let btn = if manual {
            CapsuleBtn::primary("renodx-install", t("settings.postfx.pack.install"))
                .with_debug("renodx-install")
        } else {
            CapsuleBtn::outline(
                "renodx-install-picked",
                t("settings.renodx.install_selected"),
            )
        }
        .with_disabled(busy || self.picked.is_none())
        .on_click_fn(cx.listener(|this, _, w, cx| this.install_picked(w, cx)));
        h_flex()
            .w_full()
            .px_4()
            .py_3()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(select)
            .child(btn)
            .into_any_element()
    }

    fn catalog_retry(&self, status: &RenodxStatus, cx: &Context<Self>) -> Option<AnyElement> {
        status.catalog_error.as_ref().map(|_| {
            let label = if status.manifest.is_some() {
                t("settings.mods_quick.check_updates")
            } else {
                t("settings.common.retry")
            };
            CapsuleBtn::outline("renodx-retry-catalog", label)
                .xs()
                .with_icon(IconName::RefreshCw)
                .with_disabled(self.state.busy.is_some())
                .on_click_fn(cx.listener(|this, _, w, cx| this.reload(w, cx)))
                .into_any_element()
        })
    }

    fn render_actions_footer(
        &self,
        leading: Option<AnyElement>,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        tonal_strip(cx)
            .py_2()
            .justify_start()
            .gap_1p5()
            .debug_selector(|| "renodx-actions".into())
            .children(leading)
            .child(
                CapsuleBtn::ghost("renodx-choose", t("settings.renodx.choose_file"))
                    .xs()
                    .with_debug("renodx-choose")
                    .with_disabled(busy)
                    .on_click_fn(cx.listener(|this, _, w, cx| this.choose_file(w, cx))),
            )
            .child(
                CapsuleBtn::ghost("renodx-list", t("settings.renodx.mod_list"))
                    .xs()
                    .with_debug("renodx-list")
                    .with_icon(IconName::ExternalLink)
                    .on_click_fn(|_, _, cx| cx.open_url(MODS_PAGE)),
            )
            .into_any_element()
    }

    fn render_installed(
        &self,
        status: &RenodxStatus,
        manifest: &Manifest,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let incomplete = !manifest.complete;
        let name = manifest
            .source
            .as_ref()
            .map(|s| s.title.clone())
            .unwrap_or_else(|| manifest.dll.clone());
        let subtitle: SharedString = if incomplete {
            format!("{name} · {}", t("settings.renodx.incomplete")).into()
        } else {
            name.into()
        };
        let badges: Vec<AnyElement> = if incomplete {
            vec![
                Pill::tonal(t("settings.renodx.badge.incomplete"), PillTone::Danger)
                    .into_any_element(),
            ]
        } else if !manifest.enabled {
            vec![Pill::neutral(t("settings.renodx.badge.disabled")).into_any_element()]
        } else {
            Vec::new()
        };
        let update = status
            .update()
            .is_some()
            .then(|| manifest.source.as_ref().map(|s| s.id.clone()))
            .flatten()
            .map(|mod_id| {
                (
                    t("settings.renodx.update"),
                    Box::new(cx.listener(move |this, _, w, cx| {
                        this.install(RenodxChoice::Mod(mod_id.clone()), w, cx)
                    })) as RowClickFn,
                )
            });
        let actions = installed_mod_actions(InstalledActionsSpec {
            id_prefix: "renodx",
            enabled: manifest.enabled,
            incomplete,
            busy: self.state.busy.is_some(),
            removing: self.state.busy == Some(ModBusy::Removing),
            update,
            on_remove: Box::new(cx.listener(|this, _, w, cx| this.confirm_remove(w, cx))),
            enabled_a11y: t("settings.renodx.enabled"),
            on_toggle: Box::new(cx.listener(|this, on: &bool, w, cx| this.set_enabled(*on, w, cx))),
        });

        let date_chip = (!manifest.version.is_empty()).then(|| {
            Pill::neutral(t_args(
                "settings.renodx.built",
                &[("date", &manifest.version)],
            ))
        });
        let overlay_chip = Pill::neutral(t_args(
            "settings.renodx.overlay_chip",
            &[("key", self.overlay_key.as_ref())],
        ));
        let bands = vec![
            self.dependency_row(status, cx),
            card::row()
                .justify_start()
                .gap_1p5()
                .child(Pill::neutral(manifest.dll.clone().into()))
                .children(date_chip)
                .child(overlay_chip)
                .children(self.catalog_retry(status, cx))
                .into_any_element(),
        ];

        renodx_card(
            if manifest.enabled {
                PillTone::Primary
            } else {
                PillTone::Custom(c.muted)
            },
            hero_badges("renodx-help-tip", t("settings.renodx.help"), badges, cx),
            subtitle,
            actions,
            bands,
            cx,
        )
    }

    fn render_suggested_hero(
        &self,
        status: &RenodxStatus,
        suggested_mod: &RenodxMod,
        match_kind: RenodxMatchKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.state.busy.is_some();
        let mod_id = suggested_mod.id.clone();
        let (match_badge, raw_tip) = match match_kind {
            RenodxMatchKind::Exact => (
                Pill::tonal(t("settings.renodx.badge.verified"), PillTone::Success),
                t("settings.renodx.hero.exact_help").to_string(),
            ),
            RenodxMatchKind::Engine(engine) => (
                Pill::tonal(
                    t_args(
                        "settings.renodx.badge.engine",
                        &[("engine", engine.label())],
                    ),
                    PillTone::Info,
                ),
                t_args(
                    "settings.renodx.hero.engine_help",
                    &[("engine", engine.label())],
                )
                .to_string(),
            ),
        };
        let mut badges = vec![match_badge.into_any_element()];
        badges.extend(anticheat_pill(&status.anticheat));
        let subtitle: SharedString = match stability_label(suggested_mod) {
            Some(stab) => format!("{} · {}", suggested_mod.label(), stab).into(),
            None => suggested_mod.label().into(),
        };
        let toggle_picker = CapsuleBtn::ghost(
            "renodx-toggle-picker",
            if self.show_picker {
                t("settings.renodx.hide_other_mods")
            } else {
                t("settings.renodx.other_mod")
            },
        )
        .xs()
        .with_debug("renodx-toggle-picker")
        .on_click_fn(cx.listener(|this, _, _, cx| {
            this.show_picker = !this.show_picker;
            cx.notify();
        }))
        .into_any_element();

        let mut bands = vec![
            self.dependency_row(status, cx),
            self.render_actions_footer(Some(toggle_picker), busy, cx),
        ];
        if self.show_picker {
            bands.push(self.render_picker_band(false, busy, cx));
        }

        renodx_card(
            PillTone::Primary,
            hero_badges(
                "renodx-hero-tip",
                with_switch_note(raw_tip, status),
                badges,
                cx,
            ),
            subtitle,
            vec![
                CapsuleBtn::primary("renodx-install", t("settings.renodx.install_hdr"))
                    .with_debug("renodx-install")
                    .with_icon(IconName::Download)
                    .with_disabled(busy)
                    .on_click_fn(cx.listener(move |this, _, w, cx| {
                        this.ask_install(RenodxChoice::Mod(mod_id.clone()), w, cx);
                    }))
                    .into_any_element(),
            ],
            bands,
            cx,
        )
    }

    fn render_not_installed(&self, status: &RenodxStatus, cx: &mut Context<Self>) -> AnyElement {
        if let Some(catalog) = status.catalog.as_ref()
            && let Some(suggested_id) = status.suggested.first()
            && let Some(suggested_mod) = catalog.get(suggested_id)
        {
            return self.render_suggested_hero(
                status,
                suggested_mod,
                status.match_kind.unwrap_or(RenodxMatchKind::Exact),
                cx,
            );
        }

        let c = UiColors::of(cx);
        let busy = self.state.busy.is_some();
        let subtitle: SharedString = match &status.catalog_error {
            Some(_) if status.limited_until.is_some() => t("settings.renodx.choose_prompt"),
            Some(_) => t("settings.renodx.catalog_failed"),
            None => t("settings.renodx.no_match_short"),
        };
        let mut badges = vec![Pill::neutral(t("settings.renodx.badge.manual")).into_any_element()];
        badges.extend(anticheat_pill(&status.anticheat));

        let mut bands = vec![self.dependency_row(status, cx)];
        if status.catalog.is_some() {
            bands.push(self.render_picker_band(true, busy, cx));
        }
        let retry = self.catalog_retry(status, cx);
        bands.push(self.render_actions_footer(retry, busy, cx));

        renodx_card(
            PillTone::Custom(c.muted),
            hero_badges(
                "renodx-manual-tip",
                with_switch_note(t("settings.renodx.help").to_string(), status),
                badges,
                cx,
            ),
            subtitle,
            Vec::new(),
            bands,
            cx,
        )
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
        let on_cancel = Box::new(cx.listener(|this, _, _, cx| {
            this.state.cancel();
            cx.notify();
        }));
        let on_retry = Box::new(cx.listener(|this, _, w, cx| this.reload(w, cx)));
        render_mod_state(
            ModStateLabels {
                id_prefix: "renodx",
                debug_id: Some("renodx-panel-card"),
                title: t("settings.renodx.title"),
                checking: t("settings.renodx.checking"),
            },
            &self.state,
            on_cancel,
            on_retry,
            |s, cx| {
                let body = match &s.manifest {
                    Some(m) => self.render_installed(s, m, cx),
                    None => self.render_not_installed(s, cx),
                };
                if let Some(banner) = irori_ui::manage_common::github_rate_limit_banner_for_reset(
                    "renodx-catalog-limit",
                    s.limited_until,
                    None,
                    cx,
                ) {
                    gpui_kit::component::v_flex()
                        .w_full()
                        .gap_2()
                        .child(banner)
                        .child(body)
                        .into_any_element()
                } else {
                    body
                }
            },
            cx,
        )
    }
}
