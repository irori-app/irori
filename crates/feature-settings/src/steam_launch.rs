//! A Steam game's launch options in Steam itself (Launch section): the line
//! Steam starts the game with (`VAR=value wrapper %command% arguments`),
//! read from and written to the account's `localconfig.vdf` through
//! `irori_steam::SteamStore`.
//!
//! Steam rewrites that file when it exits, so a new line is saved only
//! while Steam is closed. When it runs, Irori asks before closing it, and
//! never closes it in Steam's Game Mode.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, ClipboardItem, Context, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div,
};
use irori_core::GameId;
use irori_services::steam_launch_compose::{
    SteamGameLaunchExtras, SteamLaunchScope, merge_into_steam_line,
};
use irori_steam::{LaunchOptionsState, SteamStore};
use irori_ui::components::StoreLogo;
use irori_ui::i18n::t;
use irori_ui::surface::surface_inset;
use irori_ui::{backend, models};

use crate::hud::steam_guide::open_steam_launch_guide_dialog;
use crate::steam_launch_bar::{
    compose_for_ui_with_extras, feature_badge_label, flush_sidecars, save_to_steam_with_callback,
};
use crate::widgets::{
    CAPSULE_RADIUS, capsule_input_shell, muted, plain_tooltip, semantic_pill_tag,
};

/// Emitted whenever [`SteamLaunchPanel`] saves or clears Steam's `LaunchOptions`
/// so sibling surfaces (such as the pinned sidebar card) update immediately.
#[derive(Debug, Clone)]
pub(crate) struct SteamLaunchSaved(pub(crate) Option<String>);

enum Load {
    Loading,
    Ready(LaunchOptionsState),
    Failed(SharedString),
}

pub(crate) struct SteamLaunchPanel {
    id: GameId,
    steam: Arc<SteamStore>,
    load: Load,
    extras: SteamGameLaunchExtras,
    editing: bool,
    input: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SteamLaunchSaved> for SteamLaunchPanel {}

/// What saving `typed` means: `None` when it is what Steam has already,
/// else the line to write (`Some(None)` clears it).
fn change(current: Option<&str>, typed: &str) -> Option<Option<String>> {
    let typed = typed.trim();
    let wanted = (!typed.is_empty()).then(|| typed.to_string());
    (wanted.as_deref() != current).then_some(wanted)
}

impl SteamLaunchPanel {
    pub(crate) fn new(
        id: GameId,
        steam: Arc<SteamStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("settings.steam_launch.placeholder"))
        });
        let sub = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.save_typed(window, cx);
            }
        });
        let settings_model = models(cx).settings.clone();
        let settings_sub = cx.observe(&settings_model, |_, _, cx| cx.notify());
        let mut this = Self {
            id,
            steam,
            load: Load::Loading,
            extras: SteamGameLaunchExtras::default(),
            editing: false,
            input,
            _subscriptions: vec![sub, settings_sub],
        };
        this.reload(window, cx);
        this.reload_extras(window, cx);
        this
    }

    /// Update the panel's cached Steam line after another surface (like the
    /// pinned sidebar card) saved directly to `localconfig.vdf`.
    pub(crate) fn sync_saved_line(
        &mut self,
        line: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Load::Ready(state) = &mut self.load {
            state.line = line.clone();
            state.steam_running = false;
        }
        let shown = line.unwrap_or_default();
        self.editing = false;
        self.input
            .update(cx, |s, cx| s.set_value(shown, window, cx));
        cx.notify();
    }

    pub(crate) fn reload_extras(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { Ok(b.load_steam_launch_extras(&id).await) });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(extras) = task.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.extras = extras;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn title(&self, cx: &Context<Self>) -> String {
        backend(cx)
            .game(&self.id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| self.id.app_name.to_string())
    }

    fn current(&self) -> Option<&str> {
        match &self.load {
            Load::Ready(state) => state.line.as_deref(),
            _ => None,
        }
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let steam = self.steam.clone();
        let app = self.id.app_name.to_string();
        let task = irori_ui::run(cx, async move { steam.launch_options(&app).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(state) => {
                        let line = state.line.clone().unwrap_or_default();
                        this.input.update(cx, |s, cx| s.set_value(line, window, cx));
                        this.load = Load::Ready(state);
                    }
                    Err(e) => this.load = Load::Failed(format!("{e:#}").into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn save_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.input.read(cx).value().to_string();
        self.choose(typed, window, cx);
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choose(String::new(), window, cx);
    }

    fn choose(&mut self, typed: String, window: &mut Window, cx: &mut Context<Self>) {
        let Load::Ready(state) = &self.load else {
            return;
        };
        let Some(line) = change(state.line.as_deref(), &typed) else {
            return;
        };
        let weak = cx.entity().downgrade();
        let on_saved = Arc::new(
            move |saved: Option<String>, window: &mut Window, cx: &mut gpui_kit::App| {
                let _ = weak.update(cx, |this, cx| {
                    this.sync_saved_line(saved.clone(), window, cx);
                    cx.emit(SteamLaunchSaved(saved));
                });
            },
        );
        save_to_steam_with_callback(self.id.clone(), line, Some(on_saved), window, cx);
    }

    /// The line shown, once read.
    #[cfg(test)]
    pub(crate) fn state_for_test(&self) -> Option<&LaunchOptionsState> {
        match &self.load {
            Load::Ready(state) => Some(state),
            _ => None,
        }
    }
}

impl Render for SteamLaunchPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = match &self.load {
            Load::Loading => {
                return v_flex().child(muted(t("settings.steam_launch.loading"), cx));
            }
            Load::Failed(error) => {
                return v_flex().child(
                    Alert::error("steam-launch-error", error.clone())
                        .title(t("settings.steam_launch.load_failed")),
                );
            }
            Load::Ready(state) => state,
        };
        let session_note = (state.steam_running && !state.can_close_steam)
            .then(|| t("settings.steam_launch.session"));
        let has_line = self.current().is_some();
        let typed_changed = change(self.current(), &self.input.read(cx).value()).is_some();
        let (primary, success, warning, muted_fg, mono) = {
            let th = cx.theme();
            (
                th.primary,
                th.success,
                th.warning,
                th.muted_foreground,
                th.mono_font_family.clone(),
            )
        };
        let help_tip = t("settings.steam_launch.help");
        let scope = SteamLaunchScope::PerGame(self.id.clone());
        let comp = compose_for_ui_with_extras(&scope, &self.extras, cx);
        let saved_norm = state
            .line
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let merged = merge_into_steam_line(saved_norm.as_deref(), &comp, &self.extras);
        let dirty = merged != saved_norm;
        let show_compact_view = !self.editing && (!comp.features.is_empty() || dirty || has_line);
        let display_cmd = if dirty {
            merged.clone()
        } else {
            saved_norm.clone()
        };

        if !show_compact_view {
            let cancel_btn = (!comp.features.is_empty() || dirty || has_line).then(|| {
                let reset_val = saved_norm.clone().unwrap_or_default();
                Button::new("steam-launch-cancel-edit")
                    .ghost()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .label(t("settings.common.cancel"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.editing = false;
                        this.input
                            .update(cx, |s, cx| s.set_value(reset_val.clone(), window, cx));
                        cx.notify();
                    }))
            });
            return v_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            capsule_input_shell(cx)
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .flex_1()
                                .min_w_64()
                                .child(
                                    div()
                                        .id("steam-launch-brand")
                                        .flex_shrink_0()
                                        .tooltip(move |window, cx| {
                                            plain_tooltip(help_tip.clone(), window, cx)
                                        })
                                        .child(
                                            StoreLogo::Steam.icon().small().text_color(muted_fg),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .font_family(mono)
                                        .child(Input::new(&self.input).appearance(false)),
                                ),
                        )
                        .child(
                            Button::new("steam-launch-save")
                                .primary()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::Check)
                                .label(t("settings.steam_bar.save_to_steam"))
                                .disabled(!typed_changed)
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.save_typed(window, cx)),
                                ),
                        )
                        .children(cancel_btn),
                )
                .when_some(session_note, |body, note| body.child(muted(note, cx)));
        }

        let status_pill = if dirty {
            semantic_pill_tag(t("settings.steam_bar.unsaved_short"), warning, cx)
        } else {
            semantic_pill_tag(t("settings.steam_bar.synced_short"), success, cx)
        };
        let badges = comp
            .features
            .iter()
            .map(|f| semantic_pill_tag(feature_badge_label(f), primary, cx));

        let save_btn = dirty.then(|| {
            let comp_apply = comp.clone();
            let scope_apply = scope.clone();
            let target = merged.clone().unwrap_or_default();
            let label = if merged.is_some() {
                t("settings.steam_bar.save_to_steam")
            } else {
                t("settings.steam_bar.clear_irori")
            };
            Button::new("steam-launch-apply-irori")
                .primary()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::Check)
                .label(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    flush_sidecars(&comp_apply, &scope_apply, cx);
                    this.choose(target.clone(), window, cx);
                }))
        });

        let copy_btn = display_cmd.as_ref().map(|cmd| {
            let comp_copy = comp.clone();
            let scope_copy = scope.clone();
            let cmd_copy = cmd.clone();
            Button::new("steam-launch-copy-irori")
                .outline()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::Copy)
                .label(t("settings.common.copy"))
                .on_click(move |_, window, cx| {
                    flush_sidecars(&comp_copy, &scope_copy, cx);
                    cx.write_to_clipboard(ClipboardItem::new_string(cmd_copy.clone()));
                    window.push_notification(
                        Notification::success(t("settings.hud.steam.copied")),
                        cx,
                    );
                })
        });

        let guide_btn = display_cmd.as_ref().map(|cmd| {
            let comp_guide = comp.clone();
            let scope_guide = scope.clone();
            let cmd_ss: SharedString = cmd.clone().into();
            let title = SharedString::from(self.title(cx));
            Button::new("steam-launch-guide")
                .ghost()
                .xsmall()
                .rounded_full()
                .icon(IconName::CircleQuestionMark)
                .tooltip(t("settings.hud.steam.how_to_paste"))
                .on_click(move |_, window, cx| {
                    flush_sidecars(&comp_guide, &scope_guide, cx);
                    open_steam_launch_guide_dialog(
                        None,
                        cmd_ss.clone(),
                        Some(title.clone()),
                        t("settings.common.copy"),
                        t("settings.hud.steam.copied"),
                        window,
                        cx,
                    );
                })
        });

        let edit_seed = display_cmd
            .clone()
            .or_else(|| saved_norm.clone())
            .unwrap_or_default();
        let edit_btn = Button::new("steam-launch-edit")
            .ghost()
            .xsmall()
            .rounded_full()
            .icon(IconName::Pencil)
            .tooltip(t("settings.common.edit"))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.editing = true;
                this.input
                    .update(cx, |s, cx| s.set_value(edit_seed.clone(), window, cx));
                cx.notify();
            }));

        let clear_btn = has_line.then(|| {
            Button::new("steam-launch-clear")
                .ghost()
                .xsmall()
                .rounded_full()
                .icon(IconName::Trash)
                .tooltip(t("settings.steam_launch.clear"))
                .on_click(cx.listener(|this, _, window, cx| this.clear(window, cx)))
        });

        let cmd_box = display_cmd.map(|cmd| {
            let cmd_ss: SharedString = cmd.into();
            surface_inset(cx)
                .id("steam-launch-command-box")
                .w_full()
                .min_w_0()
                .px_3()
                .py_2()
                .overflow_hidden()
                .truncate()
                .text_xs()
                .font_family(mono)
                .tooltip({
                    let full = cmd_ss.clone();
                    move |window, cx| Tooltip::new(full.clone()).build(window, cx)
                })
                .child(cmd_ss)
        });

        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .child(StoreLogo::Steam.icon().small().text_color(muted_fg))
                            .child(status_pill)
                            .children(badges),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1()
                            .children(save_btn)
                            .children(copy_btn)
                            .children(guide_btn)
                            .child(edit_btn)
                            .children(clear_btn),
                    ),
            )
            .children(cmd_box)
            .when_some(session_note, |body, note| body.child(muted(note, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_changes_only_what_differs() {
        assert_eq!(change(Some("-novid"), " -novid "), None);
        assert_eq!(change(None, "   "), None);
        assert_eq!(change(Some("-novid"), ""), Some(None));
        assert_eq!(
            change(None, "%command% -x"),
            Some(Some("%command% -x".to_string()))
        );
    }
}
