//! Shared connected-controller selector strip and hardware status helpers
//! for `Settings -> Controller` (`Overview`, `In-game remaps`, and `Test`).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Global, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, rems,
};
use irori_bigpicture::gamepad::bindings::ButtonMap;
use irori_bigpicture::gamepad::{self, Battery, ConnectionKind, ControllerInfo, ControllerKind};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, hairline_strong};
use irori_ui::{backend, models};

use crate::controller_map::sync_profile_files_async;
use crate::controller_map::wizard::{open_calibration_wizard, open_calibration_wizard_for_profile};
use crate::widgets::{
    CAPSULE_RADIUS, group_panel, label_with_tooltip, neutral_pill_tag, plain_tooltip,
    semantic_pill_tag,
};

/// Reactive selection of which connected controller is inspected/remapped across
/// the `Overview`, `In-game remaps`, `Test`, and `Overlay` sub-tabs.
#[derive(Default)]
pub(crate) struct SelectedController {
    /// Preferred `(slot_index, profile_key)` so two identical pads remain
    /// distinguishable while a single pad survives reconnects on another slot.
    selected: Option<(usize, String)>,
}

struct SelectedControllerHandle(Entity<SelectedController>);
impl Global for SelectedControllerHandle {}

/// Return (or lazily create) the app-wide selected-controller model so every
/// Controller sub-tab stays synchronized.
pub(crate) fn selected_controller_model(cx: &mut App) -> Entity<SelectedController> {
    if let Some(handle) = cx.try_global::<SelectedControllerHandle>() {
        return handle.0.clone();
    }
    let entity = cx.new(|_| SelectedController::default());
    cx.set_global(SelectedControllerHandle(entity.clone()));
    entity
}

/// Select the controller at `slot` with `profile_key` across all Controller tabs.
pub(crate) fn select_controller(slot: usize, profile_key: String, cx: &mut App) {
    let entity = selected_controller_model(cx);
    entity.update(cx, |state, cx| {
        let next = Some((slot, profile_key));
        if state.selected != next {
            state.selected = next;
            cx.notify();
        }
    });
}

/// Snapshot of currently connected controllers.
pub(crate) fn connected_controllers(cx: &App) -> Vec<ControllerInfo> {
    gamepad::model(cx)
        .map(|m| m.read(cx).controllers().to_vec())
        .unwrap_or_else(gamepad::controllers)
}

/// Resolve the active `(slot_index, &ControllerInfo)` from `controllers`,
/// honoring any explicit selection made in the shared controller strip before
/// falling back to the primary or first connected controller.
pub(crate) fn active_controller_from<'a>(
    controllers: &'a [ControllerInfo],
    cx: &App,
) -> Option<(usize, &'a ControllerInfo)> {
    if controllers.is_empty() {
        return None;
    }
    if let Some((slot, key)) = cx
        .try_global::<SelectedControllerHandle>()
        .and_then(|h| h.0.read(cx).selected.as_ref())
    {
        if let Some(pad) = controllers.get(*slot)
            && pad.identity().profile_key() == *key
        {
            return Some((*slot, pad));
        }
        if let Some((ix, pad)) = controllers
            .iter()
            .enumerate()
            .find(|(_, c)| c.identity().profile_key() == *key)
        {
            return Some((ix, pad));
        }
    }
    if let Some(primary) = gamepad::model(cx).and_then(|m| m.read(cx).primary().cloned()) {
        let primary_key = primary.identity().profile_key();
        if let Some((ix, pad)) = controllers
            .iter()
            .enumerate()
            .find(|(_, c)| c.identity().profile_key() == primary_key)
        {
            return Some((ix, pad));
        }
    }
    controllers.first().map(|c| (0, c))
}

/// Currently selected (or primary) connected controller, if any.
pub(crate) fn active_controller(cx: &App) -> Option<ControllerInfo> {
    let list = connected_controllers(cx);
    active_controller_from(&list, cx).map(|(_, pad)| pad.clone())
}

/// Display name of a controller family.
pub(crate) fn kind_label(kind: ControllerKind) -> &'static str {
    match kind {
        ControllerKind::Xbox => "Xbox",
        ControllerKind::PlayStation4 => "PlayStation 4",
        ControllerKind::PlayStation5 => "PlayStation 5",
        ControllerKind::Nintendo => "Nintendo",
        ControllerKind::SteamDeck => "Steam Deck",
        ControllerKind::Generic => "Generic",
    }
}

/// Display name of a controller family in the interface language.
pub(crate) fn kind_text(kind: ControllerKind) -> SharedString {
    match kind {
        ControllerKind::Generic => t("settings.controllers.kind_generic"),
        other => kind_label(other).into(),
    }
}

/// Text of the battery column; unknown shows nothing.
pub(crate) fn battery_text(battery: Battery) -> Option<SharedString> {
    match battery {
        Battery::Wired => Some(t("settings.controllers.battery.wired")),
        Battery::Discharging(level) => Some(format!("{level}%").into()),
        Battery::Charging(level) => Some(t_args(
            "settings.controllers.battery.charging",
            &[("level", &level.to_string())],
        )),
        Battery::Full => Some(t("settings.controllers.battery.full")),
        Battery::Unknown => None,
    }
}

/// Small SVG icon matching how a controller connects to the machine.
pub(crate) fn connection_icon(kind: ConnectionKind) -> Option<IconName> {
    match kind {
        ConnectionKind::Bluetooth => Some(IconName::Bluetooth),
        ConnectionKind::Wireless24GHz => Some(IconName::Radio),
        ConnectionKind::Wired => Some(IconName::Cable),
        ConnectionKind::Unknown => None,
    }
}

/// Translated tooltip text for a controller's connection transport.
pub(crate) fn connection_label(kind: ConnectionKind) -> Option<SharedString> {
    match kind {
        ConnectionKind::Bluetooth => Some(t("settings.controllers.connection.bluetooth")),
        ConnectionKind::Wireless24GHz => Some(t("settings.controllers.connection.wireless_24ghz")),
        ConnectionKind::Wired => Some(t("settings.controllers.connection.wired")),
        ConnectionKind::Unknown => None,
    }
}

/// Compact SVG-only badge showing Bluetooth, 2.4 GHz wireless, or USB cable,
/// with a wrapped plain-language tooltip describing the transport.
pub(crate) fn render_connection_badge(
    id: impl Into<ElementId>,
    kind: ConnectionKind,
    cx: &App,
) -> Option<AnyElement> {
    let icon = connection_icon(kind)?;
    let label = connection_label(kind)?;
    let theme = cx.theme();
    let hairline = hairline_color(cx);
    let (tint, border_tint, bg_tint) = match kind {
        ConnectionKind::Bluetooth => (
            legible(theme.primary, &[theme.secondary], ICON_CONTRAST, cx),
            theme.primary.opacity(0.35),
            theme.primary.opacity(0.10),
        ),
        ConnectionKind::Wireless24GHz => (
            legible(theme.success, &[theme.secondary], ICON_CONTRAST, cx),
            theme.success.opacity(0.35),
            theme.success.opacity(0.10),
        ),
        ConnectionKind::Wired => (theme.muted_foreground, hairline, theme.muted.opacity(0.65)),
        ConnectionKind::Unknown => return None,
    };
    Some(
        div()
            .id(id.into())
            .h_5()
            .px_1p5()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .rounded(CAPSULE_RADIUS)
            .bg(bg_tint)
            .border_1()
            .border_color(border_tint)
            .child(Icon::new(icon).xsmall().text_color(tint))
            .tooltip(move |window, cx| plain_tooltip(label.clone(), window, cx))
            .into_any_element(),
    )
}

/// Configuration for the shared compact connected-controller strip.
pub(crate) struct ControllerStripSpec {
    pub id_prefix: &'static str,
    /// When set, the `Remap` wizard saves into this named game profile.
    pub remap_profile_id: Option<String>,
    /// Optional extra controls row rendered inside the same top card below a
    /// hairline divider (e.g. `Buttons` and `Confirm` pickers on `Overview`).
    pub footer: Option<AnyElement>,
}

/// Callback invoked when the user clicks Refresh in the shared controller strip.
pub(crate) type RefreshCallback = std::rc::Rc<dyn Fn(&mut App)>;

/// Shared compact connected-controller strip (`P1`, `P2`, ..., battery,
/// connection badge, `Calibrated`, `Clear calibration`, `Remap`, `Refresh`).
pub(crate) fn render_controller_strip(
    controllers: &[ControllerInfo],
    spec: ControllerStripSpec,
    on_refresh: Option<RefreshCallback>,
    cx: &App,
) -> AnyElement {
    let (fg, muted_fg, danger, primary, success, secondary, bg) = {
        let theme = cx.theme();
        (
            theme.foreground,
            theme.muted_foreground,
            theme.danger,
            theme.primary,
            theme.success,
            theme.secondary,
            theme.background,
        )
    };
    let danger_fg = legible(danger, &[secondary], TEXT_CONTRAST, cx);
    let border = hairline_color(cx);
    let strong = hairline_strong(cx);
    let prefix = spec.id_prefix;

    let refresh_btn = on_refresh.map(|refresh_cb| {
        Button::new(ElementId::Name(format!("{prefix}-refresh").into()))
            .ghost()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::RefreshCw)
            .tooltip(t("settings.common.refresh"))
            .accessibility_label(t("settings.common.refresh"))
            .on_click(move |_, _, cx| refresh_cb(cx))
    });

    let active = active_controller_from(controllers, cx);
    let main_row: AnyElement = if let Some((slot_ix, pad)) = active {
        let prefs = models(cx).settings.read(cx).app.controller.clone();
        let map = ButtonMap::from_prefs(&prefs);
        let identity = pad.identity();
        let calibrated = map.has_calibration(&identity);
        let battery = battery_text(pad.battery);
        let low = pad.battery.is_low();
        let player = t_args(
            "settings.controllers.player_slot",
            &[("index", &(slot_ix + 1).to_string())],
        );
        let conn_badge = render_connection_badge(
            ElementId::Name(format!("{prefix}-conn").into()),
            pad.connection,
            cx,
        );
        let pad_for_remap = pad.clone();
        let profile_for_remap = spec.remap_profile_id;

        let clear_btn = calibrated.then(|| {
            let clear_id = identity;
            let clear_name = pad.name.clone();
            Button::new(ElementId::Name(format!("{prefix}-clear-cal").into()))
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .label(t("settings.controller_map.clear_calibration"))
                .on_click(move |_, window, cx| {
                    let cur = models(cx).settings.read(cx).app.controller.clone();
                    let next = ButtonMap::clearing_calibration(&cur, &clear_id);
                    sync_profile_files_async(next.clone(), cx);
                    backend(cx).settings.update_app(|s| s.controller = next);
                    window.push_notification(
                        Notification::info(t_args(
                            "settings.controller_map.wizard.cleared_toast",
                            &[("controller", clear_name.as_str())],
                        )),
                        cx,
                    );
                })
        });

        let remap_btn = Button::new(ElementId::Name(format!("{prefix}-remap").into()))
            .outline()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Gamepad2)
            .tooltip(t("settings.controller_map.remap_with_controller"))
            .label(t("settings.controllers.remap"))
            .on_click(move |_, window, cx| {
                if let Some(profile_id) = profile_for_remap.clone() {
                    open_calibration_wizard_for_profile(
                        pad_for_remap.clone(),
                        Some(profile_id),
                        window,
                        cx,
                    );
                } else {
                    open_calibration_wizard(pad_for_remap.clone(), window, cx);
                }
            });

        let info_cluster = h_flex()
            .flex_1()
            .min_w(rems(12.0))
            .gap_2()
            .flex_wrap()
            .items_center()
            .debug_selector(|| "overview-status-text".into())
            .child(div().size_2().flex_shrink_0().rounded_full().bg(success))
            .child(neutral_pill_tag(player, cx))
            .child(
                div()
                    .min_w_0()
                    .max_w(rems(20.0))
                    .truncate()
                    .text_sm()
                    .font_semibold()
                    .text_color(fg)
                    .child(pad.name.clone()),
            )
            .child(neutral_pill_tag(kind_text(pad.kind), cx))
            .children(conn_badge)
            .when_some(battery, |row, b| {
                row.child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_1()
                        .child(div().size_1p5().rounded_full().bg(if low {
                            danger
                        } else {
                            success
                        }))
                        .child(
                            div()
                                .text_xs()
                                .text_color(if low { danger_fg } else { muted_fg })
                                .child(b),
                        ),
                )
            })
            .when(calibrated, |row| {
                row.child(semantic_pill_tag(
                    t("settings.controllers.calibrated"),
                    primary,
                    cx,
                ))
            });

        h_flex()
            .w_full()
            .min_w_0()
            .px_3p5()
            .py_2p5()
            .gap_2p5()
            .flex_wrap()
            .items_center()
            .justify_between()
            .child(info_cluster)
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_1p5()
                    .flex_wrap()
                    .items_center()
                    .children(clear_btn)
                    .child(remap_btn)
                    .children(refresh_btn),
            )
            .into_any_element()
    } else {
        let no_pad_tip = t("settings.controller_map.overview.no_controller_desc");
        h_flex()
            .id(ElementId::Name(format!("{prefix}-empty").into()))
            .w_full()
            .min_w_0()
            .px_3p5()
            .py_2p5()
            .gap_2p5()
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2p5()
                    .items_center()
                    .debug_selector(|| "overview-status-text".into())
                    .child(
                        div()
                            .size_2()
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(muted_fg.opacity(0.55)),
                    )
                    .child(div().flex_1().min_w_0().child(label_with_tooltip(
                        t("settings.controller_map.overview.no_controller_title"),
                        Some((SharedString::new_static(prefix), no_pad_tip)),
                        muted_fg,
                    ))),
            )
            .children(refresh_btn)
            .into_any_element()
    };

    // Multi-controller selector strip shown only when 2+ controllers are plugged in.
    let selector_row = (controllers.len() > 1).then(|| {
        let active_ix = active.map(|(ix, _)| ix).unwrap_or(0);
        let active_bg = secondary.blend(fg.opacity(0.08));
        let count_tag = semantic_pill_tag(
            t_args(
                "settings.controllers.count_other",
                &[("count", &controllers.len().to_string())],
            ),
            success,
            cx,
        );
        let pills =
            controllers.iter().enumerate().fold(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1p5()
                    .flex_wrap()
                    .items_center(),
                |row, (ix, pad)| {
                    let selected = ix == active_ix;
                    let key = pad.identity().profile_key();
                    let player = t_args(
                        "settings.controllers.player_slot",
                        &[("index", &(ix + 1).to_string())],
                    );
                    let pill_id = format!("{prefix}-pad-{ix}");
                    row.child(
                        h_flex()
                            .id(ElementId::Name(pill_id.clone().into()))
                            .debug_selector(move || pill_id.clone())
                            .keyboard_focusable(cx)
                            .cursor_pointer()
                            .gap_1p5()
                            .px_2p5()
                            .py_1()
                            .max_w(rems(16.0))
                            .items_center()
                            .rounded(CAPSULE_RADIUS)
                            .bg(if selected {
                                active_bg
                            } else {
                                bg.opacity(0.45)
                            })
                            .border_1()
                            .border_color(if selected { strong } else { border })
                            .text_xs()
                            .when(selected, |d| d.font_semibold().text_color(fg))
                            .when(!selected, |d| d.font_medium().text_color(muted_fg))
                            .hover(move |s| s.text_color(fg))
                            .on_click(move |_, _, cx| {
                                select_controller(ix, key.clone(), cx);
                            })
                            .child(div().size_1p5().flex_shrink_0().rounded_full().bg(
                                if selected {
                                    success
                                } else {
                                    muted_fg.opacity(0.45)
                                },
                            ))
                            .child(div().flex_shrink_0().child(player))
                            .child(div().min_w_0().truncate().child(pad.name.clone())),
                    )
                },
            );
        h_flex()
            .w_full()
            .min_w_0()
            .px_3p5()
            .py_2()
            .gap_2()
            .flex_wrap()
            .items_center()
            .border_b_1()
            .border_color(border)
            .child(count_tag)
            .child(pills)
    });

    group_panel(cx)
        .min_w_0()
        .child(
            v_flex()
                .w_full()
                .min_w_0()
                .children(selector_row)
                .child(main_row)
                .when_some(spec.footer, |card, footer| {
                    card.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .border_t_1()
                            .border_color(border)
                            .child(footer),
                    )
                }),
        )
        .into_any_element()
}

/// Compact connected-controller strip panel hosted on `Settings -> Controller -> Test`.
/// Follows connections and multi-controller selection live.
pub(crate) struct ControllersPanel {
    controllers: Vec<ControllerInfo>,
    _subscriptions: Vec<Subscription>,
}

impl ControllersPanel {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let mut subscriptions = Vec::new();
        if let Some(model) = gamepad::model(cx) {
            subscriptions.push(cx.observe(&model, |this, _, cx| this.refresh(cx)));
        }
        let settings = models(cx).settings.clone();
        subscriptions.push(cx.observe(&settings, |_, _, cx| cx.notify()));
        let selected = selected_controller_model(cx);
        subscriptions.push(cx.observe(&selected, |_, _, cx| cx.notify()));
        Self {
            controllers: connected_controllers(cx),
            _subscriptions: subscriptions,
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.controllers = connected_controllers(cx);
        cx.notify();
    }
}

impl Render for ControllersPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let on_refresh = std::rc::Rc::new(move |cx: &mut App| {
            let _ = this.update(cx, |panel, cx| panel.refresh(cx));
        });
        render_controller_strip(
            &self.controllers,
            ControllerStripSpec {
                id_prefix: "test-controllers",
                remap_profile_id: None,
                footer: None,
            },
            Some(on_refresh),
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_labels() {
        crate::i18n::register();
        assert_eq!(kind_label(ControllerKind::PlayStation5), "PlayStation 5");
        assert_eq!(kind_label(ControllerKind::SteamDeck), "Steam Deck");
        assert_eq!(battery_text(Battery::Wired).as_deref(), Some("Wired"));
        assert_eq!(battery_text(Battery::Unknown), None);
        assert_eq!(
            battery_text(Battery::Discharging(15)).as_deref(),
            Some("15%")
        );
        assert_eq!(
            connection_icon(ConnectionKind::Bluetooth),
            Some(IconName::Bluetooth)
        );
        assert_eq!(
            connection_icon(ConnectionKind::Wireless24GHz),
            Some(IconName::Radio)
        );
        assert_eq!(
            connection_icon(ConnectionKind::Wired),
            Some(IconName::Cable)
        );
        assert_eq!(connection_icon(ConnectionKind::Unknown), None);
        assert_eq!(
            connection_label(ConnectionKind::Bluetooth).as_deref(),
            Some("Bluetooth")
        );
        assert_eq!(
            connection_label(ConnectionKind::Wireless24GHz).as_deref(),
            Some("2.4 GHz wireless")
        );
        assert_eq!(
            connection_label(ConnectionKind::Wired).as_deref(),
            Some("USB cable")
        );
        assert_eq!(connection_label(ConnectionKind::Unknown), None);
    }

    #[gpui_kit::test]
    fn multi_controller_selection_switches_and_falls_back(cx: &mut gpui_kit::TestAppContext) {
        let xbox =
            ControllerInfo::new("Xbox Pad", ControllerKind::Xbox, Some(0x045e), Some(0x0b12));
        let ps5 = ControllerInfo::new(
            "DualSense",
            ControllerKind::PlayStation5,
            Some(0x054c),
            Some(0x0ce6),
        );
        let list = vec![xbox.clone(), ps5.clone()];

        cx.update(|cx| {
            assert_eq!(
                active_controller_from(&list, cx).map(|(ix, c)| (ix, c.name.as_str())),
                Some((0, "Xbox Pad"))
            );
            select_controller(1, ps5.identity().profile_key(), cx);
            assert_eq!(
                active_controller_from(&list, cx).map(|(ix, c)| (ix, c.name.as_str())),
                Some((1, "DualSense"))
            );
            // If DualSense disconnects, selection falls back cleanly to remaining controller.
            let only_xbox = vec![xbox.clone()];
            assert_eq!(
                active_controller_from(&only_xbox, cx).map(|(ix, c)| (ix, c.name.as_str())),
                Some((0, "Xbox Pad"))
            );
            // Empty list returns None.
            assert!(active_controller_from(&[], cx).is_none());
        });
    }

    #[gpui_kit::test]
    fn multi_controller_selection_handles_identical_vid_pid_unplug(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let p1 = ControllerInfo::new("Xbox Pad", ControllerKind::Xbox, Some(0x045e), Some(0x0b12));
        let p2 = ControllerInfo::new("Xbox Pad", ControllerKind::Xbox, Some(0x045e), Some(0x0b12));
        let both = vec![p1.clone(), p2.clone()];

        cx.update(|cx| {
            // Two identical VID/PID pads stay distinguishable by slot index.
            select_controller(1, p2.identity().profile_key(), cx);
            assert_eq!(active_controller_from(&both, cx).map(|(ix, _)| ix), Some(1));

            // When slot 1 unplugs, selection falls back cleanly to slot 0.
            let one_left = vec![p1.clone()];
            assert_eq!(
                active_controller_from(&one_left, cx).map(|(ix, _)| ix),
                Some(0)
            );
        });
    }
}
