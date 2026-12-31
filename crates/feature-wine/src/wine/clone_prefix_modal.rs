//! Modal for cloning an existing Wine/Proton prefix into a new named prefix.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div,
};
use irori_core::cmd_spec::CancellationToken;
use irori_services_prefixes::PrefixServiceExt as _;
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend, models, navigate};

use crate::common::{notify_error, notify_success};

/// Open the "Clone prefix..." modal for `src_path`.
pub fn open_clone_prefix_modal(
    src_path: PathBuf,
    src_name: String,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| ClonePrefixModal::new(src_path, src_name, window, cx));
    irori_ui::components::open_dialog(window, cx, move |dialog, _, _| {
        dialog
            .title(t("manage.wine.prefixes.clone.title"))
            .width(gpui_kit::px(480.))
            .child(view.clone())
    });
}

struct ClonePrefixModal {
    focus: FocusHandle,
    src_path: PathBuf,
    name_input: Entity<InputState>,
    dest_input: Entity<InputState>,
    dest_edited: bool,
    cloning: Option<CancellationToken>,
    error: Option<SharedString>,
    _subs: Vec<Subscription>,
}

impl Focusable for ClonePrefixModal {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ClonePrefixModal {
    fn new(
        src_path: PathBuf,
        src_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let default_name = t_args(
            "manage.wine.prefixes.clone.default_name",
            &[("name", &src_name)],
        )
        .to_string();
        let root = irori_runtime::prefixes_root(&models(cx).settings.read(cx).app);
        let default_dest = root.join(irori_core::paths::sanitize(&default_name));
        let name_input = cx.new(|cx| InputState::new(window, cx).default_value(default_name));
        let dest_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(default_dest.display().to_string())
        });
        let subs = vec![
            cx.subscribe_in(&name_input, window, |this, input, e, window, cx| {
                if matches!(e, InputEvent::Change) && !this.dest_edited {
                    let raw = input.read(cx).value().trim().to_string();
                    let root = irori_runtime::prefixes_root(&models(cx).settings.read(cx).app);
                    let next = root
                        .join(irori_core::paths::sanitize(&raw))
                        .display()
                        .to_string();
                    this.dest_input
                        .update(cx, |s, cx| s.set_value(next, window, cx));
                }
            }),
            cx.subscribe(&dest_input, |this, _, e, _| {
                if matches!(e, InputEvent::Change) {
                    this.dest_edited = true;
                }
            }),
        ];
        Self {
            focus,
            src_path,
            name_input,
            dest_input,
            dest_edited: false,
            cloning: None,
            error: None,
            _subs: subs,
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cloning.is_some() {
            return;
        }
        let name = self.name_input.read(cx).value().trim().to_string();
        let dest = PathBuf::from(self.dest_input.read(cx).value().trim());
        if name.is_empty() || dest.as_os_str().is_empty() {
            self.error = Some(t("manage.wine.prefixes.new.error_name"));
            cx.notify();
            return;
        }
        let cancel = CancellationToken::new();
        self.cloning = Some(cancel.clone());
        self.error = None;
        cx.notify();

        let (b, src) = (backend(cx), self.src_path.clone());
        let task = irori_ui::run(
            cx,
            async move { b.clone_prefix(&src, name, dest, cancel).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.cloning = None;
                match res {
                    Ok(rec) => {
                        window.close_dialog(cx);
                        notify_success(
                            t_args("manage.wine.prefixes.clone.done", &[("name", &rec.name)]),
                            window,
                            cx,
                        );
                        navigate(Route::WinePrefix(rec.path), cx);
                    }
                    Err(e) if irori_runtime::is_cancelled(&e) => cx.notify(),
                    Err(e) => {
                        this.error = Some(format!("{e:#}").into());
                        notify_error(t("manage.wine.prefixes.clone.failed"), &e, window, cx);
                        cx.notify();
                    }
                }
            }) {
                tracing::debug!("clone prefix modal closed: {e:#}");
            }
        })
        .detach();
    }
}

impl Render for ClonePrefixModal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let busy = self.cloning.is_some();
        let shell = |input: &Entity<InputState>| {
            h_flex()
                .w_full()
                .px_3()
                .rounded_full()
                .bg(c.secondary.opacity(0.6))
                .border_1()
                .border_color(c.hairline)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(input).appearance(false)),
                )
        };
        v_flex()
            .id("clone-prefix-modal")
            .track_focus(&self.focus)
            .w_full()
            .gap_3()
            .when_some(self.error.clone(), |col, msg| {
                col.child(Alert::error("clone-prefix-error", msg))
            })
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("manage.wine.prefixes.new.name_label")),
                    )
                    .child(shell(&self.name_input)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("manage.wine.prefixes.new.location_label")),
                    )
                    .child(shell(&self.dest_input)),
            )
            .when(busy, |col| {
                col.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .text_xs()
                        .text_color(c.muted)
                        .child(Spinner::new().small())
                        .child(t("manage.wine.prefixes.clone.copying")),
                )
            })
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("clone-prefix-cancel")
                            .ghost()
                            .rounded_full()
                            .label(t("manage.wine.cancel"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(c) = &this.cloning {
                                    c.cancel();
                                } else {
                                    window.close_dialog(cx);
                                }
                            })),
                    )
                    .child(
                        Button::new("clone-prefix-submit")
                            .primary()
                            .rounded_full()
                            .icon(IconName::Copy)
                            .loading(busy)
                            .disabled(busy)
                            .label(t("manage.wine.prefixes.clone.cta"))
                            .on_click(cx.listener(|this, _, w, cx| this.submit(w, cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use irori_ui::i18n::{set_language, t_args};

    #[test]
    fn clone_default_name_is_localized_in_pt_br() {
        struct RestoreLang;
        impl Drop for RestoreLang {
            fn drop(&mut self) {
                set_language("en");
            }
        }
        let _lang = RestoreLang;
        crate::i18n::register();
        set_language("pt_BR");
        let name = t_args(
            "manage.wine.prefixes.clone.default_name",
            &[("name", "blood-west")],
        );
        assert_eq!(name, "blood-west (cópia)");
        assert!(!name.contains("Copy"));
    }
}
