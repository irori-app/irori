//! "How it starts" (a game's Launch section): the command, wrappers and
//! variables the next launch gets, from `Backend::how_it_starts`, which
//! builds them as the launch does without changing anything. Secret values
//! arrive masked. Read again when the game's settings change, and on
//! Refresh; "Copy as command" copies the line, masked values and all.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    ClipboardItem, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    UniformListScrollHandle, Window, div, rems, uniform_list,
};
use irori_core::GameId;
use irori_services::how_it_starts::HowItStarts;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;
use irori_ui::{backend, models};

use crate::widgets::{
    CAPSULE_RADIUS, label_with_tooltip, muted, neutral_pill_tag, semantic_pill_tag,
};

enum Load {
    Loading,
    Ready(HowItStarts),
    Failed(SharedString),
}

pub(crate) struct HowItStartsPanel {
    id: GameId,
    load: Load,
    /// The settings revision the preview was read at.
    revision: u64,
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
            let ours = model.last_changed_game.as_ref() == Some(&this.id);
            if model.game_revision != this.revision && ours {
                this.reload(window, cx);
            }
        });
        let mut this = Self {
            id,
            load: Load::Loading,
            revision: models(cx).settings.read(cx).game_revision,
            cmd_expanded: false,
            vars_expanded: false,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: vec![sub],
        };
        this.reload(window, cx);
        this
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.revision = models(cx).settings.read(cx).game_revision;
        self.load = Load::Loading;
        cx.notify();
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move { b.how_it_starts(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.load = match result {
                    Ok(how) => Load::Ready(how),
                    Err(e) => Load::Failed(format!("{e:#}").into()),
                };
                cx.notify();
            });
        })
        .detach();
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
        let theme = cx.theme();
        let mono = theme.mono_font_family.clone();
        let muted_fg = theme.muted_foreground;
        let primary = theme.primary;
        let danger = theme.danger;
        let border = hairline_color(cx);
        let env_count = match &self.load {
            Load::Ready(how) if !how.handed_over => how.env.len(),
            _ => 0,
        };
        let vars_expanded = self.vars_expanded;
        let vars_btn = (env_count > 0).then(|| {
            Button::new("how-it-starts-vars")
                .outline()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(if vars_expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .label(t_args(
                    "settings.how_it_starts.variables",
                    &[("count", &env_count.to_string())],
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vars_expanded = !this.vars_expanded;
                    cx.notify();
                }))
        });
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
                muted_fg,
            ))
            .child(
                h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap_1p5()
                    .children(vars_btn)
                    .child(
                        Button::new("how-it-starts-refresh")
                            .outline()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::RefreshCw)
                            .tooltip(t("settings.how_it_starts.refresh"))
                            .accessibility_label(t("settings.how_it_starts.refresh"))
                            .loading(loading)
                            .disabled(loading)
                            .on_click(cx.listener(|this, _, window, cx| this.reload(window, cx))),
                    )
                    .child(
                        Button::new("how-it-starts-copy")
                            .outline()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Copy)
                            .label(t("settings.how_it_starts.copy"))
                            .disabled(!matches!(&self.load, Load::Ready(h) if !h.handed_over))
                            .on_click(cx.listener(|this, _, window, cx| this.copy(window, cx))),
                    ),
            );
        let body = match &self.load {
            Load::Loading => muted(t("settings.how_it_starts.loading"), cx)
                .text_xs()
                .into_any_element(),
            Load::Failed(e) => v_flex()
                .gap_1()
                .child(muted(t("settings.how_it_starts.failed"), cx).text_xs())
                .child(div().text_xs().text_color(danger).child(e.clone()))
                .into_any_element(),
            Load::Ready(how) if how.handed_over => {
                muted(t("settings.how_it_starts.handed_over"), cx)
                    .text_xs()
                    .into_any_element()
            }
            Load::Ready(how) => {
                let command = irori_runtime::wrappers::shell_join(&how.command);
                let env = how.env.clone();
                let count = env.len();
                let mut pills: Vec<gpui_kit::AnyElement> = Vec::new();
                if how.sandboxed {
                    pills.push(
                        semantic_pill_tag(
                            if cfg!(windows) {
                                t("settings.how_it_starts.sandboxed_windows")
                            } else {
                                t("settings.how_it_starts.sandboxed")
                            },
                            primary,
                            cx,
                        )
                        .into_any_element(),
                    );
                }
                if how.without_wine {
                    pills.push(
                        neutral_pill_tag(t("settings.how_it_starts.without_wine"), cx)
                            .into_any_element(),
                    );
                }
                if how.rosetta {
                    pills.push(
                        neutral_pill_tag(t("settings.how_it_starts.rosetta"), cx)
                            .into_any_element(),
                    );
                }
                if how.masked > 0 {
                    pills.push(
                        neutral_pill_tag(t("settings.how_it_starts.masked"), cx).into_any_element(),
                    );
                }
                let prefix_note = how.prefix.as_ref().map(|prefix| {
                    t_args(
                        "settings.how_it_starts.prefix",
                        &[("path", &prefix.display().to_string())],
                    )
                });
                let store_note = if how.program_from_store {
                    t("settings.how_it_starts.program_from_store")
                } else {
                    t("settings.how_it_starts.store_note")
                };

                let env_mono = mono.clone();
                let cmd_expanded = self.cmd_expanded;
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_2()
                    .child(
                        div()
                            .id("how-it-starts-cmd")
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
                    .when(count > 0 && vars_expanded, |col| {
                        col.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .pt_2()
                                .border_t_1()
                                .border_color(border)
                                .child(
                                    uniform_list("how-it-starts-env", count, move |range, _, _| {
                                        range
                                            .filter_map(|i| env.get(i).cloned())
                                            .map(|(k, v)| {
                                                div()
                                                    .py_0p5()
                                                    .text_xs()
                                                    .font_family(env_mono.clone())
                                                    .text_color(muted_fg)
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
                                        .text_color(muted_fg)
                                        .child(note),
                                )
                            })
                            .child(muted(store_note, cx).text_xs()),
                    )
                    .into_any_element()
            }
        };
        v_flex()
            .w_full()
            .min_w_0()
            .gap_2p5()
            .child(header)
            .child(body)
    }
}
