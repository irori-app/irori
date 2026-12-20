//! Shared connected-controller selector strip and hardware status helpers.

use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Icon, Sizable as _, Size, StyledExt as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Global, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, rems,
};
use irori_ui::components::{CapsuleBtnVariant, SectionCard};
use irori_ui::gamepad::bindings::ButtonMap;
use irori_ui::gamepad::{self, Battery, ConnectionKind, ControllerInfo, ControllerKind};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, legible};
use irori_ui::surface::hairline_strong;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::controller_map::{
    btn_ic, card_box, dot, row, row_between, sync_profile_files_async, txt_xs, wrap_row,
};
use crate::widgets::{
    CAPSULE_RADIUS, label_with_tooltip, neutral_pill_tag, plain_tooltip, semantic_pill_tag,
};

#[derive(Default)]
pub(crate) struct SelectedController {
    selected: Option<(usize, String)>,
}

struct SelectedControllerHandle(Entity<SelectedController>);
impl Global for SelectedControllerHandle {}

pub(crate) fn selected_controller_model(cx: &mut App) -> Entity<SelectedController> {
    if let Some(handle) = cx.try_global::<SelectedControllerHandle>() {
        return handle.0.clone();
    }
    let entity = cx.new(|_| SelectedController::default());
    cx.set_global(SelectedControllerHandle(entity.clone()));
    entity
}

pub(crate) fn select_controller(slot: usize, profile_key: String, cx: &mut App) {
    selected_controller_model(cx).update(cx, |state, cx| {
        let next = Some((slot, profile_key));
        if state.selected != next {
            state.selected = next;
            cx.notify();
        }
    });
}

pub(crate) fn connected_controllers(cx: &App) -> Vec<ControllerInfo> {
    gamepad::model(cx)
        .map(|m| m.read(cx).controllers().to_vec())
        .unwrap_or_else(gamepad::controllers)
}

fn find_by_key<'a>(list: &'a [ControllerInfo], key: &str) -> Option<(usize, &'a ControllerInfo)> {
    list.iter()
        .enumerate()
        .find(|(_, c)| c.identity().profile_key() == key)
}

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
        if let Some(found) = find_by_key(controllers, key) {
            return Some(found);
        }
    }
    if let Some(primary) = gamepad::model(cx).and_then(|m| m.read(cx).primary().cloned())
        && let Some(found) = find_by_key(controllers, &primary.identity().profile_key())
    {
        return Some(found);
    }
    controllers.first().map(|c| (0, c))
}

pub(crate) fn active_controller(cx: &App) -> Option<ControllerInfo> {
    let list = connected_controllers(cx);
    active_controller_from(&list, cx).map(|(_, pad)| pad.clone())
}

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

pub(crate) fn kind_text(kind: ControllerKind) -> SharedString {
    match kind {
        ControllerKind::Generic => t("settings.controllers.kind_generic"),
        other => kind_label(other).into(),
    }
}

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

pub(crate) fn connection_icon(kind: ConnectionKind) -> Option<IconName> {
    match kind {
        ConnectionKind::Bluetooth => Some(IconName::Bluetooth),
        ConnectionKind::Wireless24GHz => Some(IconName::Radio),
        ConnectionKind::Wired => Some(IconName::Cable),
        ConnectionKind::Unknown => None,
    }
}

pub(crate) fn connection_label(kind: ConnectionKind) -> Option<SharedString> {
    match kind {
        ConnectionKind::Bluetooth => Some(t("settings.controllers.connection.bluetooth")),
        ConnectionKind::Wireless24GHz => Some(t("settings.controllers.connection.wireless_24ghz")),
        ConnectionKind::Wired => Some(t("settings.controllers.connection.wired")),
        ConnectionKind::Unknown => None,
    }
}

pub(crate) fn render_connection_badge(
    id: impl Into<ElementId>,
    kind: ConnectionKind,
    cx: &App,
) -> Option<AnyElement> {
    let (icon, label) = (connection_icon(kind)?, connection_label(kind)?);
    let c = UiColors::of(cx);
    let (tint, bd, bg) = match kind {
        ConnectionKind::Bluetooth => (
            legible(c.primary, &[c.secondary], ICON_CONTRAST, cx),
            c.primary.opacity(0.35),
            c.primary.opacity(0.10),
        ),
        ConnectionKind::Wireless24GHz => (
            legible(c.success, &[c.secondary], ICON_CONTRAST, cx),
            c.success.opacity(0.35),
            c.success.opacity(0.10),
        ),
        ConnectionKind::Wired => (c.muted, c.hairline, c.muted_bg.opacity(0.65)),
        ConnectionKind::Unknown => return None,
    };
    Some(
        card_box(CAPSULE_RADIUS, bg, bd)
            .id(id.into())
            .h_5()
            .px_1p5()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .child(Icon::new(icon).xsmall().text_color(tint))
            .tooltip(move |w, cx| plain_tooltip(label.clone(), w, cx))
            .into_any_element(),
    )
}

pub(crate) struct ControllerStripSpec {
    pub id_prefix: &'static str,
    pub extra_action: Option<AnyElement>,
    pub footer: Option<AnyElement>,
}

pub(crate) type RefreshCallback = std::rc::Rc<dyn Fn(&mut App)>;

fn slot_label(ix: usize) -> SharedString {
    t_args(
        "settings.controllers.player_slot",
        &[("index", &(ix + 1).to_string())],
    )
}

fn render_pad_pill(
    prefix: &str,
    ix: usize,
    pad: &ControllerInfo,
    selected: bool,
    c: UiColors,
    strong: gpui_kit::Hsla,
    cx: &App,
) -> AnyElement {
    let (key, pill_id) = (pad.identity().profile_key(), format!("{prefix}-pad-{ix}"));
    let (bg, bd) = if selected {
        (c.secondary.blend(c.fg.opacity(0.08)), strong)
    } else {
        (c.bg.opacity(0.45), c.hairline)
    };
    card_box(CAPSULE_RADIUS, bg, bd)
        .id(ElementId::Name(pill_id.clone().into()))
        .debug_selector(move || pill_id.clone())
        .keyboard_focusable(cx)
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_1p5()
        .px_2p5()
        .py_1()
        .max_w(rems(16.0))
        .text_xs()
        .when(selected, |d| d.font_semibold().text_color(c.fg))
        .when(!selected, |d| d.font_medium().text_color(c.muted))
        .hover(move |s| s.text_color(c.fg))
        .on_click(move |_, _, cx| select_controller(ix, key.clone(), cx))
        .child(dot(
            0.375,
            if selected {
                c.success
            } else {
                c.muted.opacity(0.45)
            },
        ))
        .child(div().flex_shrink_0().child(slot_label(ix)))
        .child(div().min_w_0().truncate().child(pad.name.clone()))
        .into_any_element()
}

pub(crate) fn render_controller_strip(
    controllers: &[ControllerInfo],
    spec: ControllerStripSpec,
    on_refresh: Option<RefreshCallback>,
    cx: &App,
) -> AnyElement {
    let (c, strong, prefix) = (UiColors::of(cx), hairline_strong(cx), spec.id_prefix);
    let refresh_btn = on_refresh.map(|cb| {
        let mut btn = btn_ic(
            ElementId::Name(format!("{prefix}-refresh").into()),
            CapsuleBtnVariant::Ghost,
            Size::XSmall,
            IconName::RefreshCw,
            None,
            move |_, _, cx| cb(cx),
        );
        let tip = t("settings.common.refresh");
        btn.tooltip = Some(tip.clone());
        btn.a11y_label = Some(tip);
        btn
    });

    let steam_mode_badge = irori_core::platform::in_steam_gamepad_ui().then(|| {
        let tip = t("settings.controllers.steam_input_tip");
        div()
            .id(ElementId::Name(format!("{prefix}-steam-input").into()))
            .tooltip(move |w, cx| plain_tooltip(tip.clone(), w, cx))
            .child(semantic_pill_tag(
                t("settings.controllers.steam_input_active"),
                c.primary,
                cx,
            ))
    });

    let active = active_controller_from(controllers, cx);
    let main_row: AnyElement = if let Some((slot_ix, pad)) = active {
        let prefs = models(cx).settings.read(cx).app.controller.clone();
        let identity = pad.identity();
        let calibrated = ButtonMap::from_prefs(&prefs).has_calibration(&identity);
        let low = pad.battery.is_low();
        let clear_btn = calibrated.then(|| {
            let (clear_id, clear_name) = (identity, pad.name.clone());
            btn_ic(
                ElementId::Name(format!("{prefix}-clear-cal").into()),
                CapsuleBtnVariant::Ghost,
                Size::XSmall,
                IconName::RotateCcw,
                Some(t("settings.controller_map.clear_calibration")),
                move |_, window, cx| {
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
                },
            )
        });
        let battery_el = battery_text(pad.battery).map(|b| {
            row()
                .flex_shrink_0()
                .gap_1()
                .child(dot(0.375, if low { c.danger } else { c.success }))
                .child(txt_xs(b, if low { c.danger_fg } else { c.muted }))
        });
        let info =
            wrap_row()
                .flex_1()
                .min_w(rems(12.0))
                .gap_2()
                .debug_selector(|| "overview-status-text".into())
                .child(dot(0.5, c.success))
                .child(neutral_pill_tag(slot_label(slot_ix), cx))
                .child(
                    div()
                        .min_w_0()
                        .max_w(rems(20.0))
                        .truncate()
                        .text_sm()
                        .font_semibold()
                        .text_color(c.fg)
                        .child(pad.name.clone()),
                )
                .child(neutral_pill_tag(kind_text(pad.kind), cx))
                .children(render_connection_badge(
                    ElementId::Name(format!("{prefix}-conn").into()),
                    pad.connection,
                    cx,
                ))
                .children(battery_el)
                .children(calibrated.then(|| {
                    semantic_pill_tag(t("settings.controllers.calibrated"), c.primary, cx)
                }))
                .children(steam_mode_badge);
        let actions = wrap_row()
            .flex_shrink_0()
            .gap_1p5()
            .children(spec.extra_action)
            .children(clear_btn)
            .children(refresh_btn);
        row_between()
            .px_3p5()
            .py_2p5()
            .gap_2p5()
            .flex_wrap()
            .child(info)
            .child(actions)
            .into_any_element()
    } else {
        let label = label_with_tooltip(
            t("settings.controller_map.overview.no_controller_title"),
            Some((
                SharedString::new_static(prefix),
                t("settings.controller_map.overview.no_controller_desc"),
            )),
            c.muted,
        );
        let status = row()
            .flex_1()
            .min_w_0()
            .gap_2p5()
            .debug_selector(|| "overview-status-text".into())
            .child(dot(0.5, c.muted.opacity(0.55)))
            .child(div().flex_1().min_w_0().child(label))
            .children(steam_mode_badge);
        row_between()
            .id(ElementId::Name(format!("{prefix}-empty").into()))
            .px_3p5()
            .py_2p5()
            .gap_2p5()
            .child(status)
            .children(refresh_btn)
            .into_any_element()
    };

    let selector_row = (controllers.len() > 1).then(|| {
        let active_ix = active.map_or(0, |(ix, _)| ix);
        let count_tag = semantic_pill_tag(
            t_args(
                "settings.controllers.count_other",
                &[("count", &controllers.len().to_string())],
            ),
            c.success,
            cx,
        );
        let pills = wrap_row().flex_1().min_w_0().gap_1p5().children(
            controllers
                .iter()
                .enumerate()
                .map(|(ix, pad)| render_pad_pill(prefix, ix, pad, ix == active_ix, c, strong, cx)),
        );
        wrap_row()
            .w_full()
            .min_w_0()
            .px_3p5()
            .py_2()
            .gap_2()
            .child(count_tag)
            .child(pills)
            .into_any_element()
    });

    SectionCard::new()
        .opt_row(selector_row)
        .row(main_row)
        .opt_row(spec.footer)
        .into_any_element()
}

pub(crate) struct ControllersPanel {
    controllers: Vec<ControllerInfo>,
    _subscriptions: Vec<Subscription>,
}

impl ControllersPanel {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let mut subs = Vec::new();
        if let Some(model) = gamepad::model(cx) {
            subs.push(cx.observe(&model, |this, _, cx| this.refresh(cx)));
        }
        let (settings, selected) = (models(cx).settings.clone(), selected_controller_model(cx));
        subs.push(cx.observe(&settings, |_, _, cx| cx.notify()));
        subs.push(cx.observe(&selected, |_, _, cx| cx.notify()));
        Self {
            controllers: connected_controllers(cx),
            _subscriptions: subs,
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.controllers = connected_controllers(cx);
        cx.notify();
    }
}

impl Render for ControllersPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        render_controller_strip(
            &self.controllers,
            ControllerStripSpec {
                id_prefix: "test-controllers",
                extra_action: None,
                footer: None,
            },
            Some(std::rc::Rc::new(move |cx: &mut App| {
                let _ = this.update(cx, |panel, cx| panel.refresh(cx));
            })),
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
            let only_xbox = vec![xbox.clone()];
            assert_eq!(
                active_controller_from(&only_xbox, cx).map(|(ix, c)| (ix, c.name.as_str())),
                Some((0, "Xbox Pad"))
            );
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
            select_controller(1, p2.identity().profile_key(), cx);
            assert_eq!(active_controller_from(&both, cx).map(|(ix, _)| ix), Some(1));
            let one_left = vec![p1.clone()];
            assert_eq!(
                active_controller_from(&one_left, cx).map(|(ix, _)| ix),
                Some(0)
            );
        });
    }
}
