//! Desktop per-game `Cheats & Patches` panel for emulated games (PCSX2,
//! RPCS3, Dolphin, DuckStation, PPSSPP, RetroArch) styled with `#972` /
//! `irori-ui-kit` capsule controls and tonal pills.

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
    CapsuleBtn, CapsuleBtnExt as _, EmptyState, Pill, PillTone, SectionCard,
};
use irori_ui::i18n::{t, t_args};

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

    fn toggle(
        &mut self,
        cheat_id: String,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.toggling.is_some() {
            return;
        }
        self.toggling = Some(cheat_id.clone());
        cx.notify();
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move {
            b.toggle_emu_cheat(&id, cheat_id, enabled).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            this.update_in(cx, |this, window, cx| {
                this.toggling = None;
                match res {
                    Ok(list) => this.load = LoadState::Ready(list),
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

    fn update_official(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.updating_official {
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

    fn submit_gecko(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.adding_gecko {
            return;
        }
        let name = self.gecko_name.read(cx).value().to_string();
        let code = self.gecko_code.read(cx).value().to_string();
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
            RaCompatibility::Unknown => None,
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
            .when(!busy, |d| {
                d.cursor_pointer()
                    .hover(|s| {
                        s.bg(th
                            .secondary
                            .opacity(if entry.enabled { 0.86 } else { 0.58 }))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle(id_for_row.clone(), next_on, window, cx);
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
                        this.toggle(id_for_toggle.clone(), next_on, window, cx);
                    }))
                    .into_any_element()
            })
            .into_any_element()
    }

    fn render_ready(&self, list: &CheatListResult, cx: &mut Context<Self>) -> AnyElement {
        let muted_fg = cx.theme().muted_foreground;
        let active_count = list.entries.iter().filter(|e| e.enabled).count();
        let filter_bar = h_flex()
            .w_full()
            .gap_1p5()
            .flex_wrap()
            .items_center()
            .children(CheatFilter::ALL.into_iter().enumerate().map(|(ix, flt)| {
                let count = list
                    .entries
                    .iter()
                    .filter(|e| flt.matches(e.category))
                    .count();
                let selected = self.filter == flt;
                let label: SharedString = format!("{} ({count})", flt.label()).into();
                let mut btn = if selected {
                    CapsuleBtn::primary("cheat-flt", label)
                } else {
                    CapsuleBtn::outline("cheat-flt", label)
                };
                btn.id = ("cheat-flt", ix).into();
                btn.xs().on_press(cx.listener(move |this, _, _, cx| {
                    this.filter = flt;
                    cx.notify();
                }))
            }));

        let header_actions = h_flex()
            .w_full()
            .gap_2()
            .items_center()
            .justify_between()
            .flex_wrap()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(Pill::tonal(
                        SharedString::from(list.engine_id.to_uppercase()),
                        PillTone::Neutral,
                    ))
                    .when_some(list.serial.as_ref(), |d, s| {
                        d.child(Pill::tonal(SharedString::from(s.clone()), PillTone::Info))
                    })
                    .when(active_count > 0, |d| {
                        let label = if active_count == 1 {
                            t("settings.cheats.active_count_one")
                        } else {
                            t_args(
                                "settings.cheats.active_count",
                                &[("count", active_count.to_string().as_str())],
                            )
                        };
                        d.child(Pill::tonal(label, PillTone::Success))
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .when(list.can_update_official, |d| {
                        d.child(
                            CapsuleBtn::primary(
                                "cheats-update-official",
                                t("settings.cheats.update_official"),
                            )
                            .btn_icon(IconName::Download)
                            .busy(self.updating_official)
                            .on_press(cx.listener(
                                |this, _, window, cx| {
                                    this.update_official(window, cx);
                                },
                            )),
                        )
                    })
                    .child(
                        CapsuleBtn::outline("cheats-reload", t("settings.cheats.refresh"))
                            .btn_icon(IconName::RefreshCw)
                            .on_press(cx.listener(|this, _, window, cx| {
                                this.reload(window, cx);
                            })),
                    ),
            );

        let visible: Vec<&CheatEntry> = list
            .entries
            .iter()
            .filter(|e| self.filter.matches(e.category))
            .collect();

        let body: AnyElement = if visible.is_empty() {
            let empty = EmptyState::new(IconName::Sparkles, t("settings.cheats.empty_title"))
                .description(t("settings.cheats.empty_desc"));
            if list.entries.is_empty() && list.can_update_official {
                empty
                    .action(
                        CapsuleBtn::primary(
                            "cheats-empty-update",
                            t("settings.cheats.update_official"),
                        )
                        .btn_icon(IconName::Download)
                        .busy(self.updating_official)
                        .on_press(cx.listener(|this, _, window, cx| {
                            this.update_official(window, cx);
                        })),
                    )
                    .into_any_element()
            } else {
                empty.into_any_element()
            }
        } else {
            v_flex()
                .w_full()
                .gap_2()
                .children(
                    visible
                        .iter()
                        .enumerate()
                        .map(|(ix, entry)| self.render_row(ix, entry, cx)),
                )
                .into_any_element()
        };

        v_flex()
            .w_full()
            .gap_4()
            .child(
                SectionCard::new()
                    .first(true)
                    .padded(true)
                    .title(t("settings.cheats.title"))
                    .description(t("settings.cheats.desc"))
                    .row(
                        v_flex()
                            .w_full()
                            .gap_3()
                            .child(header_actions)
                            .when(!list.entries.is_empty(), |d| d.child(filter_bar))
                            .child(body)
                            .into_any_element(),
                    ),
            )
            .when(list.can_add_custom_gecko, |d| {
                d.child(
                    SectionCard::new()
                        .padded(true)
                        .title(t("settings.cheats.gecko_title"))
                        .description(t("settings.cheats.gecko_desc"))
                        .row(
                            v_flex()
                                .w_full()
                                .gap_2p5()
                                .child(Input::new(&self.gecko_name))
                                .child(div().h(px(96.)).child(Textarea::new(&self.gecko_code)))
                                .child(
                                    h_flex()
                                        .w_full()
                                        .justify_between()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(muted_fg)
                                                .child(t("settings.cheats.gecko_hint")),
                                        )
                                        .child(
                                            CapsuleBtn::primary(
                                                "cheats-add-gecko",
                                                t("settings.cheats.gecko_add"),
                                            )
                                            .btn_icon(IconName::Plus)
                                            .busy(self.adding_gecko)
                                            .on_press(
                                                cx.listener(|this, _, window, cx| {
                                                    this.submit_gecko(window, cx);
                                                }),
                                            ),
                                        ),
                                )
                                .into_any_element(),
                        ),
                )
            })
            .into_any_element()
    }
}

impl Render for EmuCheatsPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                            .btn_icon(IconName::RefreshCw)
                            .on_press(cx.listener(|this, _, window, cx| {
                                this.reload(window, cx);
                            })),
                    )
                    .into_any_element()
            }
            LoadState::Ready(list) => self.render_ready(list, cx),
        }
    }
}
