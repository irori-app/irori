//! Cloud debrid settings panel (`Settings -> General -> Downloads`):
//! provider segmented capsule (`Off | Real-Debrid | TorBox | AllDebrid`),
//! calm connected account strip with on-demand key replacement, verified
//! AES-256-GCM keyring storage, and remote slot cleanup switch.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div, px, rems,
};
use irori_core::DebridProvider;
use irori_services::DebridAccountInfo;
use irori_services::web_downloads::debrid::api_key_page_url;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, legible};
use irori_ui::{backend, models};

use crate::widgets::{
    CAPSULE_RADIUS, SegmentedOption, capsule_choice, capsule_input_shell, info_tip_icon,
    label_with_tooltip, semantic_pill_tag,
};

#[derive(Debug, Clone, Default)]
enum VerifyFeedback {
    #[default]
    Idle,
    Verifying,
    Ok(SharedString),
    Err(SharedString),
}

pub(crate) struct WebDebridPanel {
    key_input: Entity<InputState>,
    editing_key: bool,
    feedback: VerifyFeedback,
    removing: bool,
    _subscriptions: Vec<Subscription>,
}

impl WebDebridPanel {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.debrid.key_placeholder"))
                .masked(true)
        });
        let settings = models(cx).settings.clone();
        let subscriptions = vec![
            cx.observe(&settings, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &key_input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.verify_typed(window, cx),
                    InputEvent::Change => {
                        if matches!(this.feedback, VerifyFeedback::Err(_)) {
                            this.feedback = VerifyFeedback::Idle;
                        }
                        cx.notify();
                    }
                    _ => {}
                },
            ),
        ];
        Self {
            key_input,
            editing_key: false,
            feedback: VerifyFeedback::Idle,
            removing: false,
            _subscriptions: subscriptions,
        }
    }

    fn current_provider(&self, cx: &Context<Self>) -> DebridProvider {
        models(cx)
            .settings
            .read(cx)
            .app
            .web_downloads
            .debrid_provider
    }

    fn select_provider(
        &mut self,
        provider: DebridProvider,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current_provider(cx) == provider {
            return;
        }
        self.editing_key = false;
        self.feedback = VerifyFeedback::Idle;
        self.key_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        let b = backend(cx);
        b.settings
            .update_app(move |s| s.web_downloads.debrid_provider = provider);
        cx.notify();
    }

    fn verify_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.key_input.read(cx).value().trim().to_string();
        if typed.is_empty() {
            return;
        }
        self.run_verify(Some(typed), window, cx);
    }

    fn verify_saved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_verify(None, window, cx);
    }

    fn run_verify(&mut self, new_key: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.feedback, VerifyFeedback::Verifying) || self.removing {
            return;
        }
        let provider = self.current_provider(cx);
        if !provider.is_active() {
            return;
        }
        let saving = new_key.is_some();
        self.feedback = VerifyFeedback::Verifying;
        cx.notify();

        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            b.verify_and_save_debrid_key(provider, new_key).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(_) => {
                        if saving {
                            this.key_input
                                .update(cx, |s, cx| s.set_value("", window, cx));
                            this.editing_key = false;
                            this.feedback = VerifyFeedback::Ok(t("settings.debrid.verified_saved"));
                        } else {
                            this.feedback = VerifyFeedback::Ok(t("settings.debrid.verified_ok"));
                        }
                    }
                    Err(err) => {
                        this.feedback = VerifyFeedback::Err(format!("{err:#}").into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn remove_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.removing {
            return;
        }
        let provider = self.current_provider(cx);
        if !provider.is_active() {
            return;
        }
        self.removing = true;
        self.feedback = VerifyFeedback::Idle;
        cx.notify();

        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.remove_debrid_key(provider).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.removing = false;
                match result {
                    Ok(()) => {
                        this.editing_key = false;
                        this.key_input
                            .update(cx, |s, cx| s.set_value("", window, cx));
                    }
                    Err(err) => {
                        this.feedback = VerifyFeedback::Err(format!("{err:#}").into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_clean_remote(&self, on: bool, cx: &mut Context<Self>) {
        backend(cx)
            .settings
            .update_app(move |s| s.web_downloads.debrid_clean_remote = on);
    }

    fn account_summary(info: &DebridAccountInfo) -> SharedString {
        if let Some(plan) = info.plan_label.as_deref().filter(|s| !s.is_empty()) {
            if let Some(days) = info.days_remaining {
                return t_args(
                    "settings.debrid.tier_days",
                    &[("tier", plan), ("days", &days.to_string())],
                );
            }
            return SharedString::from(plan.to_string());
        }
        if info.is_premium {
            if let Some(days) = info.days_remaining {
                let tier = t("settings.debrid.tier_premium");
                return t_args(
                    "settings.debrid.tier_days",
                    &[("tier", tier.as_ref()), ("days", &days.to_string())],
                );
            }
            t("settings.debrid.tier_premium")
        } else {
            t("settings.debrid.tier_free")
        }
    }

    fn render_connected_strip(
        &self,
        provider: DebridProvider,
        account: Option<&DebridAccountInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let bg = theme.background;
        let surface = theme.secondary;
        let muted = theme.muted_foreground;
        let success = theme.success;
        let danger = theme.danger;
        let border = irori_ui::surface::hairline_color(cx);
        let radius_lg = theme.radius_lg;
        let success_ink = legible(success, &[bg, surface], ICON_CONTRAST, cx);
        let verifying = matches!(self.feedback, VerifyFeedback::Verifying);

        let tier_text = account.map(Self::account_summary);
        let ok_note = match &self.feedback {
            VerifyFeedback::Ok(msg) => Some(msg.clone()),
            _ => None,
        };
        let err_note = match &self.feedback {
            VerifyFeedback::Err(msg) => Some(msg.clone()),
            _ => None,
        };

        v_flex()
            .w_full()
            .gap_2()
            .child(
                h_flex()
                    .id("debrid-connected-strip")
                    .debug_selector(|| "debrid-connected-strip".into())
                    .w_full()
                    .px_3p5()
                    .py_2p5()
                    .gap_3()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .rounded(radius_lg)
                    .bg(surface)
                    .border_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w(rems(12.))
                            .items_center()
                            .gap_2p5()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .w(px(28.))
                                    .h(px(28.))
                                    .rounded_full()
                                    .bg(success.opacity(0.15))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        Icon::new(IconName::CloudDownload)
                                            .xsmall()
                                            .text_color(success_ink),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .flex_wrap()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .child(provider.display_name()),
                                            )
                                            .when_some(tier_text, |row, tier| {
                                                row.child(
                                                    div().text_xs().text_color(muted).child(tier),
                                                )
                                            }),
                                    )
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .flex_wrap()
                                            .text_xs()
                                            .text_color(muted)
                                            .child(
                                                Icon::new(IconName::ShieldCheck)
                                                    .xsmall()
                                                    .text_color(success_ink),
                                            )
                                            .child(t("settings.debrid.sealed_keyring"))
                                            .when_some(ok_note, |row, note| {
                                                row.child(
                                                    div()
                                                        .text_color(success_ink)
                                                        .child(format!("· {note}")),
                                                )
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("debrid-verify-saved")
                                    .debug_selector(|| "debrid-verify-saved".into())
                                    .outline()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Check)
                                    .label(t("settings.debrid.verify"))
                                    .loading(verifying)
                                    .disabled(verifying || self.removing)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.verify_saved(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("debrid-replace-key")
                                    .debug_selector(|| "debrid-replace-key".into())
                                    .ghost()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .label(t("settings.debrid.replace"))
                                    .disabled(verifying || self.removing)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.editing_key = true;
                                        this.feedback = VerifyFeedback::Idle;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("debrid-remove-key")
                                    .debug_selector(|| "debrid-remove-key".into())
                                    .ghost()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .label(t("settings.debrid.remove"))
                                    .loading(self.removing)
                                    .disabled(verifying || self.removing)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.remove_key(window, cx);
                                    })),
                            ),
                    ),
            )
            .when_some(err_note, |col, msg| {
                col.child(
                    h_flex()
                        .id("debrid-verify-err")
                        .gap_1p5()
                        .items_center()
                        .text_xs()
                        .text_color(danger)
                        .child(Icon::new(IconName::CircleAlert).xsmall())
                        .child(div().min_w_0().child(msg)),
                )
            })
            .into_any_element()
    }

    fn render_key_editor(
        &self,
        provider: DebridProvider,
        has_saved: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let surface = theme.secondary;
        let border = irori_ui::surface::hairline_color(cx);
        let radius_lg = theme.radius_lg;
        let danger = theme.danger;
        let muted = theme.muted_foreground;
        let has_typed = !self.key_input.read(cx).value().trim().is_empty();
        let verifying = matches!(self.feedback, VerifyFeedback::Verifying);
        let key_url = api_key_page_url(provider);
        let err_note = match &self.feedback {
            VerifyFeedback::Err(msg) => Some(msg.clone()),
            _ => None,
        };

        v_flex()
            .id("debrid-key-editor")
            .debug_selector(|| "debrid-key-editor".into())
            .w_full()
            .p_3()
            .gap_2p5()
            .rounded(radius_lg)
            .bg(surface)
            .border_1()
            .border_color(border)
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        capsule_input_shell(cx)
                            .debug_selector(|| "field-debridApiKey".into())
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .flex_1()
                            .min_w(rems(14.))
                            .child(
                                Icon::new(IconName::Key)
                                    .xsmall()
                                    .flex_shrink_0()
                                    .text_color(muted),
                            )
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&self.key_input)
                                        .id("field-debridApiKey")
                                        .appearance(false)
                                        .aria_label(t("settings.field.panel_web_debrid.label"))
                                        .mask_toggle()
                                        .w_full(),
                                ),
                            ),
                    )
                    .child(
                        Button::new("debrid-verify-save")
                            .debug_selector(|| "debrid-verify-save".into())
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Check)
                            .label(t("settings.debrid.verify_and_save"))
                            .when(has_typed, |b| b.primary())
                            .when(!has_typed, |b| b.outline())
                            .loading(verifying)
                            .disabled(!has_typed || verifying)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.verify_typed(window, cx);
                            })),
                    )
                    .when_some(key_url, |row, url| {
                        row.child(
                            Button::new("debrid-get-key")
                                .debug_selector(|| "debrid-get-key".into())
                                .ghost()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::ExternalLink)
                                .label(t("settings.debrid.get_key"))
                                .on_click(move |_, _, cx| cx.open_url(url)),
                        )
                    })
                    .when(has_saved, |row| {
                        row.child(
                            Button::new("debrid-cancel-replace")
                                .ghost()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .label(t("settings.debrid.cancel"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.editing_key = false;
                                    this.feedback = VerifyFeedback::Idle;
                                    this.key_input
                                        .update(cx, |s, cx| s.set_value("", window, cx));
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when_some(err_note, |col, msg| {
                col.child(
                    h_flex()
                        .id("debrid-verify-err")
                        .debug_selector(|| "debrid-verify-err".into())
                        .gap_1p5()
                        .items_center()
                        .text_xs()
                        .text_color(danger)
                        .child(Icon::new(IconName::CircleAlert).xsmall())
                        .child(div().min_w_0().child(msg)),
                )
            })
            .into_any_element()
    }
}

impl Render for WebDebridPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let prefs = models(cx).settings.read(cx).app.web_downloads.clone();
        let provider = prefs.debrid_provider;
        let b = backend(cx);
        let has_saved = provider.is_active() && b.debrid_key_saved_cached(provider);
        let account = provider
            .is_active()
            .then(|| b.debrid_account_cached(provider))
            .flatten();

        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let success = theme.success;
        let warning = theme.warning;

        let status_pill: Option<AnyElement> = if !provider.is_active() {
            None
        } else if has_saved {
            Some(semantic_pill_tag(t("settings.debrid.connected"), success, cx).into_any_element())
        } else {
            Some(
                semantic_pill_tag(t("settings.debrid.key_required"), warning, cx)
                    .into_any_element(),
            )
        };

        let options: Vec<SegmentedOption> = DebridProvider::ALL
            .into_iter()
            .map(|opt_provider| {
                let saved_here =
                    opt_provider.is_active() && b.debrid_key_saved_cached(opt_provider);
                let label: SharedString = match opt_provider {
                    DebridProvider::Off => t("settings.debrid.off"),
                    other if saved_here => format!("● {}", other.display_name()).into(),
                    other => SharedString::new_static(other.display_name()),
                };
                SegmentedOption {
                    id: ElementId::Name(format!("debrid-provider-{}", opt_provider.id()).into()),
                    debug_id: format!("debrid-provider-{}", opt_provider.id()),
                    label,
                    tooltip: None,
                    selected: provider == opt_provider,
                    on_click: Box::new(cx.listener(move |this, _, window, cx| {
                        this.select_provider(opt_provider, window, cx);
                    })),
                }
            })
            .collect();

        let clean_label = t("settings.debrid.clean_remote");
        let clean_tip = t("settings.debrid.clean_remote_tip");

        v_flex()
            .id("panel-web-debrid")
            .debug_selector(|| "panel-web-debrid".into())
            .w_full()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_x_4()
                    .gap_y_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .flex_wrap()
                            .child(label_with_tooltip(
                                t("settings.field.panel_web_debrid.label"),
                                Some((
                                    SharedString::new_static("panel.web-debrid"),
                                    t("settings.field.panel_web_debrid.tip"),
                                )),
                                muted,
                            ))
                            .children(status_pill),
                    )
                    .child(capsule_choice(options, false, cx)),
            )
            .when(provider.is_active(), |col| {
                let body = if has_saved && !self.editing_key {
                    self.render_connected_strip(provider, account.as_ref(), cx)
                } else {
                    self.render_key_editor(provider, has_saved, cx)
                };
                col.child(body).child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            h_flex()
                                .min_w_0()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(clean_label.clone()),
                                )
                                .child(info_tip_icon("debrid-clean-remote", clean_tip, cx)),
                        )
                        .child(
                            Switch::new("debrid-clean-remote-switch")
                                .small()
                                .checked(prefs.debrid_clean_remote)
                                .accessibility_label(clean_label)
                                .on_click(cx.listener(|this, on: &bool, _, cx| {
                                    this.toggle_clean_remote(*on, cx);
                                })),
                        ),
                )
            })
    }
}
