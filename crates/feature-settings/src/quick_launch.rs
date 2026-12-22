//! The quick launcher's row in General → Tray and window: whether its
//! global shortcut works and with which keys, and compositor binding commands
//! where Irori cannot grab keys itself.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, IntoElement, ParentElement as _, Render, Styled as _,
    Subscription, Window, div,
};
use irori_services_media_tuning::replay::bindings::{Binding, Program, QUICK_LAUNCH_FLAG};
use irori_services_media_tuning::{MediaTuningServiceExt as _, QuickLaunchShortcut};
use irori_ui::components::{CapsuleBtn, Pill};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::launch_programs::CapsuleBtnExt as _;
use crate::widgets::muted;

pub(crate) struct QuickLaunchPanel {
    state: QuickLaunchShortcut,
    asking: bool,
    copied: bool,
    _subscriptions: Vec<Subscription>,
}

impl QuickLaunchPanel {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        let mut this = Self {
            state: backend(cx).quick_launch_shortcut(),
            asking: false,
            copied: false,
            _subscriptions: vec![cx.observe(&settings, |this, _, cx| this.follow(cx))],
        };
        this.follow(cx);
        this
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let wanted = models(cx).settings.read(cx).app.ui.quick_launch_shortcut;
        self.state = backend(cx).quick_launch_shortcut();
        let asked = self.state != QuickLaunchShortcut::Off;
        if !wanted || asked || self.asking || !cfg!(target_os = "linux") {
            cx.notify();
            return;
        }
        self.asking = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            b.listen_for_clip_shortcut().await;
            b.quick_launch_shortcut()
        });
        cx.spawn(async move |this, cx| {
            let state = task.await.unwrap_or(QuickLaunchShortcut::Unavailable);
            let _ = this.update(cx, |this, cx| {
                this.state = state;
                this.asking = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn copy(&mut self, lines: String, window: &mut Window, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(lines));
        self.copied = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(2))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.copied = false;
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(test)]
    pub(crate) fn set_state(&mut self, state: QuickLaunchShortcut, cx: &mut Context<Self>) {
        self.state = state;
        cx.notify();
    }

    fn lines(&self, lines: String, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let (radius, mono) = (cx.theme().radius, cx.theme().mono_font_family.clone());
        let copy_value = lines.clone();
        let (copy_icon, copy_key) = if self.copied {
            (IconName::Check, "settings.common.copied")
        } else {
            (IconName::Copy, "settings.replay.copy_lines")
        };
        let copy_button = CapsuleBtn::outline("quick-launch-copy", t(copy_key))
            .xs()
            .btn_icon(copy_icon)
            .on_press(
                cx.listener(move |this, _, window, cx| this.copy(copy_value.clone(), window, cx)),
            );
        if !lines.contains('\n') {
            return h_flex()
                .w_full()
                .min_w_0()
                .px_3()
                .py_1p5()
                .gap_2()
                .items_center()
                .rounded_full()
                .bg(c.bg)
                .border_1()
                .border_color(c.hairline)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_family(mono)
                        .child(lines),
                )
                .child(copy_button)
                .into_any_element();
        }
        let code = div()
            .w_full()
            .min_w_0()
            .p_2p5()
            .rounded(radius)
            .bg(c.bg)
            .border_1()
            .border_color(c.hairline)
            .text_xs()
            .font_family(mono)
            .children(lines.lines().map(|l| div().min_w_0().child(l.to_string())));
        v_flex()
            .gap_1()
            .items_start()
            .child(code)
            .child(copy_button)
            .into_any_element()
    }
}

impl Render for QuickLaunchPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let command = Program::current().shell(QUICK_LAUNCH_FLAG);
        let wanted = models(cx).settings.read(cx).app.ui.quick_launch_shortcut;
        let (text, badge, lines) = match self.state.clone() {
            _ if self.asking => (t("settings.quick_launch.asking"), None, None),
            QuickLaunchShortcut::Keys(Some(keys)) if !keys.is_empty() => (
                t_args("settings.quick_launch.keys", &[("keys", &keys)]),
                Some(keys),
                None,
            ),
            QuickLaunchShortcut::Keys(Some(_)) => (t("settings.quick_launch.ready"), None, None),
            QuickLaunchShortcut::Keys(None) => (t("settings.quick_launch.unassigned"), None, None),
            QuickLaunchShortcut::Commands(Binding {
                compositor: Some(c),
                lines,
            }) => (
                t_args(
                    "settings.quick_launch.commands_file",
                    &[("desktop", c.name()), ("file", c.config_file())],
                ),
                None,
                Some(lines),
            ),
            QuickLaunchShortcut::Commands(Binding { lines, .. }) => {
                (t("settings.quick_launch.command"), None, Some(lines))
            }
            QuickLaunchShortcut::Unavailable | QuickLaunchShortcut::Off if wanted => {
                (t("settings.quick_launch.command"), None, Some(command))
            }
            QuickLaunchShortcut::Unavailable | QuickLaunchShortcut::Off => {
                (t("settings.quick_launch.off"), None, Some(command))
            }
        };
        let c = UiColors::of(cx);
        v_flex()
            .w_full()
            .min_w_0()
            .gap_1p5()
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Icon::new(IconName::Keyboard)
                                    .xsmall()
                                    .flex_shrink_0()
                                    .text_color(c.muted),
                            )
                            .child(muted(text, cx).text_xs().min_w_0()),
                    )
                    .children(badge.map(|keys| Pill::neutral(keys.into()))),
            )
            .children(lines.map(|lines| self.lines(lines, cx)))
    }
}
