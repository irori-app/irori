//! Inline Steam command picker. The search input exists only while expanded.
use gpui_kit::{AnyElement, WeakEntity};
use irori_services::search::fold;
use irori_ui::components::switch_row;
use irori_ui::i18n::t_args;

use super::*;
use crate::form::{JumpToField, SettingsForm};
use crate::registry::steam_commands::{self, Command};
use crate::widgets::disclosure_row;

#[derive(Default)]
pub(super) struct Picker {
    pub(super) form: Option<WeakEntity<SettingsForm>>,
    pub(super) draft: Option<String>,
    pub(super) managed_changed: bool,
    search: Option<(Entity<InputState>, Subscription)>,
    language: crate::i18n::LanguageStamp,
}

impl SteamLaunchPanel {
    pub(super) fn toggle_picker(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.picker.search.take().is_none() {
            let input = make_input(
                String::new(),
                t("settings.steam_launch.quick.search"),
                w,
                cx,
            );
            let sub = cx.subscribe(&input, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            });
            self.picker.search = Some((input, sub));
        }
        cx.notify();
    }

    pub(super) fn toggle_command(
        &mut self,
        cmd: Command,
        on: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = self.input.read(cx).value();
        if !self.extras.is_proton_build || !matches!(self.load, Load::Ready(_)) {
            return;
        }
        let line = self.picker.draft.as_deref().unwrap_or(&value);
        if let Some(next) = cmd.edit_variable(line, on) {
            if self.editing || change(self.current(), &value).is_some() {
                self.editing = true;
                self.input.update(cx, |s, cx| s.set_value(next, w, cx));
            } else {
                self.picker.draft = change(self.current(), &next).map(|_| next);
            }
            cx.notify();
        }
    }

    pub(super) fn command_picker(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !cfg!(target_os = "linux") {
            return None;
        }
        let mut body = v_flex().w_full().min_w_0().gap_2().child(disclosure_row(
            "steam-commands",
            Some(IconName::Terminal),
            t("settings.steam_launch.quick.title"),
            None,
            self.picker.search.is_some(),
            cx,
            cx.listener(|this, _, w, cx| this.toggle_picker(w, cx)),
        ));
        let Some((search, _)) = &self.picker.search else {
            return Some(body.into_any_element());
        };
        let hint = t("settings.steam_launch.quick.search");
        if self.picker.language.changed() {
            search.update(cx, |s, cx| s.set_placeholder(hint.clone(), w, cx));
        }
        let query = search.read(cx).value();
        let filter = fold(query.trim());
        body = body.child(
            capsule_input_shell(cx).child(
                Input::new(search)
                    .appearance(false)
                    .small()
                    .aria_label(hint)
                    .w_full(),
            ),
        );
        let line = self.input.read(cx).value();
        let mut rows = Vec::new();
        if self.extras.is_proton_build {
            let source = self.picker.draft.as_deref().unwrap_or(&line);
            for (cmd, key, label, help, checked) in steam_commands::options(&filter, source) {
                rows.push(switch_row(
                    key,
                    label,
                    Some(help.into()),
                    checked == Some(true),
                    checked.is_none(),
                    Box::new(cx.listener(move |this, on: &bool, w, cx| {
                        this.toggle_command(cmd, *on, w, cx);
                    })),
                ));
            }
        }

        if let Some(form) = self.picker.form.as_ref().and_then(WeakEntity::upgrade) {
            let locked = self.editing || change(self.current(), &line).is_some();
            let mut settings = Vec::new();
            for (spec, token) in steam_commands::settings(&filter, self.extras.is_proton_build) {
                let path = spec.path;
                let (checked, reason) = form.read(cx).steam_toggle_state(spec);
                let disabled = locked || reason.is_some();
                let target = form.downgrade();
                settings.push(switch_row(
                    path,
                    spec.label_text(),
                    Some(
                        reason
                            .unwrap_or_else(|| format!("{token} · {}", spec.tooltip_text()).into()),
                    ),
                    checked,
                    disabled,
                    Box::new(cx.listener(move |this, on: &bool, w, cx| {
                        if let Some(form) = target.upgrade() {
                            form.update(cx, |f, cx| f.set_steam_toggle(spec, *on, w, cx));
                            this.picker.managed_changed = true;
                            cx.notify();
                        }
                    })),
                ));
            }
            let mut links = Vec::new();
            for spec in steam_commands::links(&filter) {
                let path = spec.path;
                let target = form.downgrade();
                links.push(
                    CapsuleBtn::outline(path, spec.label_text())
                        .xs()
                        .btn_icon(IconName::ChevronRight)
                        .off(locked || self.picker.draft.is_some())
                        .tip(spec.tooltip_text())
                        .on_press(move |_, _, cx| {
                            if let Some(form) = target.upgrade() {
                                form.update(cx, |_, cx| cx.emit(JumpToField(spec)));
                            }
                        }),
                );
            }
            if !settings.is_empty() || !links.is_empty() {
                let note = if locked {
                    t("settings.steam_launch.quick.finish")
                } else {
                    t("settings.steam_launch.quick.managed")
                };
                rows.push(muted(note, cx).into_any_element());
                rows.extend(settings);
                if !links.is_empty() {
                    rows.push(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .children(links)
                            .into_any_element(),
                    );
                }
            }
        }
        if rows.is_empty() {
            rows.push(
                muted(t_args("settings.common.no_match", &[("query", &query)]), cx)
                    .into_any_element(),
            );
        }
        Some(body.children(rows).into_any_element())
    }
}
