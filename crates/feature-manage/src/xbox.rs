//! The Xbox store's own parts of the accounts screen: the profile with its
//! Game Pass membership, and "Offline play", which shows and changes whether
//! this computer is the Microsoft account's designated offline PC
//! (`irori_xbox::XboxStore::offline_pc`). Microsoft allows one offline PC
//! per account and a few changes a year, so a change is confirmed first.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Global, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Window, div, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, icon_halo};
use irori_xbox::XboxStore;
use serde_json::Value;

use crate::common::{info_tip, notify_error, notify_success};

struct XboxHandle(Arc<XboxStore>);
impl Global for XboxHandle {}

/// Give the management screens the Xbox store (the backend exposes stores
/// only as `dyn Store`).
pub fn install_xbox_store(store: Arc<XboxStore>, cx: &mut App) {
    cx.set_global(XboxHandle(store));
}

pub(crate) fn xbox_store(cx: &App) -> Option<Arc<XboxStore>> {
    cx.try_global::<XboxHandle>().map(|h| h.0.clone())
}

/// Whether "Offline play" can be shown: the Store account is signed in.
pub fn xbox_offline_available(cx: &App) -> bool {
    xbox_store(cx).is_some_and(|s| s.signed_in())
}

/// Open "Offline play" for the signed-in Store account.
pub fn open_offline_play_dialog(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let Some(store) = xbox_store(cx) else {
        return;
    };
    let view = cx.new(|cx| OfflinePlay::new(store, window, cx));
    let width = window.rem_size() * 32.;
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .title(t("manage.xbox.offline.title"))
            .w(width)
            .child(view.clone())
    });
}

/// The designation as Microsoft reports it.
#[derive(Debug, Clone, PartialEq)]
struct Designation {
    enabled: bool,
    remaining: Option<u64>,
    max: Option<u64>,
    period_days: Option<u64>,
    next_change: Option<String>,
}

impl Designation {
    fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            enabled: value["enabled"].as_bool()?,
            remaining: value["remainingToggles"].as_u64(),
            max: value["maxToggles"].as_u64(),
            period_days: value["periodDays"].as_u64(),
            next_change: value["nextChangeAt"].as_str().map(str::to_owned),
        })
    }

    /// Whether Microsoft allows another change now.
    fn can_change(&self) -> bool {
        self.remaining != Some(0)
    }
}

enum Load {
    Loading,
    Ready(Designation),
    Failed(SharedString),
}

struct OfflinePlay {
    store: Arc<XboxStore>,
    load: Load,
    /// The change being asked for, before the user confirmed it.
    confirming: Option<bool>,
    busy: bool,
    profile: Option<Value>,
}

impl OfflinePlay {
    fn new(store: Arc<XboxStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            store,
            load: Load::Loading,
            confirming: None,
            busy: false,
            profile: None,
        };
        this.request(None, window, cx);
        let store = this.store.clone();
        let task = irori_ui::run(cx, async move { store.profile().await });
        cx.spawn(async move |this, cx| {
            if let Ok(profile) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.profile = Some(profile);
                    cx.notify();
                });
            }
        })
        .detach();
        this
    }

    /// Read (`set` = None) or change the designation.
    fn request(&mut self, set: Option<bool>, window: &mut Window, cx: &mut Context<Self>) {
        self.busy = true;
        self.confirming = None;
        cx.notify();
        let store = self.store.clone();
        let task = irori_ui::run(cx, async move { store.offline_pc(set).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                if set.is_some() {
                    match &result {
                        Ok(_) => notify_success(t("manage.xbox.offline.changed"), window, cx),
                        Err(e) => notify_error(t("manage.xbox.offline.failed"), e, window, cx),
                    }
                }
                this.load = match result {
                    Ok(value) => match Designation::from_json(&value) {
                        Some(d) => Load::Ready(d),
                        None => Load::Failed(t("manage.xbox.offline.unreadable")),
                    },
                    Err(e) => Load::Failed(format!("{e:#}").into()),
                };
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for OfflinePlay {
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        let _ = window;
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let success = theme.success;
        let warning = theme.warning;
        let danger = theme.danger;
        let radius = theme.radius;
        let hairline = hairline_color(cx);
        let inset_bg = theme
            .muted
            .opacity(if theme.mode.is_dark() { 0.45 } else { 0.60 });
        let success_fg = legible(
            success,
            &[theme.popover, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );
        let danger_fg = legible(danger, &[theme.popover, theme.secondary], TEXT_CONTRAST, cx);
        let warning_fg = legible(
            warning,
            &[theme.popover, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );

        let membership = self.profile.as_ref().map(|p| {
            let gamertag = p["gamertag"].as_str().unwrap_or_default().to_string();
            let active = p["subscription"]["status"] == "active";
            h_flex()
                .w_full()
                .items_center()
                .gap_3()
                .px_3p5()
                .py_2p5()
                .rounded(radius)
                .bg(inset_bg)
                .border_1()
                .border_color(hairline)
                .child(icon_halo(
                    IconName::GamepadDirectional,
                    if active { success } else { muted },
                    rems(2.0),
                    cx,
                ))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .when(!gamertag.is_empty(), |c| {
                            c.child(div().text_sm().font_semibold().truncate().child(gamertag))
                        })
                        .child(
                            div()
                                .text_xs()
                                .text_color(if active { success_fg } else { muted })
                                .child(if active {
                                    t("manage.xbox.game_pass.active")
                                } else {
                                    t("manage.xbox.game_pass.none")
                                }),
                        ),
                )
        });
        let body = match &self.load {
            Load::Loading => h_flex()
                .gap_2p5()
                .items_center()
                .px_3p5()
                .py_3()
                .rounded(radius)
                .bg(inset_bg)
                .border_1()
                .border_color(hairline)
                .text_sm()
                .text_color(muted)
                .child(Spinner::new().small())
                .child(t("manage.xbox.offline.checking"))
                .into_any_element(),
            Load::Failed(message) => h_flex()
                .items_start()
                .gap_2p5()
                .px_3()
                .py_2p5()
                .rounded(radius)
                .bg(danger.opacity(0.10))
                .border_1()
                .border_color(danger.opacity(0.32))
                .child(icon_halo(IconName::CircleX, danger, rems(1.5), cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(danger_fg)
                        .child(message.clone()),
                )
                .into_any_element(),
            Load::Ready(d) => {
                let state = if d.enabled {
                    t("manage.xbox.offline.enabled")
                } else {
                    t("manage.xbox.offline.disabled")
                };
                let limits = match (d.remaining, d.max, d.period_days) {
                    (Some(left), Some(max), Some(days)) => Some(t_args(
                        "manage.xbox.offline.limits",
                        &[
                            ("left", &left.to_string()),
                            ("max", &max.to_string()),
                            ("days", &days.to_string()),
                        ],
                    )),
                    _ => None,
                };
                let next = d
                    .next_change
                    .clone()
                    .filter(|_| !d.can_change())
                    .map(|date| {
                        let date = irori_ui::dates::localized_day(&date);
                        t_args("manage.xbox.offline.next_change", &[("date", &date)])
                    });
                let can_toggle = !self.busy && d.can_change();
                let current_enabled = d.enabled;
                v_flex()
                    .gap_2()
                    .px_3p5()
                    .py_3()
                    .rounded(radius)
                    .bg(inset_bg)
                    .border_1()
                    .border_color(hairline)
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1p5()
                                    .child(div().text_sm().font_medium().child(state))
                                    .child(info_tip(
                                        "xbox-offline-explain",
                                        t("manage.xbox.offline.explain"),
                                        cx,
                                    )),
                            )
                            .child(
                                Switch::new("xbox-offline-switch")
                                    .small()
                                    .checked(current_enabled)
                                    .disabled(!can_toggle)
                                    .on_click(cx.listener(move |this, _: &bool, _, cx| {
                                        let target = !current_enabled;
                                        this.confirming = if this.confirming == Some(target) {
                                            None
                                        } else {
                                            Some(target)
                                        };
                                        cx.notify();
                                    })),
                            ),
                    )
                    .children(limits.map(|l| div().text_xs().text_color(muted).child(l)))
                    .children(next.map(|n| div().text_xs().text_color(muted).child(n)))
                    .into_any_element()
            }
        };
        let confirm = self.confirming.map(|turn_on| {
            h_flex()
                .items_start()
                .gap_2p5()
                .px_3()
                .py_2p5()
                .rounded(radius)
                .bg(warning.opacity(0.10))
                .border_1()
                .border_color(warning.opacity(0.32))
                .child(icon_halo(IconName::TriangleAlert, warning, rems(1.5), cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(warning_fg)
                        .child(if turn_on {
                            t("manage.xbox.offline.confirm_on")
                        } else {
                            t("manage.xbox.offline.confirm_off")
                        }),
                )
        });
        let ready = match &self.load {
            Load::Ready(d) => Some(d.clone()),
            _ => None,
        };
        let mut footer = h_flex()
            .w_full()
            .items_center()
            .justify_end()
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(hairline)
            .child(
                Button::new("xbox-offline-close")
                    .small()
                    .outline()
                    .rounded_full()
                    .label(t("manage.xbox.offline.close"))
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            );
        if let Some(d) = ready {
            let turn_on = !d.enabled;
            let label = if turn_on {
                t("manage.xbox.offline.turn_on")
            } else {
                t("manage.xbox.offline.turn_off")
            };
            if self.confirming == Some(turn_on) {
                footer = footer.child(
                    Button::new("xbox-offline-confirm")
                        .small()
                        .rounded_full()
                        .with_variant(if turn_on {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Danger
                        })
                        .label(label)
                        .loading(self.busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.request(Some(turn_on), window, cx)
                        })),
                );
            } else {
                footer = footer.child(
                    Button::new("xbox-offline-change")
                        .small()
                        .outline()
                        .rounded_full()
                        .label(label)
                        .disabled(self.busy || !d.can_change())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.confirming = Some(turn_on);
                            cx.notify();
                        })),
                );
            }
        }
        v_flex()
            .gap_3p5()
            .children(membership)
            .child(body)
            .children(confirm)
            .child(footer)
    }
}
