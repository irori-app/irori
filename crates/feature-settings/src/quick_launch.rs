//! The quick launcher's row in General → Tray and window: whether its
//! global shortcut works and with which keys, and, where Irori can't listen
//! for keys itself, the lines that bind `irori --quick-launch` in the user's
//! compositor, or the command to bind in the desktop's keyboard settings.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, IntoElement, ParentElement as _, Render, Styled as _,
    Subscription, Window, div,
};
use irori_services::QuickLaunchShortcut;
use irori_services::replay::bindings::{Binding, Program, QUICK_LAUNCH_FLAG};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::widgets::{CAPSULE_RADIUS, muted, neutral_pill_tag};

pub(crate) struct QuickLaunchPanel {
    state: QuickLaunchShortcut,
    /// The desktop is being asked for the shortcut.
    asking: bool,
    /// The lines were just copied.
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

    /// Ask for the shortcut once the setting is on, and show what the
    /// desktop answered.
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

    /// The lines in a code box, with a button that copies them. Single-line
    /// commands render as a compact horizontal bar with Copy inline.
    fn lines(&self, lines: String, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let multiline = lines.contains('\n');
        let copy_value = lines.clone();
        let copy_button = Button::new("quick-launch-copy")
            .outline()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(if self.copied {
                IconName::Check
            } else {
                IconName::Copy
            })
            .label(if self.copied {
                t("settings.common.copied")
            } else {
                t("settings.replay.copy_lines")
            })
            .on_click(
                cx.listener(move |this, _, window, cx| this.copy(copy_value.clone(), window, cx)),
            );
        let hairline = irori_ui::surface::hairline_color(cx);
        if !multiline {
            return h_flex()
                .w_full()
                .min_w_0()
                .px_3()
                .py_1p5()
                .gap_2()
                .items_center()
                .rounded_full()
                .bg(theme.background)
                .border_1()
                .border_color(hairline)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_family(theme.mono_font_family.clone())
                        .child(lines),
                )
                .child(copy_button)
                .into_any_element();
        }
        let code = div()
            .w_full()
            .min_w_0()
            .p_2p5()
            .rounded(theme.radius)
            .bg(theme.background)
            .border_1()
            .border_color(hairline)
            .text_xs()
            .font_family(theme.mono_font_family.clone())
            .children(
                lines
                    .lines()
                    .map(|line| div().min_w_0().child(line.to_string())),
            );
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
        let muted_fg = cx.theme().muted_foreground;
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
                                    .text_color(muted_fg),
                            )
                            .child(muted(text, cx).text_xs().min_w_0()),
                    )
                    .children(badge.map(|keys| neutral_pill_tag(keys, cx))),
            )
            .children(lines.map(|lines| self.lines(lines, cx)))
    }
}
