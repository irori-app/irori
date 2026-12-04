//! GitHub API token control, save/clear handler, and on-demand `/rate_limit`
//! verification for `Settings -> System -> Advanced`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, px, rems,
};
use irori_core::github_releases::{NEW_TOKEN_URL, TokenQuota};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use serde_json::Value;

use crate::widgets::RowState;

use super::SettingsForm;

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
        self.github_test = GithubTokenTest::Testing;
        cx.notify();

        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.test_github_api_token(typed).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |this, cx| {
                this.github_test = match res {
                    Ok(quota) => GithubTokenTest::Ok(quota),
                    Err(e) => GithubTokenTest::Err(format!("{e:#}").into()),
                };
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
        let has_saved = b.github_token_saved_cached();
        let has_env = b.github_env_token_present();
        let has_typed = !state.read(cx).value().trim().is_empty();
        let testing = matches!(self.github_test, GithubTokenTest::Testing);
        let can_test = !disabled && !testing && (has_typed || has_saved || has_env);

        if let Some(row) = row {
            row.stacked = true;
            row.status = Some(
                if has_saved {
                    Tag::success()
                        .xsmall()
                        .child(t("settings.github.configured"))
                } else if has_env {
                    Tag::info().xsmall().child(t("settings.github.from_env"))
                } else {
                    Tag::secondary()
                        .xsmall()
                        .outline()
                        .child(t("settings.github.not_set"))
                }
                .into_any_element(),
            );
        }

        let input = div()
            .debug_selector(|| "field-githubApiToken".into())
            .flex_1()
            .min_w(rems(15.))
            .max_w(rems(24.))
            .child(
                Input::new(state)
                    .id("field-githubApiToken")
                    .aria_label(label)
                    .disabled(disabled)
                    .mask_toggle()
                    .w_full(),
            );

        let (success, danger) = {
            let theme = cx.theme();
            (theme.success, theme.danger)
        };

        let feedback: Option<AnyElement> = match &self.github_test {
            GithubTokenTest::Idle | GithubTokenTest::Testing => None,
            GithubTokenTest::Ok(quota) => {
                let remaining = format_with_commas(quota.remaining);
                let limit = format_with_commas(quota.limit);
                let text = t_args(
                    "settings.github.test_ok",
                    &[("remaining", &remaining), ("limit", &limit)],
                );
                Some(
                    h_flex()
                        .id("github-token-test-ok")
                        .debug_selector(|| "github-token-test-ok".into())
                        .gap_1p5()
                        .items_center()
                        .text_xs()
                        .text_color(success)
                        .child(Icon::new(IconName::CircleCheck).xsmall())
                        .child(div().min_w_0().child(text))
                        .into_any_element(),
                )
            }
            GithubTokenTest::Err(err) => Some(
                h_flex()
                    .id("github-token-test-err")
                    .debug_selector(|| "github-token-test-err".into())
                    .gap_1p5()
                    .items_center()
                    .text_xs()
                    .text_color(danger)
                    .child(Icon::new(IconName::CircleAlert).xsmall())
                    .child(div().min_w_0().child(err.clone()))
                    .into_any_element(),
            ),
        };

        v_flex()
            .w_full()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(input)
                    .child(
                        Button::new("github-token-test")
                            .debug_selector(|| "github-token-test".into())
                            .outline()
                            .small()
                            .rounded(px(999.))
                            .icon(IconName::Check)
                            .label(t("settings.github.test_token"))
                            .loading(testing)
                            .disabled(!can_test)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.test_github_token(window, cx);
                            })),
                    )
                    .child(
                        Button::new("github-token-generate")
                            .debug_selector(|| "github-token-generate".into())
                            .outline()
                            .small()
                            .rounded(px(999.))
                            .icon(IconName::ExternalLink)
                            .label(t("settings.github.generate_token"))
                            .on_click(|_, _, cx| cx.open_url(NEW_TOKEN_URL)),
                    )
                    .when(has_saved, |r| {
                        r.child(
                            Button::new("github-token-clear")
                                .debug_selector(|| "github-token-clear".into())
                                .ghost()
                                .small()
                                .rounded(px(999.))
                                .label(t("settings.github.clear"))
                                .disabled(disabled)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.write(
                                        "githubApiToken",
                                        Value::String(String::new()),
                                        window,
                                        cx,
                                    );
                                })),
                        )
                    }),
            )
            .children(feedback)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::format_with_commas;

    #[test]
    fn formats_rate_limit_counts_with_commas() {
        assert_eq!(format_with_commas(0), "0");
        assert_eq!(format_with_commas(60), "60");
        assert_eq!(format_with_commas(999), "999");
        assert_eq!(format_with_commas(1000), "1,000");
        assert_eq!(format_with_commas(4998), "4,998");
        assert_eq!(format_with_commas(5000), "5,000");
        assert_eq!(format_with_commas(15_000), "15,000");
    }
}
