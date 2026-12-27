//! Desktop per-game `Cheats & Patches` panel for emulated games (PCSX2,
//! RPCS3, Dolphin, DuckStation, PPSSPP, RetroArch) styled with `#972` /
//! `irori-ui-kit` capsule controls and tonal pills.

use crate::game_tools::{card, columns, engine_label};
use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};
use irori_core::GameId;
use irori_services_emulation::{
    CheatCategory, CheatEntry, CheatListResult, EmulationServiceExt as _, RaCompatibility,
};
use irori_ui::backend;
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnExt as _, EmptyState, HeroStatusCard, ModalShellSpec, Pill, PillTone,
    open_modal_shell,
};
use irori_ui::i18n::{t, t_args};
use std::rc::Rc;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum CheatFilter {
    #[default]
    All,
    Fps60,
    Widescreen,
    Patch,
    Cheat,
}

impl CheatFilter {
    const ALL: [Self; 5] = [
        Self::All,
        Self::Fps60,
        Self::Widescreen,
        Self::Patch,
        Self::Cheat,
    ];

    fn matches(self, cat: CheatCategory) -> bool {
        match self {
            Self::All => true,
            Self::Fps60 => cat == CheatCategory::Fps60,
            Self::Widescreen => cat == CheatCategory::Widescreen,
            Self::Patch => cat == CheatCategory::Patch,
            Self::Cheat => cat == CheatCategory::Cheat,
        }
    }

    fn label(self) -> SharedString {
        t(match self {
            Self::All => "settings.cheats.filter.all",
            Self::Fps60 => "settings.cheats.filter.fps60",
            Self::Widescreen => "settings.cheats.filter.widescreen",
            Self::Patch => "settings.cheats.filter.patch",
            Self::Cheat => "settings.cheats.filter.cheat",
        })
    }
}

enum LoadState {
    Idle,
    Loading,
    Ready(CheatListResult),
    Failed(SharedString),
}

pub struct EmuCheatsPanel {
    id: GameId,
    load: LoadState,
    filter: CheatFilter,
    updating_official: bool,
    toggling: Option<String>,
    gecko_name: Entity<InputState>,
    gecko_code: Entity<TextareaState>,
    adding_gecko: bool,
    gecko_error: Option<SharedString>,
}

impl EmuCheatsPanel {
    pub fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let gecko_name = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("settings.cheats.gecko_name_placeholder"))
        });
        let gecko_code = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder(t("settings.cheats.gecko_code_placeholder"))
        });
        Self {
            id,
            load: LoadState::Idle,
            filter: CheatFilter::All,
            updating_official: false,
            toggling: None,
            gecko_name,
            gecko_code,
            adding_gecko: false,
            gecko_error: None,
        }
    }

    pub fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.load, LoadState::Idle) {
            self.reload(window, cx);
        }
    }

    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load = LoadState::Loading;
        cx.notify();
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.list_emu_cheats(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            this.update_in(cx, |this, _, cx| {
                this.load = match res {
                    Ok(list) => LoadState::Ready(list),
                    Err(e) => LoadState::Failed(format!("{e:#}").into()),
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn busy(&self) -> bool {
        self.toggling.is_some() || self.updating_official || self.adding_gecko
    }

    fn toggle(
        &mut self,
        ids: Vec<String>,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy() || ids.is_empty() {
            return;
        }
        self.toggling = ids.first().cloned();
        cx.notify();
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move {
            // Each switch goes through the emulator's own running-game and file guards.
            let mut result = b.toggle_emu_cheat(&id, ids[0].clone(), enabled).await?;
            for (ix, key) in ids.iter().enumerate().skip(1) {
                match b.toggle_emu_cheat(&id, key.clone(), enabled).await {
                    Ok(list) => result = list,
                    Err(err) => {
                        for prev in ids[..ix].iter().rev() {
                            if let Err(rollback) =
                                b.toggle_emu_cheat(&id, prev.clone(), !enabled).await
                            {
                                tracing::warn!(?rollback, "failed to restore emulator switch");
                            }
                        }
                        return Err(err);
                    }
                }
            }
            Ok(result)
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            this.update_in(cx, |this, window, cx| {
                this.toggling = None;
                match res {
                    Ok(list) => this.load = LoadState::Ready(list),
                    Err(e) => {
                        this.reload(window, cx);
                        window.push_notification(
                            Notification::error(format!("{e:#}")).title(t("settings.cheats.title")),
                            cx,
                        );
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn update_official(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.updating_official = true;
        cx.notify();
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.update_official_emu_patches(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            this.update_in(cx, |this, window, cx| {
                this.updating_official = false;
                match res {
                    Ok(report) => {
                        let kb = (report.bytes / 1024).max(1).to_string();
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.cheats.updated_official",
                                &[("kb", kb.as_str())],
                            ))
                            .title(t("settings.cheats.title")),
                            cx,
                        );
                        this.reload(window, cx);
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}")).title(t("settings.cheats.title")),
                            cx,
                        );
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn show_gecko(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.gecko_error = None;
        let view = cx.entity();
        let action = view.clone();
        let mut spec = ModalShellSpec::new(t("settings.cheats.gecko_title"), 31.);
        spec.icon = Some((IconName::Zap, PillTone::Primary));
        open_modal_shell(
            spec,
            Rc::new(move |_, cx| {
                let panel = view.read(cx);
                v_flex()
                    .w_full()
                    .gap_2p5()
                    .text_sm()
                    .child(t("settings.cheats.gecko_desc"))
                    .child(Input::new(&panel.gecko_name))
                    .child(div().h(px(110.)).child(Textarea::new(&panel.gecko_code)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(t("settings.cheats.gecko_hint")),
                    )
                    .when_some(panel.gecko_error.clone(), |d, message| {
                        d.child(
                            div()
                                .debug_selector(|| "cheats-gecko-error".into())
                                .text_color(cx.theme().danger)
                                .child(message),
                        )
                    })
                    .into_any_element()
            }),
            Some(Rc::new(move |_, _| {
                let action = action.clone();
                h_flex()
                    .w_full()
                    .justify_end()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        CapsuleBtn::outline("cheats-cancel-gecko", t("settings.textures.cancel"))
                            .debug("cheats-cancel-gecko")
                            .on_press(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        CapsuleBtn::primary("cheats-add-gecko", t("settings.cheats.gecko_add"))
                            .debug("cheats-add-gecko")
                            .btn_icon(IconName::Plus)
                            .on_press(move |_, window, cx| {
                                action.update(cx, |this, cx| this.submit_gecko(window, cx))
                            }),
                    )
                    .into_any_element()
            })),
            window,
            cx,
        );
    }

    fn submit_gecko(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let name = self
            .gecko_name
            .read(cx)
            .value()
            .trim()
            .trim_start_matches('$')
            .trim()
            .to_owned();
        let code = self.gecko_code.read(cx).value().to_string();
        let LoadState::Ready(list) = &self.load else {
            return;
        };
        self.gecko_error = if name.is_empty()
            || name.chars().any(char::is_control)
            || irori_engines::cheats::dolphin::validate_gecko_code(&code).is_err()
        {
            Some(t("settings.cheats.gecko_invalid"))
        } else if list
            .entries
            .iter()
            .any(|entry| entry.name.trim() == name || entry.id == name)
        {
            Some(t("settings.cheats.gecko_duplicate"))
        } else {
            None
        };
        if self.gecko_error.is_some() {
            window.refresh();
            return;
        }
        window.close_dialog(cx);
        self.adding_gecko = true;
        cx.notify();
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.add_custom_gecko(&id, name, code).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            this.update_in(cx, |this, window, cx| {
                this.adding_gecko = false;
                match res {
                    Ok(list) => {
                        this.filter = CheatFilter::All;
                        this.load = LoadState::Ready(list);
                        this.gecko_name
                            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
                        this.gecko_code
                            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
                        window.push_notification(
                            Notification::success(t("settings.cheats.gecko_added"))
                                .title(t("settings.cheats.title")),
                            cx,
                        );
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}")).title(t("settings.cheats.title")),
                            cx,
                        );
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn render_row(&self, ix: usize, entry: &CheatEntry, cx: &mut Context<Self>) -> AnyElement {
        let th = cx.theme();
        let busy = self.toggling.as_deref() == Some(entry.id.as_str());
        let id_for_toggle = entry.id.clone();
        let next_on = !entry.enabled;

        let cat_pill = match entry.category {
            CheatCategory::Fps60 => Some(Pill::tonal(
                t("settings.cheats.filter.fps60"),
                PillTone::Info,
            )),
            CheatCategory::Widescreen => Some(Pill::tonal(
                t("settings.cheats.filter.widescreen"),
                PillTone::Info,
            )),
            CheatCategory::Patch => Some(Pill::tonal(
                t("settings.cheats.filter.patch"),
                PillTone::Neutral,
            )),
            CheatCategory::Cheat => None,
        };
        let ra_pill = match entry.ra_compat {
            RaCompatibility::Compatible => Some(Pill::tonal(
                t("settings.cheats.ra_compatible"),
                PillTone::Success,
            )),
            RaCompatibility::DisablesHardcore => Some(Pill::tonal(
                t("settings.cheats.ra_disables_hardcore"),
                PillTone::Warning,
            )),
            RaCompatibility::Unknown => Some(Pill::tonal(
                t("settings.cheats.ra_unknown"),
                PillTone::Neutral,
            )),
        };

        let id_for_row = id_for_toggle.clone();
        h_flex()
            .id(("emu-cheat-row", ix))
            .w_full()
            .px_3p5()
            .py_2p5()
            .gap_3()
            .items_center()
            .justify_between()
            .rounded(px(10.))
            .bg(th
                .secondary
                .opacity(if entry.enabled { 0.72 } else { 0.42 }))
            .border_1()
            .border_color(if entry.enabled {
                th.primary.opacity(0.45)
            } else {
                th.border.opacity(0.6)
            })
            .when(!self.busy(), |d| {
                d.cursor_pointer()
                    .hover(|s| {
                        s.bg(th
                            .secondary
                            .opacity(if entry.enabled { 0.86 } else { 0.58 }))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle(vec![id_for_row.clone()], next_on, window, cx);
                    }))
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .flex_wrap()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(th.foreground)
                                    .child(SharedString::from(entry.name.clone())),
                            )
                            .children(cat_pill)
                            .children(ra_pill),
                    )
                    .when_some(entry.group.as_ref(), |d, grp| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(th.muted_foreground)
                                .child(SharedString::from(grp.clone())),
                        )
                    }),
            )
            .child(if busy {
                Spinner::new().into_any_element()
            } else {
                Switch::new(("emu-cheat-sw", ix))
                    .checked(entry.enabled)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle(vec![id_for_toggle.clone()], next_on, window, cx);
                    }))
                    .into_any_element()
            })
            .into_any_element()
    }

    fn render_ready(
        &self,
        list: &CheatListResult,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = list.entries.iter().filter(|e| e.enabled).count();
        let title = if active == 1 {
            t("settings.cheats.active_count_one")
        } else {
            t_args(
                "settings.cheats.active_count",
                &[("count", &active.to_string())],
            )
        };
        let engine = engine_label(&list.engine_id, list.serial.as_deref());
        let mut hero = HeroStatusCard::new(IconName::Zap, title);
        hero.subtitle = Some(engine.clone());
        hero.tone = if active > 0 {
            PillTone::Success
        } else {
            PillTone::Neutral
        };
        hero.actions.push(
            CapsuleBtn::outline("cheats-reload", t("settings.cheats.refresh"))
                .debug("cheats-reload")
                .btn_icon(IconName::RefreshCw)
                .off(self.busy())
                .on_press(cx.listener(|this, _, window, cx| this.reload(window, cx)))
                .into_any_element(),
        );
        if list.can_update_official {
            hero.actions.push(
                CapsuleBtn::primary(
                    "cheats-update-official",
                    t("settings.cheats.update_official"),
                )
                .btn_icon(IconName::Download)
                .debug("cheats-update-official")
                .busy(self.updating_official)
                .off(self.busy())
                .on_press(cx.listener(|this, _, window, cx| this.update_official(window, cx)))
                .into_any_element(),
            );
        }
        if list.can_add_custom_gecko {
            hero.actions.push(
                CapsuleBtn::primary("cheats-show-gecko", t("settings.cheats.gecko_title"))
                    .btn_icon(IconName::Plus)
                    .debug("cheats-show-gecko")
                    .busy(self.adding_gecko)
                    .off(self.busy())
                    .on_press(cx.listener(|this, _, window, cx| this.show_gecko(window, cx)))
                    .into_any_element(),
            );
        }
        let filters = h_flex().w_full().gap_1p5().flex_wrap().children(
            CheatFilter::ALL
                .into_iter()
                .zip([
                    "cheats-tab-all",
                    "cheats-tab-fps",
                    "cheats-tab-wide",
                    "cheats-tab-patch",
                    "cheats-tab-cheat",
                ])
                .map(|(flt, id)| {
                    let count = list
                        .entries
                        .iter()
                        .filter(|e| flt.matches(e.category))
                        .count();
                    let label: SharedString = format!("{} · {count}", flt.label()).into();
                    let btn = if self.filter == flt {
                        CapsuleBtn::primary(id, label)
                    } else {
                        CapsuleBtn::outline(id, label)
                    };
                    btn.debug(id)
                        .xs()
                        .on_press(cx.listener(move |this, _, _, cx| {
                            this.filter = flt;
                            cx.notify();
                        }))
                }),
        );
        let mut rows = v_flex().w_full().gap_2().child(filters);
        let mut visible = list
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| self.filter.matches(e.category))
            .peekable();
        if visible.peek().is_none() {
            let description = if list.entries.is_empty() && list.can_update_official {
                t("settings.cheats.empty_desc")
            } else {
                t("settings.cheats.desc")
            };
            rows = rows.child(
                EmptyState::new(IconName::Sparkles, t("settings.cheats.empty_title"))
                    .description(description),
            );
        } else {
            rows = rows.children(visible.map(|(ix, entry)| self.render_row(ix, entry, cx)));
        }
        let left = card(
            IconName::SlidersHorizontal,
            t("settings.cheats.adjustments"),
            rows,
            cx,
        );
        let info = v_flex()
            .gap_2()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(t(if list.can_add_custom_gecko {
                "settings.cheats.gecko_desc"
            } else {
                "settings.cheats.desc"
            }))
            .when_some(list.config_path.as_ref(), |d, path| {
                d.child(div().text_xs().child(path.display().to_string()))
            });
        let conflicts: Vec<_> = list
            .entries
            .iter()
            .filter(|e| e.enabled && e.ra_compat == RaCompatibility::DisablesHardcore)
            .collect();
        let unknown = list
            .entries
            .iter()
            .any(|e| e.enabled && e.ra_compat == RaCompatibility::Unknown);
        let mut ra = v_flex().gap_2().items_start().text_sm();
        if !conflicts.is_empty() {
            let ids: Vec<_> = conflicts.iter().map(|e| e.id.clone()).collect();
            ra = ra
                .child(Pill::tonal(
                    t("settings.cheats.ra_disables_hardcore"),
                    PillTone::Warning,
                ))
                .children(conflicts.into_iter().map(|e| div().child(e.name.clone())))
                .child(
                    CapsuleBtn::outline(
                        "cheats-disable-conflicts",
                        t("settings.cheats.disable_conflicts"),
                    )
                    .debug("cheats-disable-conflicts")
                    .off(self.busy())
                    .on_press(cx.listener(move |this, _, window, cx| {
                        this.toggle(ids.clone(), false, window, cx)
                    })),
                );
        } else if active > 0 && !unknown {
            ra = ra.child(Pill::tonal(
                t("settings.cheats.ra_compatible"),
                PillTone::Success,
            ));
        } else if active == 0 {
            ra = ra.child(t_args("settings.cheats.active_count", &[("count", "0")]));
        }
        if unknown {
            ra = ra.child(Pill::tonal(
                t("settings.cheats.ra_unknown"),
                PillTone::Neutral,
            ));
        }
        let right = v_flex()
            .w_full()
            .gap_3p5()
            .child(card(IconName::Gamepad2, engine, info, cx))
            .child(card(
                IconName::ShieldCheck,
                "RetroAchievements · Hardcore".into(),
                ra,
                cx,
            ));
        v_flex()
            .w_full()
            .gap_4()
            .child(hero)
            .child(columns(window, left, right))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;

impl Render for EmuCheatsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.load {
            LoadState::Idle | LoadState::Loading => h_flex()
                .w_full()
                .py_8()
                .justify_center()
                .items_center()
                .gap_2()
                .child(Spinner::new())
                .child(div().text_sm().child(t("settings.cheats.loading")))
                .into_any_element(),
            LoadState::Failed(err) => {
                EmptyState::new(IconName::CircleAlert, t("settings.cheats.title"))
                    .description(err.clone())
                    .action(
                        CapsuleBtn::primary("cheats-retry", t("settings.cheats.retry"))
                            .debug("cheats-retry")
                            .btn_icon(IconName::RefreshCw)
                            .on_press(cx.listener(|this, _, window, cx| {
                                this.reload(window, cx);
                            })),
                    )
                    .into_any_element()
            }
            LoadState::Ready(list) => self.render_ready(list, window, cx),
        }
    }
}
