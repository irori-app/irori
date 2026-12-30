//! A Steam game's launch options in Steam itself (Launch section): the line
//! Steam starts the game with (`VAR=value wrapper %command% arguments`),
//! read from and written to the account's `localconfig.vdf` through
//! `irori_steam::SteamStore`.

mod picker;

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, ClipboardItem, Context, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div,
};
use irori_core::GameId;
use irori_services::steam_launch_compose::{SteamGameLaunchExtras, SteamLaunchScope};
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, Pill, PillTone, StoreLogo};
use irori_ui::i18n::t;
use irori_ui::store_ports::steam::{LaunchOptionsState, SteamPort};
use irori_ui::surface::surface_inset;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::launch_programs::CapsuleBtnExt as _;
use crate::registry::steam_commands::change;
use crate::steam_launch_bar::{
    compose_for_ui_with_extras, feature_badge_label, flush_sidecars, save_to_steam_with_callback,
};
use crate::user_actions::make_input;
use crate::widgets::{capsule_input_shell, muted};
use irori_ui_dialogs::perf::open_steam_launch_guide_dialog;
use irori_ui_dialogs::perf::steam_header::SteamPreview;

#[derive(Debug, Clone)]
pub(crate) struct SteamLaunchSaved(pub(crate) Option<String>);

enum Load {
    Loading,
    Ready(LaunchOptionsState),
    Failed(SharedString),
}

pub(crate) struct SteamLaunchPanel {
    id: GameId,
    steam: Arc<dyn SteamPort>,
    load: Load,
    extras: SteamGameLaunchExtras,
    editing: bool,
    picker: picker::Picker,
    input: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SteamLaunchSaved> for SteamLaunchPanel {}

fn xs_icon_btn(
    id: &'static str,
    icon: IconName,
    tip: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    CapsuleBtn::new(id.into(), CapsuleBtnVariant::Ghost)
        .xs()
        .btn_icon(icon)
        .tip(tip)
        .on_press(on_click)
}

impl SteamLaunchPanel {
    pub(crate) fn new(
        id: GameId,
        steam: Arc<dyn SteamPort>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = make_input(
            String::new(),
            t("settings.steam_launch.placeholder"),
            window,
            cx,
        );
        let settings_model = models(cx).settings.clone();
        let mut this = Self {
            _subscriptions: vec![
                cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, w, cx| match ev {
                    InputEvent::PressEnter { .. } => this.save_typed(w, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                }),
                cx.observe(&settings_model, |_, _, cx| cx.notify()),
            ],
            id,
            steam,
            load: Load::Loading,
            extras: SteamGameLaunchExtras::default(),
            editing: false,
            picker: picker::Picker::default(),
            input,
        };
        this.reload(window, cx);
        this.reload_extras(window, cx);
        this
    }

    pub(crate) fn attach_form(&mut self, form: gpui_kit::WeakEntity<crate::form::SettingsForm>) {
        self.picker.form = Some(form);
    }

    pub(crate) fn command_draft(&self) -> (Option<&str>, bool) {
        (self.picker.draft.as_deref(), self.picker.managed_changed)
    }

    pub(crate) fn sync_saved_line(
        &mut self,
        line: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Load::Ready(state) = &mut self.load {
            (state.line, state.steam_running) = (line.clone(), false);
        }
        self.editing = false;
        self.picker.draft = None;
        self.picker.managed_changed = false;
        self.input
            .update(cx, |s, cx| s.set_value(line.unwrap_or_default(), w, cx));
        cx.notify();
    }

    pub(crate) fn reload_extras(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move { Ok(b.load_steam_launch_extras(&id).await) });
        cx.spawn_in(w, async move |this, cx| {
            if let Ok(extras) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.extras = extras;
                    cx.notify();
                });
            }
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

    fn reload(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (steam, app) = (self.steam.clone(), self.id.app_name.to_string());
        let task = irori_ui::run(cx, async move { steam.launch_options(&app).await });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                match result {
                    Ok(state) => {
                        let line = state.line.clone().unwrap_or_default();
                        this.input.update(cx, |s, cx| s.set_value(line, w, cx));
                        this.load = Load::Ready(state);
                    }
                    Err(e) => this.load = Load::Failed(format!("{e:#}").into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn editor_row(&self, has_compact: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let typed_changed = change(self.current(), &self.input.read(cx).value()).is_some();
        let (c, mono) = (UiColors::of(cx), cx.theme().mono_font_family.clone());
        let help_tip = t("settings.steam_launch.help");
        let cancel_btn = (has_compact || typed_changed).then(|| {
            let reset_val = self.current().unwrap_or_default().to_owned();
            CapsuleBtn::ghost("steam-launch-cancel-edit", t("settings.common.cancel")).on_press(
                cx.listener(move |this, _, w, cx| {
                    this.editing = false;
                    this.input
                        .update(cx, |s, cx| s.set_value(reset_val.clone(), w, cx));
                    cx.notify();
                }),
            )
        });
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
                            .tooltip(move |w, cx| irori_ui::tooltip::plain(help_tip.clone(), w, cx))
                            .child(StoreLogo::Steam.icon().small().text_color(c.muted)),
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
                CapsuleBtn::primary("steam-launch-save", t("settings.steam_bar.save_to_steam"))
                    .btn_icon(IconName::Check)
                    .off(!typed_changed)
                    .on_press(cx.listener(|this, _, w, cx| this.save_typed(w, cx))),
            )
            .children(cancel_btn)
    }

    fn save_typed(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let typed = self.input.read(cx).value().to_string();
        self.choose(typed, w, cx);
    }

    fn choose(&mut self, typed: String, w: &mut Window, cx: &mut Context<Self>) {
        let Load::Ready(state) = &self.load else {
            return;
        };
        let Some(line) = change(state.line.as_deref(), &typed) else {
            return;
        };
        let weak = cx.entity().downgrade();
        let on_saved = Arc::new(move |saved: Option<String>, w: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |this, cx| {
                this.sync_saved_line(saved.clone(), w, cx);
                cx.emit(SteamLaunchSaved(saved));
            });
        });
        save_to_steam_with_callback(self.id.clone(), line, Some(on_saved), w, cx);
    }

    #[cfg(test)]
    pub(crate) fn state_for_test(&self) -> Option<&LaunchOptionsState> {
        match &self.load {
            Load::Ready(state) => Some(state),
            _ => None,
        }
    }
}

impl Render for SteamLaunchPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = match &self.load {
            Load::Loading => return v_flex().child(muted(t("settings.steam_launch.loading"), cx)),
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
        let (c, mono) = (UiColors::of(cx), cx.theme().mono_font_family.clone());
        let scope = SteamLaunchScope::PerGame(self.id.clone());
        let has_draft = self.picker.draft.is_some();
        let SteamPreview {
            saved,
            comp,
            merged,
        } = SteamPreview::new(
            state.line.as_deref(),
            self.picker.draft.as_deref(),
            self.picker.managed_changed,
            &self.extras,
            || compose_for_ui_with_extras(&scope, &self.extras, cx),
        );
        let dirty = merged != saved;
        let has_compact = !comp.features.is_empty() || dirty || has_line || has_draft;
        let display_cmd = merged.clone();
        let picker = self.command_picker(window, cx);
        if self.editing || !has_compact {
            return v_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(self.editor_row(has_compact, cx))
                .children(picker)
                .when_some(session_note, |body, note| body.child(muted(note, cx)));
        }

        let status_pill = if dirty {
            Pill::tonal(t("settings.steam_bar.unsaved_short"), PillTone::Warning)
        } else {
            Pill::tonal(t("settings.steam_bar.synced_short"), PillTone::Success)
        };
        let badges = comp
            .features
            .iter()
            .map(|f| Pill::tonal(feature_badge_label(f), PillTone::Primary));

        let save_btn = dirty.then(|| {
            let (ca, sa, target) = (
                comp.clone(),
                scope.clone(),
                merged.clone().unwrap_or_default(),
            );
            let label = if merged.is_some() || has_draft {
                t("settings.steam_bar.save_to_steam")
            } else {
                t("settings.steam_bar.clear_irori")
            };
            CapsuleBtn::primary("steam-launch-apply-irori", label)
                .debug("steam-launch-apply-irori")
                .xs()
                .btn_icon(IconName::Check)
                .on_press(cx.listener(move |this, _, w, cx| {
                    flush_sidecars(&ca, &sa, cx);
                    this.choose(target.clone(), w, cx);
                }))
        });

        let copy_btn = display_cmd.as_ref().map(|cmd| {
            let (cc, sc, cmd_copy) = (comp.clone(), scope.clone(), cmd.clone());
            CapsuleBtn::outline("steam-launch-copy-irori", t("settings.common.copy"))
                .xs()
                .btn_icon(IconName::Copy)
                .on_press(move |_, w, cx| {
                    flush_sidecars(&cc, &sc, cx);
                    cx.write_to_clipboard(ClipboardItem::new_string(cmd_copy.clone()));
                    w.push_notification(Notification::success(t("settings.hud.steam.copied")), cx);
                })
        });

        let guide_btn = display_cmd.as_ref().map(|cmd| {
            let (cg, sg) = (comp.clone(), scope.clone());
            let (cmd_ss, title) = (
                SharedString::from(cmd.clone()),
                SharedString::from(self.title(cx)),
            );
            xs_icon_btn(
                "steam-launch-guide",
                IconName::CircleQuestionMark,
                t("settings.hud.steam.how_to_paste"),
                move |_, w, cx| {
                    flush_sidecars(&cg, &sg, cx);
                    open_steam_launch_guide_dialog(
                        None,
                        cmd_ss.clone(),
                        Some(title.clone()),
                        t("settings.common.copy"),
                        t("settings.hud.steam.copied"),
                        w,
                        cx,
                    );
                },
            )
        });

        let edit_seed = display_cmd
            .clone()
            .or_else(|| saved.filter(|_| !has_draft))
            .unwrap_or_default();
        let edit_btn = xs_icon_btn(
            "steam-launch-edit",
            IconName::Pencil,
            t("settings.common.edit"),
            cx.listener(move |this, _, w, cx| {
                this.editing = true;
                this.picker.draft = None;
                this.input
                    .update(cx, |s, cx| s.set_value(edit_seed.clone(), w, cx));
                cx.notify();
            }),
        );
        let cancel_draft = has_draft.then(|| {
            CapsuleBtn::ghost("steam-commands-cancel", t("settings.common.cancel"))
                .debug("steam-commands-cancel")
                .xs()
                .on_press(cx.listener(|this, _, _, cx| {
                    this.picker.draft = None;
                    cx.notify();
                }))
        });
        let clear_btn = (has_line && !has_draft).then(|| {
            xs_icon_btn(
                "steam-launch-clear",
                IconName::Trash,
                t("settings.steam_launch.clear"),
                cx.listener(|this, _, w, cx| this.choose(String::new(), w, cx)),
            )
        });
        let cmd_box = display_cmd.map(|cmd| {
            let cmd_ss: SharedString = cmd.into();
            let full = cmd_ss.clone();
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
                .tooltip(move |w, cx| Tooltip::new(full.clone()).build(w, cx))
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
                            .child(StoreLogo::Steam.icon().small().text_color(c.muted))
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
                            .children(cancel_draft)
                            .children(clear_btn),
                    ),
            )
            .children(cmd_box)
            .children(picker)
            .when_some(session_note, |body, note| body.child(muted(note, cx)))
    }
}

#[cfg(test)]
mod tests;
