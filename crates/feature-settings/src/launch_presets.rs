//! "Launch presets" panel of the Launch section: named sets of launch
//! settings (Irori's own and the user's), applied to the game being edited,
//! to the game defaults or to several games at once, and saved from them.

mod dialog;
mod review;
use dialog::open_apply_dialog;
#[cfg(test)]
pub(crate) use dialog::{filter_games, installed_games};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, rems,
};
use irori_core::{GameId, LaunchPreset};
use irori_runtime::graphics::HostGraphics;
use irori_ui::components::Pill;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_strong, hover_wash};
use irori_ui::{UiColors, backend, models};

use crate::form::FormTarget;
use crate::i18n::LanguageStamp;
use crate::widgets::{CAPSULE_RADIUS, ConfirmDialogSpec, capsule_input_shell, open_confirm_dialog};

/// Translation key stem of a built-in preset (`builtin:steam-deck-handheld`
/// → `settings.presets.builtin.steam_deck_handheld`).
pub(crate) fn builtin_key(id: &str) -> Option<String> {
    let slug = id.strip_prefix("builtin:")?;
    Some(format!(
        "settings.presets.builtin.{}",
        slug.replace('-', "_")
    ))
}

/// Translation key naming one settings key a preset holds.
pub(crate) fn setting_label_key(key: &str) -> &'static str {
    match key {
        "gamescope" => "settings.group.gamescope",
        crate::launch_programs::KEY => "settings.field.panel_launch_programs.label",
        _ => crate::registry::find(key).map_or("settings.presets.other_setting", |f| f.label),
    }
}

/// The preset's name in the interface language.
pub(crate) fn preset_name(preset: &LaunchPreset) -> SharedString {
    match builtin_key(&preset.id) {
        Some(stem) => t(&format!("{stem}.name")),
        None => preset.name.clone().into(),
    }
}

/// What the preset does: Irori's own description, or the settings it holds.
pub(super) fn preset_description(preset: &LaunchPreset) -> SharedString {
    if let Some(stem) = builtin_key(&preset.id) {
        return t(&format!("{stem}.description"));
    }
    let names: Vec<String> = preset
        .keys()
        .into_iter()
        .map(|k| t(setting_label_key(k)).to_string())
        .collect();
    t_args("settings.presets.sets", &[("settings", &names.join(", "))])
}

/// Whether applying this built-in preset to global game defaults is risky
/// because it throttles hardware or limits compatibility for modern games.
pub(crate) fn is_per_game_oriented(preset: &LaunchPreset) -> bool {
    preset.id == "builtin:older-32-bit-game"
}

/// Short setting labels shown as tags under a preset row.
fn preset_tags(preset: &LaunchPreset) -> Vec<SharedString> {
    const MAX_TAGS: usize = 4;
    let keys = preset.keys();
    let mut tags: Vec<SharedString> = keys
        .iter()
        .take(MAX_TAGS)
        .map(|k| t(setting_label_key(k)))
        .collect();
    if keys.len() > MAX_TAGS {
        tags.push(format!("+{}", keys.len() - MAX_TAGS).into());
    }
    tags
}

/// Whether NVIDIA-only built-in presets should be hidden on this host/target.
pub(super) fn should_hide_nvidia_preset(target: &FormTarget, has_nvidia_gpu: Option<bool>) -> bool {
    matches!(target, FormTarget::Game(_) | FormTarget::Defaults) && has_nvidia_gpu == Some(false)
}

pub(crate) struct LaunchPresetsPanel {
    target: FormTarget,
    presets: Vec<LaunchPreset>,
    /// Probed on Linux to hide NVIDIA-only built-in presets on AMD/Intel hosts.
    has_nvidia_gpu: Option<bool>,
    /// Selected preset id whose tonal preview shelf is expanded.
    selected: Option<String>,
    choosing: bool,
    /// The "Save as preset" name field while it is open.
    naming: Option<Entity<InputState>>,
    draft: LaunchPreset,
    omitted: std::collections::HashSet<&'static str>,
    error: Option<SharedString>,
    language: LanguageStamp,
    _naming_subscription: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl LaunchPresetsPanel {
    pub(crate) fn new(target: FormTarget, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        let probe_nvidia = matches!(target, FormTarget::Game(_) | FormTarget::Defaults);
        if probe_nvidia && cfg!(target_os = "linux") {
            let b = backend(cx);
            let app = b.settings.app();
            let job = irori_ui::run(cx, async move {
                b.spawn_blocking(move || HostGraphics::probe(&app).has_nvidia_driver())
                    .await
                    .map_err(anyhow::Error::from)
            });
            cx.spawn_in(window, async move |this, cx| {
                if let Ok(has_nv) = job.await {
                    let _ = this.update(cx, |this, cx| {
                        this.has_nvidia_gpu = Some(has_nv);
                        if !has_nv && this.selected.as_deref() == Some("builtin:low-latency-nvidia")
                        {
                            this.selected = None;
                        }
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        Self {
            target,
            presets: backend(cx).settings.launch_presets(),
            has_nvidia_gpu: None,
            selected: None,
            choosing: false,
            naming: None,
            draft: LaunchPreset::default(),
            omitted: Default::default(),
            error: None,
            language: LanguageStamp::new(),
            _naming_subscription: None,
            _subscriptions: vec![cx.observe(&settings, |this, _, cx| {
                this.presets = backend(cx).settings.launch_presets();
                if let Some(sel) = &this.selected
                    && !this.presets.iter().any(|p| p.id == *sel)
                {
                    this.selected = None;
                }
                cx.notify();
            })],
        }
    }

    fn game(&self) -> Option<&GameId> {
        match &self.target {
            FormTarget::Game(id) => Some(id),
            _ => None,
        }
    }

    fn apply(&mut self, preset: LaunchPreset, window: &mut Window, cx: &mut Context<Self>) {
        if self.game().is_none() && is_per_game_oriented(&preset) {
            let name = preset_name(&preset);
            let this = cx.entity().downgrade();
            open_confirm_dialog(
                ConfirmDialogSpec {
                    id_prefix: "preset-apply-defaults",
                    icon: IconName::TriangleAlert,
                    title: t_args(
                        "settings.presets.confirm_defaults.title",
                        &[("preset", &name)],
                    ),
                    description: t("settings.presets.confirm_defaults.description"),
                    confirm_label: t("settings.presets.apply_defaults"),
                    danger: true,
                },
                move |window, cx| {
                    this.update(cx, |this, cx| this.apply_now(preset.clone(), window, cx))
                        .ok();
                },
                window,
                cx,
            );
            return;
        }
        self.apply_now(preset, window, cx);
    }

    fn apply_now(&mut self, preset: LaunchPreset, window: &mut Window, cx: &mut Context<Self>) {
        let games = self
            .game()
            .map(|id| {
                let title = backend(cx)
                    .game(id)
                    .map(|g| g.title.clone())
                    .unwrap_or_else(|| id.app_name.to_string());
                vec![(id.clone(), title)]
            })
            .unwrap_or_default();
        review::open(preset, games, window, cx);
    }

    fn open_naming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let suggestion = self
            .game()
            .and_then(|id| b.game(id))
            .map(|g| g.title.clone())
            .unwrap_or_default();
        let overrides = match self.game() {
            Some(id) => b.settings.cached_overrides(id).unwrap_or_default(),
            None => irori_core::GameSettingsOverrides::diff(
                &irori_core::GameSettings::default(),
                &b.settings.app().game,
            ),
        };
        self.draft = LaunchPreset::capture(String::new(), suggestion, &overrides);
        self.omitted.clear();
        self.show_name(window, cx);
    }
    fn show_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let suggestion = self.draft.name.clone();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.presets.name_placeholder"))
                .default_value(suggestion)
        });
        self._naming_subscription = Some(cx.subscribe_in(
            &input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.save(window, cx),
                InputEvent::Change if this.error.take().is_some() => cx.notify(),
                _ => {}
            },
        ));
        input.focus_handle(cx).focus(window, cx);
        self.selected = None;
        self.choosing = false;
        self.naming = Some(input);
        self.error = None;
        cx.notify();
    }

    fn close_naming(&mut self, cx: &mut Context<Self>) {
        self.naming = None;
        self._naming_subscription = None;
        self.error = None;
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = &self.naming else { return };
        let name = input.read(cx).value().to_string();
        if name.trim().is_empty() {
            self.error = Some(t("settings.presets.error.name"));
            cx.notify();
            return;
        }
        let mut preset = self.draft.clone();
        preset.name = name.trim().to_owned();
        preset
            .values
            .retain(|k, _| !self.omitted.contains(k.as_str()));
        if preset.keys().is_empty() {
            self.error = Some(t("settings.presets.error.empty"));
            cx.notify();
            return;
        }
        let new = preset.id.is_empty();
        if new {
            preset.id = format!(
                "user:{:x}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|v| v.as_nanos())
                    .unwrap_or_default()
            );
        }
        let mut stored = false;
        backend(cx).settings.update_app(|a| {
            if new {
                a.launch_presets.push(preset.clone());
                stored = true;
            } else if let Some(old) = a.launch_presets.iter_mut().find(|p| p.id == preset.id) {
                *old = preset.clone();
                stored = true;
            }
        });
        if !stored {
            self.error = Some(t("settings.presets.stale"));
            cx.notify();
            return;
        }
        self.close_naming(cx);
        self.choosing = true;
        self.selected = Some(preset.id.clone());
        window.push_notification(
            Notification::success(t_args(
                "settings.presets.saved",
                &[("preset", &preset.name)],
            )),
            cx,
        );
    }

    fn confirm_remove(
        &mut self,
        preset: LaunchPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = t_args("settings.presets.remove.title", &[("preset", &preset.name)]);
        let id = preset.id;
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "preset-remove",
                icon: IconName::Trash,
                title,
                description: t("settings.presets.remove.description"),
                confirm_label: t("settings.common.remove"),
                danger: true,
            },
            move |_, cx| {
                backend(cx).settings.remove_launch_preset(&id);
            },
            window,
            cx,
        );
    }

    fn render_chip(&self, ix: usize, preset: &LaunchPreset, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let active_fg = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
        let pill_border = hairline_strong(cx);
        let hover = hover_wash(cx);
        let active = self.selected.as_deref() == Some(preset.id.as_str());
        let id = preset.id.clone();
        h_flex()
            .id(ElementId::Name(format!("preset-chip-{ix}").into()))
            .debug_selector(move || format!("preset-chip-{ix}"))
            .role(gpui_kit::Role::Button)
            .aria_label(preset_name(preset))
            .keyboard_focusable(cx)
            .cursor_pointer()
            .items_center()
            .gap_1p5()
            .px_3()
            .py_1()
            .rounded_full()
            .border_1()
            .text_xs()
            .when(active, |el| {
                el.bg(c.primary.opacity(0.16))
                    .border_color(c.primary)
                    .text_color(active_fg)
                    .font_semibold()
            })
            .when(!active, |el| {
                el.bg(c.muted_bg.opacity(0.45))
                    .border_color(pill_border)
                    .text_color(c.fg)
                    .font_medium()
                    .hover(move |s| s.bg(hover).border_color(c.primary.opacity(0.6)))
            })
            .child(
                Icon::new(if preset.is_builtin() {
                    IconName::Sparkles
                } else {
                    IconName::Bookmark
                })
                .size(rems(0.78))
                .flex_shrink_0()
                .text_color(if active { active_fg } else { c.muted }),
            )
            .child(preset_name(preset))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.naming = None;
                this._naming_subscription = None;
                this.error = None;
                this.selected = if this.selected.as_deref() == Some(id.as_str()) {
                    None
                } else {
                    Some(id.clone())
                };
                cx.notify();
            }))
            .into_any_element()
    }

    fn render_selected_shelf(
        &self,
        ix: usize,
        preset: &LaunchPreset,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let name = preset_name(preset);
        let tags = preset_tags(preset);
        let is_defaults = self.game().is_none();
        let prefer_games = is_defaults && is_per_game_oriented(preset);
        let apply_label = if !is_defaults {
            t("settings.presets.apply")
        } else {
            t("settings.presets.apply_defaults")
        };
        let (apply, to_games, remove) = (preset.clone(), preset.clone(), preset.clone());
        let apply_btn = {
            let btn = Button::new(ElementId::Name(format!("preset-apply-{ix}").into()))
                .small()
                .rounded(CAPSULE_RADIUS)
                .label(apply_label)
                .accessibility_label(t_args("settings.presets.apply_named", &[("preset", &name)]))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.apply(apply.clone(), window, cx);
                    this.selected = None;
                    cx.notify();
                }));
            if prefer_games {
                btn.outline()
            } else {
                btn.primary()
            }
        };
        let games_btn = {
            let btn = Button::new(ElementId::Name(format!("preset-games-{ix}").into()))
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::Layers)
                .label(t("settings.presets.apply_to_games"))
                .accessibility_label(t_args(
                    "settings.presets.apply_to_games_named",
                    &[("preset", &name)],
                ))
                .on_click(move |_, window, cx| open_apply_dialog(to_games.clone(), window, cx));
            if prefer_games {
                btn.primary()
            } else {
                btn.outline()
            }
        };
        let duplicate = preset.clone();
        let edit = preset.clone();
        let actions = h_flex()
            .gap_1p5()
            .flex_wrap()
            .flex_shrink_0()
            .items_center()
            .child(apply_btn)
            .child(games_btn)
            .child(
                Button::new(("preset-duplicate", ix))
                    .ghost()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Copy)
                    .tooltip(t("settings.controller_map.games.profile_duplicate"))
                    .accessibility_label(t("settings.controller_map.games.profile_duplicate"))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.draft = duplicate.clone();
                        this.draft.name = format!(
                            "{} · {}",
                            preset_name(&duplicate),
                            t("settings.common.copy")
                        );
                        this.draft.id.clear();
                        this.omitted.clear();
                        this.show_name(w, cx);
                    })),
            )
            .when(!preset.is_builtin(), |row| {
                row.child(
                    Button::new(("preset-edit", ix))
                        .ghost()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Pencil)
                        .tooltip(t("settings.common.edit"))
                        .accessibility_label(t("settings.common.edit"))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.draft = edit.clone();
                            this.omitted.clear();
                            this.show_name(w, cx);
                        })),
                )
            })
            .when(!preset.is_builtin(), |row| {
                row.child(
                    Button::new(ElementId::Name(format!("preset-remove-{ix}").into()))
                        .ghost()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Trash)
                        .tooltip(t("settings.common.remove"))
                        .accessibility_label(t_args(
                            "settings.presets.remove_named",
                            &[("preset", &name)],
                        ))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.confirm_remove(remove.clone(), window, cx)
                        })),
                )
            })
            .child(
                Button::new("preset-shelf-close")
                    .ghost()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Close)
                    .tooltip(t("settings.common.cancel"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.selected = None;
                        cx.notify();
                    })),
            );
        h_flex()
            .id(ElementId::Name(format!("preset-row-{ix}").into()))
            .debug_selector(move || format!("preset-row-{ix}"))
            .w_full()
            .items_start()
            .justify_between()
            .flex_wrap()
            .gap_3()
            .px_4()
            .py_3()
            .bg(c.muted_bg.opacity(0.45))
            .border_t_1()
            .border_color(c.hairline)
            .child(
                v_flex()
                    .flex_1()
                    .min_w(rems(16.))
                    .gap_1()
                    .child(div().text_sm().font_semibold().child(name))
                    .child(
                        div()
                            .min_w_0()
                            .text_xs()
                            .text_color(c.muted)
                            .child(preset_description(preset)),
                    )
                    .when(!tags.is_empty(), |col| {
                        col.child(
                            h_flex()
                                .flex_wrap()
                                .gap_1()
                                .pt_1()
                                .children(tags.into_iter().map(Pill::neutral)),
                        )
                    }),
            )
            .child(actions)
            .into_any_element()
    }
}

impl Render for LaunchPresetsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() && self.naming.is_some() {
            cx.defer_in(window, |this, window, cx| this.show_name(window, cx));
        }
        let c = UiColors::of(cx);
        let hide_nvidia = should_hide_nvidia_preset(&self.target, self.has_nvidia_gpu);
        let presets: Vec<LaunchPreset> = self
            .presets
            .iter()
            .filter(|p| !(hide_nvidia && p.id == "builtin:low-latency-nvidia"))
            .cloned()
            .collect();
        let chips = h_flex()
            .w_full()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(c.hairline)
            .flex_wrap()
            .items_center()
            .gap_2()
            .when(presets.is_empty(), |row| {
                row.child(
                    div()
                        .text_xs()
                        .text_color(c.muted)
                        .child(t("settings.presets.empty")),
                )
            })
            .children(
                presets
                    .iter()
                    .enumerate()
                    .map(|(ix, p)| self.render_chip(ix, p, cx)),
            );
        let save_help = if self.game().is_some() {
            t("settings.presets.save_help_game")
        } else {
            t("settings.presets.save_help_defaults")
        };
        let header = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2p5()
            .px_4()
            .py_2p5()
            .child(irori_ui::surface::icon_halo(
                IconName::Layers,
                c.primary,
                rems(2.),
                cx,
            ))
            .child(
                v_flex()
                    .flex_1()
                    .min_w(rems(13.))
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("settings.group.presets")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .child(t("settings.launch.preset_hint")),
                    ),
            )
            .child(
                Button::new("preset-choose")
                    .debug_selector(|| "preset-choose".into())
                    .outline()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(if self.choosing {
                        IconName::ChevronUp
                    } else {
                        IconName::ChevronDown
                    })
                    .label(t("settings.launch.preset_title"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.choosing = !this.choosing;
                        this.selected = None;
                        this.close_naming(cx);
                    })),
            )
            .child(
                Button::new("preset-new")
                    .debug_selector(|| "preset-new".into())
                    .ghost()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Plus)
                    .label(t("settings.presets.save_as"))
                    .tooltip(save_help)
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.naming.is_some() {
                            this.close_naming(cx);
                        } else {
                            this.open_naming(window, cx);
                        }
                    })),
            );
        let selected_shelf = self.selected.as_deref().and_then(|sel| {
            presets
                .iter()
                .enumerate()
                .find(|(_, p)| p.id == sel)
                .map(|(ix, p)| self.render_selected_shelf(ix, p, cx))
        });
        let naming_shelf = self.naming.as_ref().map(|input| {
            v_flex()
                .w_full()
                .gap_2()
                .px_4()
                .py_3()
                .bg(c.muted_bg.opacity(0.45))
                .border_t_1()
                .border_color(c.hairline)
                .child(
                    h_flex().flex_wrap().gap_3().children(
                        self.draft
                            .keys()
                            .into_iter()
                            .enumerate()
                            .map(|(index, key)| {
                                gpui_kit::component::checkbox::Checkbox::new(("save-key", index))
                                    .checked(!self.omitted.contains(key))
                                    .label(t(setting_label_key(key)))
                                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                        if *on {
                                            this.omitted.remove(key);
                                        } else {
                                            this.omitted.insert(key);
                                        }
                                        cx.notify();
                                    }))
                            }),
                    ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .flex_wrap()
                        .child(
                            capsule_input_shell(cx)
                                .flex_1()
                                .min_w_40()
                                .child(Input::new(input).appearance(false)),
                        )
                        .child(
                            Button::new("preset-save")
                                .primary()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::Check)
                                .label(t("settings.common.save"))
                                .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                        )
                        .child(
                            Button::new("preset-save-cancel")
                                .ghost()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .label(t("settings.common.cancel"))
                                .on_click(cx.listener(|this, _, _, cx| this.close_naming(cx))),
                        ),
                )
                .when_some(self.error.clone(), |col, e| {
                    col.child(div().text_xs().text_color(c.danger).child(e))
                })
        });
        v_flex()
            .id("launch-presets")
            .w_full()
            .child(header)
            .children(self.choosing.then_some(chips))
            .children(selected_shelf)
            .children(naming_shelf)
    }
}

#[cfg(test)]
mod tests;
