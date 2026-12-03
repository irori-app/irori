//! Quick controller-first Mods panel under `Game Settings > Mods`
//! (automatically embedded inside Big Picture via `GameSettingsView::embedded`):
//! toggle installed mods, switch profiles, trigger Play Vanilla, or open the
//! full PC Mod Store on desktop.

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Window, div,
};
use irori_core::GameId;
use irori_services::ModsView;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, run};

use crate::widgets::{RowState, field_row, group_panel};

enum Load {
    Idle,
    Loading,
    Ready(Box<ModsView>),
    Failed(SharedString),
}

pub(crate) struct ModsQuickPanel {
    id: GameId,
    embedded: bool,
    load: Load,
}

impl ModsQuickPanel {
    pub(crate) fn new(id: GameId, embedded: bool) -> Self {
        Self {
            id,
            embedded,
            load: Load::Idle,
        }
    }

    pub(crate) fn set_embedded(&mut self, embedded: bool) {
        self.embedded = embedded;
    }

    pub(crate) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.load, Load::Idle | Load::Failed(_)) {
            self.reload(window, cx);
        }
    }

    pub(crate) fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load = Load::Loading;
        cx.notify();
        let b = backend(cx).clone();
        let id = self.id.clone();
        let task = run(cx, async move { b.mods(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.load = match res {
                    Ok(v) => Load::Ready(Box::new(v)),
                    Err(e) => Load::Failed(SharedString::from(format!("{e:#}"))),
                };
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for ModsQuickPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let running = backend(cx).is_running(&self.id);

        match &self.load {
            Load::Idle | Load::Loading => group_panel(cx)
                .child(
                    h_flex()
                        .p_4()
                        .gap_2()
                        .items_center()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(Icon::new(IconName::Loader).small())
                        .child(t("settings.mods_quick.loading")),
                )
                .into_any_element(),
            Load::Failed(err) => group_panel(cx)
                .child(field_row(
                    RowState {
                        label: t("settings.mods_quick.failed"),
                        help: err.clone(),
                        ..Default::default()
                    },
                    Button::new("mq-retry")
                        .outline()
                        .small()
                        .label(t("settings.common.try_again"))
                        .on_click(cx.listener(|this, _, w, cx| this.reload(w, cx)))
                        .into_any_element(),
                    cx,
                ))
                .into_any_element(),
            Load::Ready(view) => {
                let mut root = v_flex().w_full().gap_3();

                if running {
                    root = root.child(Alert::warning(
                        "mq-running",
                        t("settings.mods_quick.running_lock"),
                    ));
                }

                // Profile switcher & quick actions
                let mut prof_row = h_flex().gap_1p5().flex_wrap().items_center();
                if view.list.profiles.is_empty() {
                    prof_row = prof_row.child(
                        Tag::secondary()
                            .xsmall()
                            .child(t("settings.mods_quick.default_profile")),
                    );
                } else {
                    for (ix, prof) in view.list.profiles.iter().enumerate() {
                        let active = view.list.active_profile.as_deref() == Some(prof.id.as_str());
                        let pid = prof.id.clone();
                        prof_row =
                            prof_row.child(
                                Button::new(ElementId::Name(format!("mq-prof-{ix}").into()))
                                    .xsmall()
                                    .when(active, |b| b.primary())
                                    .when(!active, |b| b.outline())
                                    .disabled(running)
                                    .label(SharedString::from(prof.name.clone()))
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        let b = backend(cx).clone();
                                        let gid = this.id.clone();
                                        let pid = pid.clone();
                                        let task = run(cx, async move {
                                            b.switch_mod_profile(&gid, pid).await
                                        });
                                        cx.spawn_in(w, async move |this, cx| {
                                            let res = task.await;
                                            let _ = this.update_in(cx, |this, w, cx| match res {
                                                Ok(()) => this.reload(w, cx),
                                                Err(e) => w.push_notification(
                                                    Notification::error(format!("{e:#}")),
                                                    cx,
                                                ),
                                            });
                                        })
                                        .detach();
                                    })),
                            );
                    }
                }

                let id_vanilla = self.id.clone();
                let id_store = self.id.clone();
                let actions = h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("mq-play-vanilla")
                            .outline()
                            .small()
                            .icon(IconName::Play)
                            .disabled(running)
                            .label(t("settings.mods_quick.play_vanilla"))
                            .on_click(move |_, w, cx| {
                                let b = backend(cx).clone();
                                let gid = id_vanilla.clone();
                                let task =
                                    run(cx, async move { b.launch_game_vanilla(&gid).await });
                                w.spawn(cx, async move |cx| {
                                    if let Err(e) = task.await {
                                        let _ = cx.update(|w, cx| {
                                            w.push_notification(
                                                Notification::error(format!("{e:#}")),
                                                cx,
                                            );
                                        });
                                    }
                                })
                                .detach();
                            }),
                    )
                    .when(!self.embedded, |r| {
                        r.child(
                            Button::new("mq-browse-store")
                                .primary()
                                .small()
                                .icon(IconName::Store)
                                .label(t("settings.mods_quick.browse_store"))
                                .on_click(move |_, w, cx| {
                                    irori_ui::hooks::open_mod_store(id_store.clone(), w, cx);
                                }),
                        )
                    });

                root = root.child(
                    group_panel(cx)
                        .child(field_row(
                            RowState {
                                label: t("settings.mods_quick.profiles_label"),
                                help: t("settings.mods_quick.profiles_help"),
                                stacked: true,
                                ..Default::default()
                            },
                            prof_row.into_any_element(),
                            cx,
                        ))
                        .child(field_row(
                            RowState {
                                label: t("settings.mods_quick.actions_label"),
                                help: t("settings.mods_quick.actions_help"),
                                ..Default::default()
                            },
                            actions.into_any_element(),
                            cx,
                        )),
                );

                if view.list.mods.is_empty() {
                    return root
                        .child(
                            group_panel(cx).child(
                                div()
                                    .p_4()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child(t("settings.mods_quick.empty")),
                            ),
                        )
                        .into_any_element();
                }

                let mod_rows: Vec<AnyElement> =
                    view.list
                        .mods
                        .iter()
                        .enumerate()
                        .map(|(ix, m)| {
                            let mid = m.id.clone();
                            let help = match &m.version {
                                Some(v) if !v.is_empty() => t_args(
                                    "settings.mods_quick.mod_meta",
                                    &[("version", v.as_str()), ("files", &m.files.to_string())],
                                ),
                                _ => t_args(
                                    "settings.mods_quick.mod_files_only",
                                    &[("files", &m.files.to_string())],
                                ),
                            };
                            field_row(
                                RowState {
                                    label: SharedString::from(m.name.clone()),
                                    help,
                                    ..Default::default()
                                },
                                Switch::new(ElementId::Name(format!("mq-en-{ix}").into()))
                                    .checked(m.enabled)
                                    .disabled(running)
                                    .on_click(cx.listener(move |this, checked: &bool, w, cx| {
                                        let b = backend(cx).clone();
                                        let gid = this.id.clone();
                                        let mid = mid.clone();
                                        let on = *checked;
                                        let task = run(cx, async move {
                                            b.set_mod_enabled(&gid, &mid, on).await
                                        });
                                        cx.spawn_in(w, async move |this, cx| {
                                            let res = task.await;
                                            let _ = this.update_in(cx, |this, w, cx| match res {
                                                Ok(()) => this.reload(w, cx),
                                                Err(e) => w.push_notification(
                                                    Notification::error(format!("{e:#}")),
                                                    cx,
                                                ),
                                            });
                                        })
                                        .detach();
                                    }))
                                    .into_any_element(),
                                cx,
                            )
                            .into_any_element()
                        })
                        .collect();

                root.child(group_panel(cx).children(mod_rows))
                    .into_any_element()
            }
        }
    }
}
