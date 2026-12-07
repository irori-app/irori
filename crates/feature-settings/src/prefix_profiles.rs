//! 1-click Winetricks prefix profile selector (`None | Gaming | Custom…`)
//! with progressive disclosure for grouped presets, individual verb picking,
//! and saving/deleting custom profiles.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div,
};
use irori_core::prefix_profiles::{
    CustomPrefixProfile, PREFIX_VERB_GROUPS, PROFILE_GAMING_ID, PROFILE_NONE_ID,
    VerbValidationError, make_custom_profile_id, resolve_profile, sanitize_verbs, validate_verb,
};
use irori_core::settings::GameSettingsOverrides;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};
use serde_json::Value;

use crate::form::FormTarget;
use crate::i18n::LanguageStamp;
use crate::widgets::{SegmentedOption, capsule_choice, muted};

/// Returns the localized label for a curated verb group ID.
fn group_label(id: &str) -> SharedString {
    match id {
        "direct3d" => t("settings.prefix_profile.group.direct3d"),
        "vcrun" => t("settings.prefix_profile.group.vcrun"),
        "xaudio" => t("settings.prefix_profile.group.xaudio"),
        "fonts" => t("settings.prefix_profile.group.fonts"),
        _ => SharedString::from(id.to_string()),
    }
}

/// Interactive prefix profile selector rendered inside `Settings > Game defaults > Wine/Proton`
/// and `Game Settings > Wine/Proton`.
pub(crate) struct PrefixProfilePicker {
    target: FormTarget,
    custom_open: bool,
    editing_id: Option<String>,
    draft_verbs: Vec<String>,
    name_input: Entity<InputState>,
    verb_input: Entity<InputState>,
    error: Option<SharedString>,
    language: LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

impl PrefixProfilePicker {
    pub(crate) fn new(target: FormTarget, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.prefix_profile.custom_name_placeholder"))
        });
        let verb_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.prefix_profile.custom_verb_placeholder"))
        });
        let settings_model = models(cx).settings.clone();
        let subscriptions = vec![
            cx.observe(&settings_model, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &verb_input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.add_manual_verb(window, cx),
                    InputEvent::Change if this.error.take().is_some() => cx.notify(),
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &name_input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.save_custom_profile(window, cx),
                    InputEvent::Change if this.error.take().is_some() => cx.notify(),
                    _ => {}
                },
            ),
        ];
        Self {
            target,
            custom_open: false,
            editing_id: None,
            draft_verbs: Vec::new(),
            name_input,
            verb_input,
            error: None,
            language: LanguageStamp::new(),
            _subscriptions: subscriptions,
        }
    }

    fn active_profile_id(&self, cx: &App) -> String {
        let b = backend(cx);
        let raw = match &self.target {
            FormTarget::Game(id) => b.settings.game(id).prefix_profile,
            FormTarget::Defaults | FormTarget::App => b.settings.app().game.prefix_profile.clone(),
        };
        if raw.trim().is_empty() {
            PROFILE_NONE_ID.to_string()
        } else {
            raw
        }
    }

    fn select_profile(&mut self, profile_id: String, cx: &mut Context<Self>) {
        let b = backend(cx);
        match &self.target {
            FormTarget::Game(id) => {
                let defaults = b.settings.app().game.clone();
                let planned = GameSettingsOverrides::override_value(
                    &defaults,
                    "iroriPrefixProfile",
                    Value::String(profile_id),
                );
                b.settings.set_game_value(id, "iroriPrefixProfile", planned);
            }
            FormTarget::Defaults | FormTarget::App => {
                b.settings
                    .update_app(|app| app.game.prefix_profile = profile_id);
            }
        }
        self.custom_open = false;
        self.editing_id = None;
        self.error = None;
        cx.notify();
    }

    fn open_custom_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.custom_open && self.editing_id.is_none() {
            self.custom_open = false;
            self.error = None;
            cx.notify();
            return;
        }
        self.custom_open = true;
        self.editing_id = None;
        self.draft_verbs.clear();
        self.error = None;
        self.name_input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.verb_input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        cx.notify();
    }

    fn open_custom_edit(
        &mut self,
        profile: &CustomPrefixProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.custom_open = true;
        self.editing_id = Some(profile.id.clone());
        self.draft_verbs = sanitize_verbs(&profile.verbs);
        self.error = None;
        let name = profile.name.clone();
        self.name_input
            .update(cx, |s, cx| s.set_value(name, window, cx));
        self.verb_input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        cx.notify();
    }

    fn has_draft_verb(&self, verb: &str) -> bool {
        self.draft_verbs
            .iter()
            .any(|v| v.eq_ignore_ascii_case(verb))
    }

    fn toggle_draft_verb(&mut self, verb: &str, cx: &mut Context<Self>) {
        if let Some(pos) = self
            .draft_verbs
            .iter()
            .position(|v| v.eq_ignore_ascii_case(verb))
        {
            self.draft_verbs.remove(pos);
        } else if validate_verb(verb).is_ok() {
            self.draft_verbs.push(verb.to_string());
        }
        self.error = None;
        cx.notify();
    }

    fn toggle_draft_group(&mut self, verbs: &[&str], cx: &mut Context<Self>) {
        let all_selected = verbs.iter().all(|v| self.has_draft_verb(v));
        if all_selected {
            self.draft_verbs
                .retain(|v| !verbs.iter().any(|g| g.eq_ignore_ascii_case(v)));
        } else {
            for &verb in verbs {
                if !self.has_draft_verb(verb) {
                    self.draft_verbs.push(verb.to_string());
                }
            }
        }
        self.error = None;
        cx.notify();
    }

    fn add_manual_verb(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.verb_input.read(cx).value().trim().to_string();
        if raw.is_empty() {
            return;
        }
        match validate_verb(&raw) {
            Ok(()) => {
                if !self.has_draft_verb(&raw) {
                    self.draft_verbs.push(raw);
                }
                self.error = None;
                self.verb_input
                    .update(cx, |s, cx| s.set_value(String::new(), window, cx));
            }
            Err(VerbValidationError::StartsWithDash) => {
                self.error = Some(t("settings.prefix_profile.error.starts_with_dash"));
            }
            Err(VerbValidationError::Empty | VerbValidationError::InvalidChars) => {
                self.error = Some(t("settings.prefix_profile.error.invalid_verb"));
            }
        }
        cx.notify();
    }

    fn save_custom_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.error = Some(t("settings.prefix_profile.error.name_required"));
            cx.notify();
            return;
        }
        let verbs = sanitize_verbs(&self.draft_verbs);
        if verbs.is_empty() {
            self.error = Some(t("settings.prefix_profile.error.verbs_required"));
            cx.notify();
            return;
        }
        let b = backend(cx);
        let editing_id = self.editing_id.clone();
        let mut saved_id = String::new();
        b.settings.update_app(|app| {
            if let Some(ref existing_id) = editing_id
                && let Some(entry) = app
                    .prefix_profiles
                    .iter_mut()
                    .find(|p| p.id == *existing_id)
            {
                entry.name = name.clone();
                entry.verbs = verbs.clone();
                saved_id = entry.id.clone();
                return;
            }
            let id = make_custom_profile_id(&name, &app.prefix_profiles);
            app.prefix_profiles.push(CustomPrefixProfile {
                id: id.clone(),
                name: name.clone(),
                verbs: verbs.clone(),
            });
            saved_id = id;
        });

        self.select_profile(saved_id, cx);
        window.push_notification(
            Notification::success(t_args("settings.prefix_profile.saved", &[("name", &name)])),
            cx,
        );
    }

    fn confirm_delete_custom(
        &mut self,
        profile: CustomPrefixProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self.target.clone();
        let this = cx.entity().downgrade();
        let id = profile.id.clone();
        let name = profile.name.clone();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let id = id.clone();
            let name_for_ok = name.clone();
            let target = target.clone();
            let this = this.clone();
            alert
                .title(t_args(
                    "settings.prefix_profile.delete_title",
                    &[("name", &name)],
                ))
                .description(t("settings.prefix_profile.delete_description"))
                .show_cancel(true)
                .cancel_text(t("settings.common.cancel"))
                .ok_text(t("settings.prefix_profile.delete"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let b = backend(cx);
                    b.settings.update_app(|app| {
                        app.prefix_profiles.retain(|p| p.id != id);
                        if app.game.prefix_profile == id {
                            app.game.prefix_profile = PROFILE_NONE_ID.to_string();
                        }
                    });
                    if let FormTarget::Game(gid) = &target
                        && b.settings.game(gid).prefix_profile == id
                    {
                        b.settings.set_game_value(gid, "iroriPrefixProfile", None);
                    }
                    let _ = this.update(cx, |view, cx| {
                        if view.editing_id.as_deref() == Some(id.as_str()) {
                            view.editing_id = None;
                            view.custom_open = false;
                            view.draft_verbs.clear();
                        }
                        cx.notify();
                    });
                    window.push_notification(
                        Notification::success(t_args(
                            "settings.prefix_profile.deleted",
                            &[("name", &name_for_ok)],
                        )),
                        cx,
                    );
                    true
                })
        });
    }

    fn render_custom_editor(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (bg, border, muted_fg, danger) = (
            theme.background,
            theme.border,
            theme.muted_foreground,
            theme.danger,
        );
        let mono = theme.mono_font_family.clone();

        // Preset group toggle chips
        let group_chips = h_flex()
            .gap_1p5()
            .flex_wrap()
            .children(PREFIX_VERB_GROUPS.iter().map(|group| {
                let all_on = group.verbs.iter().all(|v| self.has_draft_verb(v));
                let verbs = group.verbs;
                Button::new(ElementId::Name(format!("prefix-group-{}", group.id).into()))
                    .xsmall()
                    .rounded_full()
                    .when(all_on, |b| b.primary().icon(IconName::Check))
                    .when(!all_on, |b| b.outline().icon(IconName::Plus))
                    .label(group_label(group.id))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_draft_group(verbs, cx);
                    }))
            }));

        // Curated individual verbs + any extra user-added verbs
        let mut all_verbs: Vec<String> = PREFIX_VERB_GROUPS
            .iter()
            .flat_map(|g| g.verbs.iter().copied().map(str::to_string))
            .collect();
        for extra in &self.draft_verbs {
            if !all_verbs.iter().any(|v| v.eq_ignore_ascii_case(extra)) {
                all_verbs.push(extra.clone());
            }
        }

        let verb_chips = h_flex()
            .gap_1p5()
            .flex_wrap()
            .children(all_verbs.into_iter().map(|verb| {
                let selected = self.has_draft_verb(&verb);
                let verb_for_click = verb.clone();
                let verb_for_id = verb.clone();
                Button::new(ElementId::Name(format!("prefix-verb-{verb_for_id}").into()))
                    .xsmall()
                    .when(selected, |b| b.primary())
                    .when(!selected, |b| b.outline())
                    .child(div().text_xs().font_family(mono.clone()).child(verb))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_draft_verb(&verb_for_click, cx);
                    }))
            }));

        let save_label = if self.editing_id.is_some() {
            t("settings.prefix_profile.update_profile")
        } else {
            t("settings.prefix_profile.save_profile")
        };

        let delete_btn = self.editing_id.as_ref().and_then(|edit_id| {
            let app = backend(cx).settings.app();
            app.prefix_profiles
                .iter()
                .find(|p| p.id == *edit_id)
                .cloned()
                .map(|profile| {
                    Button::new("prefix-profile-delete-editing")
                        .ghost()
                        .small()
                        .icon(IconName::Trash)
                        .label(t("settings.prefix_profile.delete"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.confirm_delete_custom(profile.clone(), window, cx);
                        }))
                })
        });

        v_flex()
            .id("prefix-profile-custom-editor")
            .debug_selector(|| "prefix-profile-custom-editor".into())
            .w_full()
            .gap_3()
            .p_3()
            .rounded(theme.radius)
            .bg(bg)
            .border_1()
            .border_color(border)
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(muted_fg)
                            .child(t("settings.prefix_profile.presets_heading")),
                    )
                    .child(group_chips),
            )
            .child(div().h_px().w_full().bg(border))
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(muted_fg)
                                    .child(t("settings.prefix_profile.verbs_heading")),
                            )
                            .child(Tag::secondary().xsmall().outline().child(t_args(
                                "settings.prefix_profile.selected_count",
                                &[("count", &self.draft_verbs.len().to_string())],
                            ))),
                    )
                    .child(verb_chips)
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .flex_wrap()
                            .items_center()
                            .child(
                                Input::new(&self.verb_input)
                                    .id("prefix-profile-verb-input")
                                    .aria_label(t("settings.prefix_profile.custom_verb_label"))
                                    .flex_1()
                                    .min_w_40(),
                            )
                            .child(
                                Button::new("prefix-profile-add-verb")
                                    .outline()
                                    .small()
                                    .icon(IconName::Plus)
                                    .label(t("settings.prefix_profile.add_verb"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.add_manual_verb(window, cx);
                                    })),
                            ),
                    ),
            )
            .child(div().h_px().w_full().bg(border))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .child(
                        Input::new(&self.name_input)
                            .id("prefix-profile-name-input")
                            .aria_label(t("settings.prefix_profile.custom_name_label"))
                            .flex_1()
                            .min_w_40(),
                    )
                    .child(
                        Button::new("prefix-profile-save")
                            .primary()
                            .small()
                            .label(save_label)
                            .disabled(self.draft_verbs.is_empty())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_custom_profile(window, cx);
                            })),
                    )
                    .children(delete_btn)
                    .child(
                        Button::new("prefix-profile-cancel")
                            .ghost()
                            .small()
                            .label(t("settings.common.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.custom_open = false;
                                this.editing_id = None;
                                this.error = None;
                                cx.notify();
                            })),
                    ),
            )
            .when_some(self.error.clone(), |col, err| {
                col.child(
                    h_flex()
                        .gap_1()
                        .text_xs()
                        .text_color(danger)
                        .child(Icon::new(IconName::CircleAlert).xsmall())
                        .child(err),
                )
            })
    }
}

impl Render for PrefixProfilePicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            cx.defer_in(window, |this, window, cx| {
                let name_ph = t("settings.prefix_profile.custom_name_placeholder");
                let verb_ph = t("settings.prefix_profile.custom_verb_placeholder");
                this.name_input
                    .update(cx, |s, cx| s.set_placeholder(name_ph, window, cx));
                this.verb_input
                    .update(cx, |s, cx| s.set_placeholder(verb_ph, window, cx));
            });
        }

        let app = backend(cx).settings.app();
        let active_id = self.active_profile_id(cx);
        let resolved = resolve_profile(&active_id, &app.prefix_profiles);
        let active_custom = app
            .prefix_profiles
            .iter()
            .find(|p| p.id == resolved.id)
            .cloned();

        let mut options = Vec::with_capacity(3 + app.prefix_profiles.len());
        options.push(SegmentedOption {
            id: ElementId::Name("prefix-profile-none".into()),
            debug_id: "prefix-profile-none".into(),
            label: t("settings.prefix_profile.none"),
            tooltip: None,
            selected: !self.custom_open && resolved.id == PROFILE_NONE_ID,
            on_click: Box::new(cx.listener(|this, _, _, cx| {
                this.select_profile(PROFILE_NONE_ID.to_string(), cx);
            })),
        });
        options.push(SegmentedOption {
            id: ElementId::Name("prefix-profile-gaming".into()),
            debug_id: "prefix-profile-gaming".into(),
            label: t("settings.prefix_profile.gaming"),
            tooltip: None,
            selected: !self.custom_open && resolved.id == PROFILE_GAMING_ID,
            on_click: Box::new(cx.listener(|this, _, _, cx| {
                this.select_profile(PROFILE_GAMING_ID.to_string(), cx);
            })),
        });
        for custom in &app.prefix_profiles {
            let cid = custom.id.clone();
            let debug_id = format!("prefix-profile-{}", custom.id);
            let label: SharedString = if custom.name.trim().is_empty() {
                custom.id.clone().into()
            } else {
                custom.name.clone().into()
            };
            options.push(SegmentedOption {
                id: ElementId::Name(debug_id.clone().into()),
                debug_id,
                label,
                tooltip: None,
                selected: !self.custom_open && resolved.id == custom.id,
                on_click: Box::new(cx.listener(move |this, _, _, cx| {
                    this.select_profile(cid.clone(), cx);
                })),
            });
        }
        options.push(SegmentedOption {
            id: ElementId::Name("prefix-profile-custom".into()),
            debug_id: "prefix-profile-custom".into(),
            label: t("settings.prefix_profile.custom"),
            tooltip: None,
            selected: self.custom_open,
            on_click: Box::new(cx.listener(|this, _, window, cx| {
                this.open_custom_new(window, cx);
            })),
        });

        let summary_text = if resolved.verbs.is_empty() {
            t("settings.prefix_profile.summary_none")
        } else {
            t_args(
                "settings.prefix_profile.summary_verbs",
                &[
                    ("count", &resolved.verbs.len().to_string()),
                    ("verbs", &resolved.verbs.join(", ")),
                ],
            )
        };

        let custom_actions =
            (!self.custom_open)
                .then_some(active_custom)
                .flatten()
                .map(|profile| {
                    let edit_profile = profile.clone();
                    let delete_profile = profile;
                    h_flex()
                        .gap_1()
                        .flex_shrink_0()
                        .child(
                            Button::new("prefix-profile-edit-active")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Pencil)
                                .label(t("settings.common.edit"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_custom_edit(&edit_profile, window, cx);
                                })),
                        )
                        .child(
                            Button::new("prefix-profile-delete-active")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Trash)
                                .label(t("settings.prefix_profile.delete"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.confirm_delete_custom(delete_profile.clone(), window, cx);
                                })),
                        )
                });

        v_flex()
            .w_full()
            .gap_2()
            .child(h_flex().w_full().child(capsule_choice(options, false, cx)))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(muted(summary_text, cx).text_xs()),
                    )
                    .children(custom_actions),
            )
            .when(self.custom_open, |col| {
                col.child(self.render_custom_editor(cx))
            })
    }
}
