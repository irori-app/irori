//! "How it starts" (a game's Launch section): the command, wrappers and
//! variables the next launch gets, from `Backend::how_it_starts`, which
//! builds them as the launch does without changing anything.

use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    UniformListScrollHandle, Window, div, rems, uniform_list,
};
use irori_core::GameId;
use irori_services_prefixes::{PrefixServiceExt as _, how_it_starts::HowItStarts};
use irori_ui::components::{CapsuleBtn, Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::launch_programs::CapsuleBtnExt as _;
use crate::widgets::{label_with_tooltip, muted};

enum Load {
    Loading,
    Ready(HowItStarts),
    Failed(SharedString),
}

pub(crate) struct HowItStartsPanel {
    id: GameId,
    load: Load,
    revision: u64,
    pending: Option<gpui_kit::Task<()>>,
    refresh_focus: gpui_kit::FocusHandle,
    refreshed: bool,
    expanded: bool,
    cmd_expanded: bool,
    vars_expanded: bool,
    scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl HowItStartsPanel {
    pub(crate) fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        let sub = cx.observe_in(&settings, window, |this: &mut Self, model, window, cx| {
            let model = model.read(cx);
            if model.game_revision != this.revision
                && model.last_changed_game.as_ref() == Some(&this.id)
            {
                this.reload(false, window, cx);
            }
        });
        let mut this = Self {
            id,
            load: Load::Loading,
            revision: models(cx).settings.read(cx).game_revision,
            refresh_focus: cx.focus_handle(),
            refreshed: false,
            expanded: false,
            pending: None,
            cmd_expanded: false,
            vars_expanded: false,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: vec![sub],
        };
        this.reload(false, window, cx);
        this
    }

    fn reload(&mut self, manual: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.revision = models(cx).settings.read(cx).game_revision;
        self.refreshed = false;
        self.load = Load::Loading;
        cx.notify();
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move { b.how_it_starts(&id).await });
        // Replacing this task cancels the old waiter. Slower previews cannot
        // overwrite the command after a newer edit.
        self.pending = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Some(panel) = this.upgrade() {
                panel.update(cx, |this, cx| {
                    this.accept_preview(manual, result);
                    cx.notify();
                });
            }
        }));
    }

    fn accept_preview(&mut self, manual: bool, result: anyhow::Result<HowItStarts>) {
        self.refreshed = manual && result.is_ok() && self.expanded;
        self.load = match result {
            Ok(how) => Load::Ready(how),
            Err(e) => Load::Failed(format!("{e:#}").into()),
        };
    }

    fn copy(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Load::Ready(how) = &self.load else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(how.as_command()));
        let note = if how.masked > 0 {
            t("settings.how_it_starts.copied_masked")
        } else {
            t("settings.how_it_starts.copied")
        };
        window.push_notification(Notification::success(note), cx);
    }
}

impl Render for HowItStartsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let loading = matches!(self.load, Load::Loading);
        let c = UiColors::of(cx);
        let vars_btn = self.variables_button(cx);
        let header = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(label_with_tooltip(
                t("settings.field.panel_how_it_starts.label"),
                Some((
                    "how-it-starts-tip".into(),
                    t("settings.field.panel_how_it_starts.help"),
                )),
                c.muted,
            ))
            .child(
                h_flex().items_center().flex_wrap().gap_1p5().child(
                    CapsuleBtn::ghost(
                        "how-toggle",
                        t(if self.expanded {
                            "settings.preview.hide"
                        } else {
                            "settings.preview.show"
                        }),
                    )
                    .xs()
                    .debug("how-toggle")
                    .btn_icon(if self.expanded {
                        IconName::ChevronUp
                    } else {
                        IconName::ChevronDown
                    })
                    .on_press(cx.listener(|this, _, _, cx| {
                        this.expanded = !this.expanded;
                        this.refreshed = false;
                        cx.notify();
                    })),
                ),
            );
        let tip = t("settings.how_it_starts.refresh");
        let actions = h_flex()
            .w_full()
            .flex_wrap()
            .gap_1p5()
            .children(vars_btn)
            .child(
                h_flex()
                    .id("how-it-starts-refresh")
                    .debug_selector(|| "how-it-starts-refresh".into())
                    .role(gpui_kit::Role::Button)
                    .aria_label(tip.clone())
                    .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
                    .track_focus(&self.refresh_focus)
                    .keyboard_focusable(cx)
                    .size(rems(1.5))
                    .rounded_full()
                    .border_1()
                    .border_color(irori_ui::surface::hairline_color(cx))
                    .justify_center()
                    .child(Icon::new(IconName::RefreshCw).xsmall())
                    .when(loading, |d| d.opacity(0.5))
                    .when(!loading, |d| {
                        d.cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.refresh_focus.focus(window, cx);
                                this.reload(true, window, cx);
                            }))
                    }),
            )
            .child(
                CapsuleBtn::outline("how-it-starts-copy", t("settings.how_it_starts.copy"))
                    .xs()
                    .debug("how-it-starts-copy")
                    .btn_icon(IconName::Copy)
                    .off(!matches!(&self.load, Load::Ready(h) if !h.handed_over))
                    .on_press(cx.listener(|this, _, window, cx| this.copy(window, cx))),
            );
        if !self.expanded {
            return v_flex().w_full().min_w_0().child(header);
        }
        v_flex()
            .w_full()
            .min_w_0()
            .gap_2p5()
            .child(header)
            .child(self.body(cx))
            .child(actions)
            .when(self.refreshed, |d| {
                d.child(
                    div()
                        .id("preview-refreshed")
                        .debug_selector(|| "preview-refreshed".into())
                        .text_xs()
                        .text_color(cx.theme().success)
                        .child(t("settings.how_it_starts.refreshed")),
                )
            })
    }
}

impl HowItStartsPanel {
    fn body(&self, cx: &Context<Self>) -> AnyElement {
        let (c, mono) = (UiColors::of(cx), cx.theme().mono_font_family.clone());
        let vars_expanded = self.vars_expanded;
        match &self.load {
            Load::Loading => muted(t("settings.how_it_starts.loading"), cx)
                .text_xs()
                .into_any_element(),
            Load::Failed(e) => v_flex()
                .gap_1()
                .child(muted(t("settings.how_it_starts.failed"), cx).text_xs())
                .child(div().text_xs().text_color(c.danger).child(e.clone()))
                .into_any_element(),
            Load::Ready(how) if how.handed_over => {
                muted(t("settings.how_it_starts.handed_over"), cx)
                    .text_xs()
                    .into_any_element()
            }
            Load::Ready(how) => {
                let command = irori_runtime::wrappers::shell_join(&how.command);
                let (env, count) = (how.env.clone(), how.env.len());
                let mut pills: Vec<AnyElement> = Vec::new();
                if how.sandboxed {
                    let label = if cfg!(windows) {
                        t("settings.how_it_starts.sandboxed_windows")
                    } else {
                        t("settings.how_it_starts.sandboxed")
                    };
                    pills.push(Pill::tonal(label, PillTone::Primary).into_any_element());
                }
                for (on, key) in [
                    (how.without_wine, "settings.how_it_starts.without_wine"),
                    (how.rosetta, "settings.how_it_starts.rosetta"),
                    (how.masked > 0, "settings.how_it_starts.masked"),
                ] {
                    if on {
                        pills.push(Pill::neutral(t(key)).into_any_element());
                    }
                }
                let prefix_note = how.prefix.as_ref().map(|p| {
                    t_args(
                        "settings.how_it_starts.prefix",
                        &[("path", &p.display().to_string())],
                    )
                });
                let store_note = if how.program_from_store {
                    t("settings.how_it_starts.program_from_store")
                } else {
                    t("settings.how_it_starts.store_note")
                };

                let (env_mono, cmd_expanded) = (mono.clone(), self.cmd_expanded);
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_2()
                    .child(
                        div()
                            .id("how-it-starts-cmd")
                            .debug_selector(|| "how-it-starts-cmd".into())
                            .cursor_pointer()
                            .w_full()
                            .min_w_0()
                            .font_family(mono.clone())
                            .text_xs()
                            .when(!cmd_expanded, |d| d.truncate())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.cmd_expanded = !this.cmd_expanded;
                                cx.notify();
                            }))
                            .child(command),
                    )
                    .child(
                        h_flex().child(
                            CapsuleBtn::ghost(
                                "how-it-starts-details",
                                t(if cmd_expanded {
                                    "settings.launch.collapse"
                                } else {
                                    "settings.launch.details"
                                }),
                            )
                            .debug("how-it-starts-details")
                            .xs()
                            .btn_icon(if cmd_expanded {
                                IconName::ChevronUp
                            } else {
                                IconName::ChevronDown
                            })
                            .on_press(cx.listener(|this, _, _, cx| {
                                this.cmd_expanded = !this.cmd_expanded;
                                cx.notify();
                            })),
                        ),
                    )
                    .when(cmd_expanded, |col| {
                        col.child(
                            v_flex()
                                .id("how-it-starts-parts")
                                .debug_selector(|| "how-it-starts-parts".into())
                                .gap_1()
                                .w_full()
                                .min_w_0()
                                .children(how.command.iter().enumerate().map(|(index, word)| {
                                    h_flex()
                                        .items_start()
                                        .gap_2()
                                        .text_xs()
                                        .child(
                                            div()
                                                .text_color(c.muted)
                                                .child((index + 1).to_string()),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .font_family(mono.clone())
                                                .child(word.clone()),
                                        )
                                })),
                        )
                    })
                    .when(count > 0 && vars_expanded, |col| {
                        col.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .pt_2()
                                .border_t_1()
                                .border_color(c.hairline)
                                .child(
                                    uniform_list("how-it-starts-env", count, move |range, _, _| {
                                        range
                                            .filter_map(|i| env.get(i).cloned())
                                            .map(|(k, v)| {
                                                div()
                                                    .py_0p5()
                                                    .text_xs()
                                                    .font_family(env_mono.clone())
                                                    .text_color(c.muted)
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(format!("{k}={v}"))
                                            })
                                            .collect()
                                    })
                                    .track_scroll(&self.scroll)
                                    .h(rems(10.)),
                                ),
                        )
                    })
                    .when(!pills.is_empty(), |col| {
                        col.child(h_flex().flex_wrap().gap_1p5().children(pills))
                    })
                    .child(
                        v_flex()
                            .gap_0p5()
                            .when_some(prefix_note, |v, note| {
                                v.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .font_family(mono.clone())
                                        .text_xs()
                                        .text_color(c.muted)
                                        .child(note),
                                )
                            })
                            .child(muted(store_note, cx).text_xs()),
                    )
                    .into_any_element()
            }
        }
    }

    fn variables_button(&self, cx: &Context<Self>) -> Option<CapsuleBtn> {
        let env_count = match &self.load {
            Load::Ready(how) if !how.handed_over => how.env.len(),
            _ => 0,
        };
        let vars_expanded = self.vars_expanded;
        let vars_icon = if vars_expanded {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        (env_count > 0).then(|| {
            CapsuleBtn::outline(
                "how-it-starts-vars",
                t_args(
                    "settings.how_it_starts.variables",
                    &[("count", &env_count.to_string())],
                ),
            )
            .xs()
            .btn_icon(vars_icon)
            .debug("how-it-starts-vars")
            .on_press(cx.listener(|this, _, _, cx| {
                this.vars_expanded = !this.vars_expanded;
                cx.notify();
            }))
        })
    }
}

#[cfg(test)]
mod tests;
