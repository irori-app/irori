//! Revamped 1-click hero card rendering for `RenodxPanel`:
//! - Exact match or auto-detected engine match: highlighted hero card with
//!   verified/engine pill, single primary 1-click install button, and quiet
//!   footer bar with progressive disclosure for choosing another mod.
//! - No match: clean manual picker row with searchable dropdown, primary
//!   install button, and quiet footer links.
//! - Installed: crisp status band with Active/Disabled pill, build date,
//!   inline Update, Remove, and enable switch.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Window, div,
};
use irori_reshade::Manifest;
use irori_reshade::renodx::{MODS_PAGE, RenodxMod};
use irori_services::{RenodxChoice, RenodxMatchKind, RenodxStatus};
use irori_ui::i18n::{t, t_args};

use super::{Busy, Load, RenodxPanel, not_installed_help};
use crate::graphics_mods::step_text;
use crate::widgets::{CAPSULE_RADIUS, RowState, field_row, group_panel, muted};

fn stability_tag(m: &RenodxMod) -> Option<AnyElement> {
    let status = m.status.as_deref()?;
    let label = match status {
        "stable" => t("settings.renodx.status.stable"),
        "beta" => t("settings.renodx.status.beta"),
        "experimental" => t("settings.renodx.status.experimental"),
        other => SharedString::from(other.to_string()),
    };
    Some(
        Tag::secondary()
            .xsmall()
            .outline()
            .child(label)
            .into_any_element(),
    )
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
            label: t("settings.renodx.label"),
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
        let theme = cx.theme();
        let (primary, muted_fg, danger) = (theme.primary, theme.muted_foreground, theme.danger);
        let busy = self.busy.is_some();
        let incomplete = !manifest.complete;
        let name = manifest
            .source
            .as_ref()
            .map(|s| s.title.clone())
            .unwrap_or_else(|| manifest.dll.clone());
        let mut help = match &manifest.source {
            Some(_) => t_args(
                "settings.renodx.installed_help",
                &[("file", &manifest.dll), ("date", &manifest.version)],
            ),
            None => t_args(
                "settings.renodx.installed_help_file",
                &[("file", &manifest.dll)],
            ),
        }
        .to_string();
        if status.reshade.as_ref().is_some_and(|r| !r.enabled) {
            help.push('\n');
            help.push_str(&t("settings.renodx.reshade_off"));
        }
        if !cfg!(target_os = "windows") {
            help.push('\n');
            help.push_str(&t("settings.renodx.wine_note"));
        }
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
        let status_badge = if incomplete {
            Tag::danger()
                .xsmall()
                .child(t("settings.renodx.badge.incomplete"))
        } else if manifest.enabled {
            Tag::success()
                .xsmall()
                .child(t("settings.renodx.badge.active"))
        } else {
            Tag::secondary()
                .xsmall()
                .outline()
                .child(t("settings.renodx.badge.disabled"))
        };
        let date_badge = (!manifest.version.is_empty()).then(|| {
            Tag::secondary()
                .xsmall()
                .outline()
                .child(manifest.version.clone())
        });

        let header = h_flex()
            .w_full()
            .flex_wrap()
            .items_start()
            .justify_between()
            .gap_3()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(div().text_sm().font_semibold().child(t_args(
                                "settings.renodx.installed_label",
                                &[("mod", &name)],
                            )))
                            .child(status_badge)
                            .children(date_badge),
                    )
                    .child(div().text_xs().text_color(muted_fg).child(help))
                    .when(incomplete, |col| {
                        col.child(
                            div()
                                .text_xs()
                                .text_color(danger)
                                .child(t("settings.renodx.incomplete")),
                        )
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .flex_shrink_0()
                    .when_some(update, |row, mod_id| {
                        row.child(
                            Button::new("renodx-update")
                                .outline()
                                .small()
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
                            .small()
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

        v_flex()
            .w_full()
            .px_4()
            .py_3p5()
            .bg(primary.opacity(0.06))
            .child(header)
            .into_any_element()
    }

    fn render_suggested_hero(
        &self,
        status: &RenodxStatus,
        suggested_mod: &RenodxMod,
        match_kind: RenodxMatchKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (primary, muted_fg, muted_bg, border) = (
            theme.primary,
            theme.muted_foreground,
            theme.muted,
            theme.border,
        );
        let busy = self.busy.is_some();
        let mod_id = suggested_mod.id.clone();

        let match_badge = match match_kind {
            RenodxMatchKind::Exact => Tag::success()
                .xsmall()
                .child(t("settings.renodx.badge.verified")),
            RenodxMatchKind::Engine(engine) => Tag::info().xsmall().child(t_args(
                "settings.renodx.badge.engine",
                &[("engine", engine.label())],
            )),
        };

        let mut hero_help = match match_kind {
            RenodxMatchKind::Exact => t("settings.renodx.hero.exact_help").to_string(),
            RenodxMatchKind::Engine(engine) => t_args(
                "settings.renodx.hero.engine_help",
                &[("engine", engine.label())],
            )
            .to_string(),
        };
        if status.reshade.as_ref().is_some_and(|m| !m.addon) {
            hero_help.push(' ');
            hero_help.push_str(&t("settings.renodx.switch_note"));
        }

        let hero_band = v_flex()
            .w_full()
            .px_4()
            .py_3p5()
            .gap_3()
            .bg(primary.opacity(0.08))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_start()
                    .justify_between()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .child(suggested_mod.label()),
                                    )
                                    .child(match_badge)
                                    .children(stability_tag(suggested_mod)),
                            )
                            .child(div().text_xs().text_color(muted_fg).child(hero_help)),
                    )
                    .child(
                        Button::new("renodx-install")
                            .debug_selector(|| "renodx-install".into())
                            .primary()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Download)
                            .label(t("settings.renodx.install_one_click"))
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.ask_install(RenodxChoice::Mod(mod_id.clone()), window, cx);
                            })),
                    ),
            );

        let footer = h_flex()
            .w_full()
            .px_4()
            .py_2()
            .gap_2()
            .flex_wrap()
            .items_center()
            .justify_between()
            .bg(muted_bg)
            .border_t_1()
            .border_color(border)
            .debug_selector(|| "renodx-actions".into())
            .child(
                h_flex()
                    .gap_1p5()
                    .flex_wrap()
                    .items_center()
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
                            .on_click(
                                cx.listener(|this, _, window, cx| this.choose_file(window, cx)),
                            ),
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
                    ),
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
                                    Select::new(&self.select)
                                        .id("renodx-mod")
                                        .accessibility_label(t("settings.renodx.mod_label"))
                                        .placeholder(t("settings.renodx.select_placeholder"))
                                        .search_placeholder(t("settings.renodx.search_placeholder"))
                                        .disabled(busy)
                                        .w_full(),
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

        let theme = cx.theme();
        let (muted_fg, muted_bg, border) = (theme.muted_foreground, theme.muted, theme.border);
        let busy = self.busy.is_some();
        let has_list = status.catalog.is_some();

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
                            Select::new(&self.select)
                                .id("renodx-mod")
                                .accessibility_label(t("settings.renodx.mod_label"))
                                .placeholder(t("settings.renodx.select_placeholder"))
                                .search_placeholder(t("settings.renodx.search_placeholder"))
                                .disabled(busy)
                                .w_full(),
                        ),
                )
                .child(
                    Button::new("renodx-install")
                        .debug_selector(|| "renodx-install".into())
                        .primary()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .label(t("settings.renodx.install"))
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
            .gap_2()
            .flex_wrap()
            .items_center()
            .bg(muted_bg)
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
                        v_flex()
                            .gap_1()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .child(t("settings.renodx.label")),
                                    )
                                    .child(
                                        Tag::secondary()
                                            .xsmall()
                                            .outline()
                                            .child(t("settings.renodx.badge.manual")),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .child(not_installed_help(status)),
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
                        label: t("settings.renodx.label"),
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
        v_flex()
            .pt_1()
            .child(
                group_panel(cx)
                    .overflow_hidden()
                    .debug_selector(|| "renodx-panel-card".into())
                    .child(body),
            )
            .into_any_element()
    }
}
