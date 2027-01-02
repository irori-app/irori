//! Shared `Prefix mode` (`Per game` | `Shared`) controls for the Wine & Proton
//! manager's `Prefixes` and `Options` tabs, routed through
//! [`irori_ui_dialogs::default_prefix_switch::request_default_prefix_switch`].

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems,
};
use irori_ui::components::{PillTone, SectionCard, label_with_tooltip};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::theme::UiColors;

use super::WineManagerView;
use super::installed::shorten_home;
use super::ui::{
    circle_halo, inset_fill, muted_xs, pill_btn, seg_button, seg_group, wine_folder_capsule_input,
};
use crate::common::{info_tip, plain_tooltip};

impl WineManagerView {
    pub(super) fn load_prefix_choices_for_options(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        let job = b.spawn_blocking({
            let b = b.clone();
            move || b.all_prefix_choices()
        });
        let task = irori_ui::run(cx, async move { Ok(job.await?) });
        cx.spawn_in(window, async move |this, cx| {
            let choices = task.await.unwrap_or_default();
            if let Err(e) = this.update(cx, |this, cx| {
                this.prefix_choices = Some(choices);
                cx.notify();
            }) {
                tracing::debug!("wine manager dropped before prefix choices loaded: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn switch_wine_prefix_mode(
        &mut self,
        shared: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app = models(cx).settings.read(cx).app.clone();
        let current = app.game.wine_prefix.trim().to_owned();
        let next = if shared {
            if !current.is_empty() {
                return;
            }
            let target = self
                .last_shared_prefix
                .clone()
                .filter(|p| !p.trim().is_empty())
                .unwrap_or_else(|| {
                    irori_runtime::suggested_shared_prefix(&app)
                        .to_string_lossy()
                        .into_owned()
                });
            Some(target)
        } else {
            if current.is_empty() {
                return;
            }
            self.last_shared_prefix = Some(current);
            None
        };
        let view = cx.entity().downgrade();
        irori_ui_dialogs::default_prefix_switch::request_default_prefix_switch(
            next,
            Some(Box::new(move |_, window, cx| {
                if let Err(e) = view.update(cx, |this, cx| {
                    this.sync_settings_controls(window, cx);
                    cx.notify();
                }) {
                    tracing::debug!("wine manager dropped before prefix sync: {e:#}");
                }
            })),
            window,
            cx,
        );
    }

    pub(super) fn browse_shared_prefix(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("manage.wine.prefixes.shared_prefix")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let next = path.to_string_lossy().into_owned();
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.last_shared_prefix = Some(next.clone());
                let view = cx.entity().downgrade();
                irori_ui_dialogs::default_prefix_switch::request_default_prefix_switch(
                    Some(next),
                    Some(Box::new(move |_, window, cx| {
                        if let Err(e) = view.update(cx, |this, cx| {
                            this.sync_settings_controls(window, cx);
                            cx.notify();
                        }) {
                            tracing::debug!(
                                "wine manager dropped before shared browse sync: {e:#}"
                            );
                        }
                    })),
                    window,
                    cx,
                );
            }) {
                tracing::debug!("wine manager dropped before shared prefix browse: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn commit_shared_prefix_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let raw = self.shared_prefix_input.read(cx).value().trim().to_owned();
        let current = models(cx)
            .settings
            .read(cx)
            .app
            .game
            .wine_prefix
            .trim()
            .to_owned();
        if raw.is_empty() {
            if !current.is_empty() {
                self.shared_prefix_input
                    .update(cx, |s, cx| s.set_value(current, window, cx));
                window.push_notification(
                    irori_ui::toast::Toast::info(t("manage.wine.settings.shared_prefix_restored"))
                        .build(cx),
                    cx,
                );
            }
            return;
        }
        if raw == current {
            return;
        }
        self.last_shared_prefix = Some(raw.clone());
        let view = cx.entity().downgrade();
        irori_ui_dialogs::default_prefix_switch::request_default_prefix_switch(
            Some(raw),
            Some(Box::new(move |_, window, cx| {
                if let Err(e) = view.update(cx, |this, cx| {
                    this.sync_settings_controls(window, cx);
                    cx.notify();
                }) {
                    tracing::debug!("wine manager dropped before shared commit sync: {e:#}");
                }
            })),
            window,
            cx,
        );
    }

    /// Clean full-width `Prefix mode` bar for the top of the `Prefixes` tab.
    pub(super) fn render_prefixes_mode_strip(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let app = models(cx).settings.read(cx).app.clone();
        let shared_raw = app.game.wine_prefix.trim().to_owned();
        let is_shared = !shared_raw.is_empty();
        let short_path: SharedString = shorten_home(&shared_raw).into();
        let full_path: SharedString = shared_raw.into();

        let rail = seg_group(cx)
            .child(
                seg_button(
                    "prefixes-mode-per-game",
                    !is_shared,
                    cx,
                    cx.listener(|this, _, w, cx| this.switch_wine_prefix_mode(false, w, cx)),
                )
                .debug_selector(|| "prefixes-mode-per-game".into())
                .child(t("manage.wine.prefixes.mode_per_game")),
            )
            .child(
                seg_button(
                    "prefixes-mode-shared",
                    is_shared,
                    cx,
                    cx.listener(|this, _, w, cx| this.switch_wine_prefix_mode(true, w, cx)),
                )
                .debug_selector(|| "prefixes-mode-shared".into())
                .child(t("manage.wine.prefixes.mode_shared")),
            );

        h_flex()
            .id("wine-prefixes-mode-strip")
            .debug_selector(|| "wine-prefixes-mode-strip".into())
            .w_full()
            .flex_shrink_0()
            .px_6()
            .py_2p5()
            .gap_3()
            .flex_wrap()
            .items_center()
            .bg(inset_fill(cx))
            .border_b_1()
            .border_color(c.hairline)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .child(circle_halo(
                        IconName::Star,
                        Some(PillTone::Primary),
                        rems(1.55),
                        cx,
                    ))
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .child(t("manage.wine.prefixes.mode_label")),
                    )
                    .child(info_tip(
                        "wine-prefixes-mode-tip",
                        t("manage.wine.prefixes.mode_tip"),
                        cx,
                    )),
            )
            .child(rail)
            .when(is_shared, |row| {
                row.child(
                    h_flex()
                        .min_w_0()
                        .gap_2()
                        .items_center()
                        .child(muted_xs("·", cx))
                        .child(
                            muted_xs(short_path, cx)
                                .font_family(mono)
                                .max_w(rems(28.))
                                .truncate()
                                .id("prefixes-shared-path")
                                .tooltip(move |w, cx| plain_tooltip(full_path.clone(), w, cx)),
                        )
                        .child(
                            pill_btn("prefixes-shared-change", t("manage.wine.prefixes.change"))
                                .outline()
                                .on_click(
                                    cx.listener(|this, _, w, cx| this.browse_shared_prefix(w, cx)),
                                ),
                        ),
                )
            })
            .into_any_element()
    }

    /// `PREFIXES` card for `Wine & Proton -> Options` (stacked `Prefix mode`
    /// rail + edit-safe `Shared prefix` capsule input with existing-prefix menu).
    pub(super) fn render_prefix_mode_card(
        &self,
        first: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let app = models(cx).settings.read(cx).app.clone();
        let shared_raw = app.game.wine_prefix.trim().to_owned();
        let is_shared = !shared_raw.is_empty();

        let mode_row = v_flex()
            .id("wine-options-prefix-mode")
            .debug_selector(|| "wine-options-prefix-mode".into())
            .w_full()
            .px_4()
            .py_3()
            .gap_2()
            .child(label_with_tooltip(
                t("manage.wine.prefixes.mode_label"),
                Some((
                    SharedString::new_static("wine-options-prefix-mode-tip"),
                    t("manage.wine.prefixes.mode_tip"),
                )),
                cx,
            ))
            .child(
                seg_group(cx)
                    .w_full()
                    .child(
                        seg_button(
                            "wine-opt-mode-per-game",
                            !is_shared,
                            cx,
                            cx.listener(|this, _, w, cx| {
                                this.switch_wine_prefix_mode(false, w, cx)
                            }),
                        )
                        .debug_selector(|| "wine-opt-mode-per-game".into())
                        .flex_1()
                        .w_0()
                        .justify_center()
                        .child(t("manage.wine.prefixes.mode_per_game")),
                    )
                    .child(
                        seg_button(
                            "wine-opt-mode-shared",
                            is_shared,
                            cx,
                            cx.listener(|this, _, w, cx| this.switch_wine_prefix_mode(true, w, cx)),
                        )
                        .debug_selector(|| "wine-opt-mode-shared".into())
                        .flex_1()
                        .w_0()
                        .justify_center()
                        .child(t("manage.wine.prefixes.mode_shared")),
                    ),
            )
            .into_any_element();

        let shared_row = is_shared.then(|| {
            let mut suffix: Vec<AnyElement> = Vec::new();
            if let Some(choices) = self.prefix_choices.as_ref().filter(|c| !c.is_empty()) {
                let choices = choices.clone();
                let view = cx.entity().downgrade();
                suffix.push(
                    Button::new("wine-opt-shared-menu")
                        .ghost()
                        .xsmall()
                        .rounded_full()
                        .icon(IconName::ChevronDown)
                        .tooltip(t("manage.wine.prefixes.existing_tooltip"))
                        .dropdown_menu(move |menu, window, _| {
                            let menu = menu
                                .scrollable(true)
                                .max_h(irori_ui::style::clamped_dropdown_max_h(24.0, window));
                            choices.iter().fold(menu, |menu, choice| {
                                let path_str = choice.path.to_string_lossy().into_owned();
                                let label: SharedString = match choice.games.as_slice() {
                                    [] => path_str.clone().into(),
                                    games => t_args(
                                        "manage.wine.prefixes.used_by",
                                        &[("path", &path_str), ("games", &games.join(", "))],
                                    ),
                                };
                                let view = view.clone();
                                menu.item(PopupMenuItem::new(label).on_click(
                                    move |_, window, cx| {
                                        let next = path_str.clone();
                                        let v_cb = view.clone();
                                        if let Err(e) = view.update(cx, |this, cx| {
                                            this.last_shared_prefix = Some(next.clone());
                                            irori_ui_dialogs::default_prefix_switch::request_default_prefix_switch(
                                                Some(next),
                                                Some(Box::new(move |_, window, cx| {
                                                    if let Err(e) = v_cb.update(cx, |this, cx| {
                                                        this.sync_settings_controls(window, cx);
                                                        cx.notify();
                                                    }) {
                                                        tracing::debug!(
                                                            "wine manager dropped before prefix sync: {e:#}"
                                                        );
                                                    }
                                                })),
                                                window,
                                                cx,
                                            );
                                        }) {
                                            tracing::debug!(
                                                "wine manager dropped on shared menu pick: {e:#}"
                                            );
                                        }
                                    },
                                ))
                            })
                        })
                        .into_any_element(),
                );
            }
            let open_path = PathBuf::from(&shared_raw);
            suffix.push(
                Button::new("wine-opt-shared-open")
                    .ghost()
                    .xsmall()
                    .rounded_full()
                    .icon(IconName::ExternalLink)
                    .tooltip(t("manage.wine.prefixes.open_folder"))
                    .on_click(move |_, _, cx| {
                        let expanded = irori_core::paths::expand_home(&open_path.to_string_lossy());
                        cx.open_with_system(&expanded);
                    })
                    .into_any_element(),
            );
            suffix.push(
                Button::new("wine-opt-shared-browse")
                    .ghost()
                    .xsmall()
                    .rounded_full()
                    .icon(IconName::FolderOpen)
                    .tooltip(t("manage.wine.settings.browse"))
                    .on_click(cx.listener(|this, _, w, cx| this.browse_shared_prefix(w, cx)))
                    .into_any_element(),
            );
            v_flex()
                .id("wine-options-shared-prefix")
                .debug_selector(|| "wine-options-shared-prefix".into())
                .w_full()
                .px_4()
                .py_3()
                .gap_1p5()
                .child(label_with_tooltip(
                    t("manage.wine.prefixes.shared_prefix"),
                    Some((
                        SharedString::new_static("wine-options-shared-prefix-tip"),
                        t("manage.wine.prefixes.shared_prefix_tip"),
                    )),
                    cx,
                ))
                .child(wine_folder_capsule_input(
                    &self.shared_prefix_input,
                    suffix,
                    window,
                    cx,
                ))
                .into_any_element()
        });

        SectionCard::new()
            .first(first)
            .title(t("manage.wine.tab.prefixes"))
            .row(mode_row)
            .opt_row(shared_row)
            .into_any_element()
    }
}
