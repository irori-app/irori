//! GitHub API token control, save/clear handler, and on-demand `/rate_limit`
//! verification for `Settings -> System -> Advanced`.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Icon, Sizable as _, Size, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_core_io::github_releases::{NEW_TOKEN_URL, TokenQuota};
use irori_ui::backend;
use irori_ui::components::CapsuleBtnVariant;
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use serde_json::Value;

use crate::widgets::{RowState, capsule_input_shell, neutral_pill_tag, semantic_pill_tag};

use super::SettingsForm;
use super::render::capsule_btn;

/// Live result of clicking "Test token" on the GitHub API token row.
#[derive(Debug, Clone, Default)]
pub(super) enum GithubTokenTest {
    #[default]
    Idle,
    Testing,
    Ok(TokenQuota),
    Err(SharedString),
}

/// Format an integer with ASCII thousands commas (e.g. `4998` -> `"4,998"`).
pub(crate) fn format_with_commas(value: u32) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (digits.len() - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

impl SettingsForm {
    pub(super) fn save_github_token(
        &mut self,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let token = value
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        self.github_test = GithubTokenTest::Idle;
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.set_github_api_token(token).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Err(e) = res {
                    window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("settings.error.save_setting")),
                        cx,
                    );
                }
                this.reload(window, cx);
            });
        })
        .detach();
    }

    fn test_github_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.github_test, GithubTokenTest::Testing) {
            return;
        }
        let typed = self
            .texts
            .get("githubApiToken")
            .map(|input| input.read(cx).value().trim().to_string())
            .filter(|s| !s.is_empty());
        let saving_typed = typed.is_some();
        self.github_test = GithubTokenTest::Testing;
        cx.notify();

        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let quota = b.test_github_api_token(typed.clone()).await?;
            if let Some(token) = typed {
                b.set_github_api_token(Some(token)).await?;
            }
            Ok(quota)
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match res {
                    Ok(quota) => {
                        if saving_typed {
                            if let Some(input) = this.texts.get("githubApiToken").cloned() {
                                input.update(cx, |s, cx| s.set_value("", window, cx));
                            }
                            this.reload(window, cx);
                        }
                        this.github_test = GithubTokenTest::Ok(quota);
                    }
                    Err(e) => this.github_test = GithubTokenTest::Err(format!("{e:#}").into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_github_token_control(
        &self,
        state: &Entity<InputState>,
        row: Option<&mut RowState>,
        label: SharedString,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let b = backend(cx);
        let (has_saved, has_env) = (b.github_token_saved_cached(), b.github_env_token_present());
        let has_typed = !state.read(cx).value().trim().is_empty();
        let testing = matches!(self.github_test, GithubTokenTest::Testing);
        let c = UiColors::of(cx);

        if let Some(row) = row {
            row.stacked = true;
            row.status = Some(
                if has_saved {
                    semantic_pill_tag(t("settings.github.configured"), c.success, cx)
                } else if has_env {
                    semantic_pill_tag(t("settings.github.from_env"), c.info, cx)
                } else {
                    neutral_pill_tag(t("settings.github.not_set"), cx)
                }
                .into_any_element(),
            );
        }

        let feedback = match &self.github_test {
            GithubTokenTest::Idle | GithubTokenTest::Testing => None,
            GithubTokenTest::Ok(q) => Some((
                "github-token-test-ok",
                c.success,
                IconName::CircleCheck,
                t_args(
                    "settings.github.test_ok",
                    &[
                        ("remaining", &format_with_commas(q.remaining)),
                        ("limit", &format_with_commas(q.limit)),
                    ],
                ),
            )),
            GithubTokenTest::Err(err) => Some((
                "github-token-test-err",
                c.danger,
                IconName::CircleAlert,
                err.clone(),
            )),
        }
        .map(|(sel, color, icon, msg)| {
            h_flex()
                .id(sel)
                .debug_selector(move || sel.into())
                .gap_1p5()
                .items_center()
                .text_xs()
                .text_color(color)
                .child(Icon::new(icon).xsmall())
                .child(div().min_w_0().child(msg))
                .into_any_element()
        });

        let mut test_btn = capsule_btn(
            "github-token-test",
            if has_typed {
                CapsuleBtnVariant::Primary
            } else {
                CapsuleBtnVariant::Outline
            },
            Size::Small,
            Some(IconName::Check),
            Some(t(if has_typed {
                "settings.github.test_and_save"
            } else {
                "settings.github.test_token"
            })),
            Box::new(cx.listener(|this, _, window, cx| this.test_github_token(window, cx))),
        );
        test_btn.debug_id = Some(SharedString::new_static("github-token-test"));
        test_btn.loading = testing;
        test_btn.disabled = disabled || testing || !(has_typed || has_saved || has_env);

        let mut gen_btn = capsule_btn(
            "github-token-generate",
            CapsuleBtnVariant::Ghost,
            Size::Small,
            Some(IconName::ExternalLink),
            Some(t("settings.github.generate_token")),
            Box::new(|_, _, cx| cx.open_url(NEW_TOKEN_URL)),
        );
        gen_btn.debug_id = Some(SharedString::new_static("github-token-generate"));

        let clear_btn = has_saved.then(|| {
            let mut b = capsule_btn(
                "github-token-clear",
                CapsuleBtnVariant::Ghost,
                Size::Small,
                None,
                Some(t("settings.github.clear")),
                Box::new(cx.listener(|_, _, window, cx| {
                    let view = cx.entity().downgrade();
                    crate::general_widgets::confirm_forget(
                        "github-token",
                        "GitHub",
                        t("settings.github.clear"),
                        move |w, cx| {
                            if let Some(view) = view.upgrade() {
                                view.update(cx, |this, cx| {
                                    this.write(
                                        "githubApiToken",
                                        Value::String(String::new()),
                                        w,
                                        cx,
                                    )
                                });
                            }
                        },
                        window,
                        cx,
                    );
                })),
            );
            b.debug_id = Some(SharedString::new_static("github-token-clear"));
            b.disabled = disabled;
            b
        });

        v_flex()
            .w_full()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        capsule_input_shell(cx)
                            .debug_selector(|| "field-githubApiToken".into())
                            .flex_1()
                            .min_w(rems(15.))
                            .max_w(rems(24.))
                            .child(
                                Input::new(state)
                                    .id("field-githubApiToken")
                                    .appearance(false)
                                    .aria_label(label)
                                    .disabled(disabled)
                                    .mask_toggle()
                                    .w_full(),
                            ),
                    )
                    .child(test_btn)
                    .child(gen_btn)
                    .children(clear_btn),
            )
            .children(feedback)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
