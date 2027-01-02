//! Cloud debrid settings panel (`Settings -> General -> Downloads`):
//! provider segmented capsule (`Off | Real-Debrid | TorBox | AllDebrid`),
//! calm connected account strip with on-demand key replacement, verified
//! AES-256-GCM keyring storage, and remote slot cleanup switch.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div, rems,
};
use irori_services::DebridAccountInfo;
use irori_services::web_downloads::debrid::api_key_page_url;
use irori_settings_schema::DebridProvider;
use irori_ui::components::{CapsuleBtn, HeroStatusCard, Pill, PillTone, SettingRow};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::launch_programs::CapsuleBtnExt as _;
use crate::widgets::{SegmentedOption, capsule_choice, capsule_input_shell, label_with_tooltip};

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

fn error_row(msg: SharedString, danger: gpui_kit::Hsla) -> AnyElement {
    h_flex()
        .id("debrid-verify-err")
        .debug_selector(|| "debrid-verify-err".into())
        .gap_1p5()
        .items_center()
        .text_xs()
        .text_color(danger)
        .child(Icon::new(IconName::CircleAlert).xsmall())
        .child(div().min_w_0().child(msg))
        .into_any_element()
}

impl WebDebridPanel {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.debrid.key_placeholder"))
                .masked(true)
        });
        let settings = models(cx).settings.clone();
        Self {
            _subscriptions: vec![
                cx.observe(&settings, |_, _, cx| cx.notify()),
                cx.subscribe_in(
                    &key_input,
                    window,
                    |this, _, ev: &InputEvent, w, cx| match ev {
                        InputEvent::PressEnter { .. } => this.verify_typed(w, cx),
                        InputEvent::Change => {
                            if matches!(this.feedback, VerifyFeedback::Err(_)) {
                                this.feedback = VerifyFeedback::Idle;
                            }
                            cx.notify();
                        }
                        _ => {}
                    },
                ),
            ],
            key_input,
            editing_key: false,
            feedback: VerifyFeedback::Idle,
            removing: false,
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

    fn clear_key_editor(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.editing_key = false;
        self.feedback = VerifyFeedback::Idle;
        self.key_input.update(cx, |s, cx| s.set_value("", w, cx));
    }

    fn select_provider(&mut self, p: DebridProvider, w: &mut Window, cx: &mut Context<Self>) {
        if self.current_provider(cx) == p {
            return;
        }
        self.clear_key_editor(w, cx);
        backend(cx)
            .settings
            .update_app(move |s| s.web_downloads.debrid_provider = p);
        cx.notify();
    }

    fn verify_typed(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let typed = self.key_input.read(cx).value().trim().to_string();
        if !typed.is_empty() {
            self.run_verify(Some(typed), w, cx);
        }
    }

    fn run_verify(&mut self, new_key: Option<String>, w: &mut Window, cx: &mut Context<Self>) {
        let provider = self.current_provider(cx);
        if matches!(self.feedback, VerifyFeedback::Verifying)
            || self.removing
            || !provider.is_active()
        {
            return;
        }
        let (saving, b) = (new_key.is_some(), backend(cx));
        self.feedback = VerifyFeedback::Verifying;
        cx.notify();
        let task = irori_ui::run(cx, async move {
            b.web.verify_and_save_debrid_key(provider, new_key).await
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                match result {
                    Ok(_) if saving => {
                        this.clear_key_editor(w, cx);
                        this.feedback = VerifyFeedback::Ok(t("settings.debrid.verified_saved"));
                    }
                    Ok(_) => this.feedback = VerifyFeedback::Ok(t("settings.debrid.verified_ok")),
                    Err(err) => this.feedback = VerifyFeedback::Err(format!("{err:#}").into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn remove_key(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let provider = self.current_provider(cx);
        if self.removing || !provider.is_active() {
            return;
        }
        self.removing = true;
        self.feedback = VerifyFeedback::Idle;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.web.remove_debrid_key(provider).await });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.removing = false;
                match result {
                    Ok(()) => this.clear_key_editor(w, cx),
                    Err(err) => this.feedback = VerifyFeedback::Err(format!("{err:#}").into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn account_summary(info: &DebridAccountInfo) -> SharedString {
        let tier = match info.plan_label.as_deref().filter(|s| !s.is_empty()) {
            Some(plan) => SharedString::from(plan.to_string()),
            None if info.is_premium => t("settings.debrid.tier_premium"),
            None => return t("settings.debrid.tier_free"),
        };
        match info.days_remaining {
            Some(days) => t_args(
                "settings.debrid.tier_days",
                &[("tier", tier.as_ref()), ("days", &days.to_string())],
            ),
            None => tier,
        }
    }

    fn err_note(&self) -> Option<SharedString> {
        match &self.feedback {
            VerifyFeedback::Err(msg) => Some(msg.clone()),
            _ => None,
        }
    }

    fn render_connected_strip(
        &self,
        provider: DebridProvider,
        account: Option<&DebridAccountInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (c, verifying) = (
            UiColors::of(cx),
            matches!(self.feedback, VerifyFeedback::Verifying),
        );
        let busy = verifying || self.removing;
        let sealed = t("settings.debrid.sealed_keyring");
        let subtitle: SharedString = match &self.feedback {
            VerifyFeedback::Ok(note) => format!("{sealed} · {note}").into(),
            _ => sealed,
        };
        let card = HeroStatusCard {
            debug_id: Some(SharedString::new_static("debrid-connected-strip")),
            tone: PillTone::Success,
            badge: account.map(|a| Pill::neutral(Self::account_summary(a)).into_any_element()),
            subtitle: Some(subtitle),
            actions: vec![
                CapsuleBtn::outline("debrid-verify-saved", t("settings.debrid.verify"))
                    .debug("debrid-verify-saved")
                    .btn_icon(IconName::Check)
                    .busy(verifying)
                    .off(busy)
                    .on_press(cx.listener(|this, _, w, cx| this.run_verify(None, w, cx)))
                    .into_any_element(),
                CapsuleBtn::ghost("debrid-replace-key", t("settings.debrid.replace"))
                    .debug("debrid-replace-key")
                    .off(busy)
                    .on_press(cx.listener(|this, _, _, cx| {
                        this.editing_key = true;
                        this.feedback = VerifyFeedback::Idle;
                        cx.notify();
                    }))
                    .into_any_element(),
                CapsuleBtn::ghost("debrid-remove-key", t("settings.debrid.remove"))
                    .debug("debrid-remove-key")
                    .busy(self.removing)
                    .off(busy)
                    .on_press(cx.listener(move |_, _, w, cx| {
                        let view = cx.entity().downgrade();
                        crate::general_widgets::confirm_forget(
                            "debrid-key",
                            provider.display_name(),
                            t("settings.debrid.remove"),
                            move |w, cx| {
                                if let Some(view) = view.upgrade() {
                                    view.update(cx, |this, cx| {
                                        if this.current_provider(cx) == provider {
                                            this.remove_key(w, cx);
                                        }
                                    });
                                }
                            },
                            w,
                            cx,
                        );
                    }))
                    .into_any_element(),
            ],
            ..HeroStatusCard::new(
                IconName::CloudDownload,
                SharedString::new_static(provider.display_name()),
            )
        };
        v_flex()
            .w_full()
            .gap_2()
            .child(card)
            .when_some(self.err_note(), |col, msg| {
                col.child(error_row(msg, c.danger))
            })
            .into_any_element()
    }

    fn render_key_editor(
        &self,
        provider: DebridProvider,
        has_saved: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let has_typed = !self.key_input.read(cx).value().trim().is_empty();
        let verifying = matches!(self.feedback, VerifyFeedback::Verifying);
        let save_btn = if has_typed {
            CapsuleBtn::primary("debrid-verify-save", t("settings.debrid.verify_and_save"))
        } else {
            CapsuleBtn::outline("debrid-verify-save", t("settings.debrid.verify_and_save"))
        }
        .debug("debrid-verify-save")
        .btn_icon(IconName::Check)
        .busy(verifying)
        .off(!has_typed)
        .on_press(cx.listener(|this, _, w, cx| this.verify_typed(w, cx)));
        surface_box(cx)
            .id("debrid-key-editor")
            .debug_selector(|| "debrid-key-editor".into())
            .flex()
            .flex_col()
            .w_full()
            .p_3()
            .gap_2p5()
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
                                    .text_color(c.muted),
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
                    .child(save_btn)
                    .when_some(api_key_page_url(provider), |row, url| {
                        row.child(
                            CapsuleBtn::ghost("debrid-get-key", t("settings.debrid.get_key"))
                                .debug("debrid-get-key")
                                .btn_icon(IconName::ExternalLink)
                                .on_press(move |_, _, cx| cx.open_url(url)),
                        )
                    })
                    .when(has_saved, |row| {
                        row.child(
                            CapsuleBtn::ghost("debrid-cancel-replace", t("settings.debrid.cancel"))
                                .debug("debrid-cancel-replace")
                                .on_press(cx.listener(|this, _, w, cx| {
                                    this.clear_key_editor(w, cx);
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when_some(self.err_note(), |col, msg| {
                col.child(error_row(msg, c.danger))
            })
            .into_any_element()
    }
}

impl Render for WebDebridPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let prefs = models(cx).settings.read(cx).app.web_downloads.clone();
        let (provider, b, c) = (prefs.debrid_provider, backend(cx), UiColors::of(cx));
        let has_saved = provider.is_active() && b.web.debrid_key_saved_cached(provider);
        let account = provider
            .is_active()
            .then(|| b.web.debrid_account_cached(provider))
            .flatten();

        let status_pill = provider.is_active().then(|| {
            if has_saved {
                Pill::tonal(t("settings.debrid.connected"), PillTone::Success)
            } else {
                Pill::tonal(t("settings.debrid.key_required"), PillTone::Warning)
            }
        });

        let options = DebridProvider::ALL.into_iter().map(|opt| {
            let saved_here = opt.is_active() && b.web.debrid_key_saved_cached(opt);
            let label = match opt {
                DebridProvider::Off => t("settings.debrid.off"),
                other if saved_here => format!("● {}", other.display_name()).into(),
                other => SharedString::new_static(other.display_name()),
            };
            let id = format!("debrid-provider-{}", opt.id());
            SegmentedOption {
                id: ElementId::Name(id.clone().into()),
                debug_id: id,
                label,
                tooltip: None,
                selected: provider == opt,
                on_click: Box::new(
                    cx.listener(move |this, _, w, cx| this.select_provider(opt, w, cx)),
                ),
            }
        });

        let clean_label = t("settings.debrid.clean_remote");
        let clean_switch = Switch::new("debrid-clean-remote-switch")
            .small()
            .checked(prefs.debrid_clean_remote)
            .accessibility_label(clean_label.clone())
            .on_click(cx.listener(|_, on: &bool, _, cx| {
                let on = *on;
                backend(cx)
                    .settings
                    .update_app(move |s| s.web_downloads.debrid_clean_remote = on);
            }))
            .into_any_element();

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
                                c.muted,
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
                col.child(body)
                    .child(SettingRow::new(clean_label, clean_switch).tooltip(
                        "debrid-clean-remote".into(),
                        t("settings.debrid.clean_remote_tip"),
                    ))
            })
    }
}
