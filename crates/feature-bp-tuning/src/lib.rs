//! Big Picture Performance Studio, MangoHud customizer, System Hub sheets
//! (Display, Wi-Fi, Bluetooth, Compose & Send in-game OSK), and centered 10-foot
//! modal picker (`irori-bp-tuning`).
//!
//! Optional satellite crate mounted by `BigPictureView` via
//! `irori_ui_bigpicture::hooks::BpHooks` under the `feature-bp-tuning` feature.

#![forbid(unsafe_code)]

#[doc(hidden)]
pub mod desktop_appearance;
mod i18n;
#[doc(hidden)]
pub mod perf_studio;
#[doc(hidden)]
pub mod picker;
#[doc(hidden)]
pub mod prefixes;
#[doc(hidden)]
pub mod system_hub;

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    Task, Window, div, rems,
};
use irori_core::{GameId, GameInfo};
use irori_services::game_window::WindowRef;
use irori_settings_schema::GameSettings;
use irori_ui::gamepad::GamepadInput;
use irori_ui::i18n::t;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::hooks::{
    BpHost, BpTuningController, PagePerfSnapshot, SystemHubSnapshot, SystemSheet, register_hooks,
};
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::nav_sound::Cue;
use irori_ui_bigpicture::overlay_state::update_app_settings;
use irori_ui_bigpicture::row_helpers::bp_selectable_style;
use irori_ui_bigpicture::types::{
    Hint, OptionsTab, Overlay, PerfRow, PerfScope, PerfTab, PickerKind, RowControl,
    game_title_or_id,
};

/// Stateful GPUI entity owning Performance Studio, MangoHud customizer, System
/// Hub (Display/Wi-Fi/Bluetooth/Game OSK), and the 10-foot modal picker.
pub struct BpTuningView {
    pub(crate) host: BpHost,
    #[doc(hidden)]
    pub perf_studio: Option<perf_studio::PerfStudioState>,
    #[doc(hidden)]
    pub hud_customizer: Option<perf_studio::hud_customizer::HudCustomizerState>,
    #[doc(hidden)]
    pub system_hub: system_hub::SystemHubState,
    #[doc(hidden)]
    pub picker: Option<picker::PickerState>,
    #[doc(hidden)]
    pub prefixes: prefixes::BpPrefixState,
    _resume_task: Task<()>,
}

impl Render for BpTuningView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl BpTuningView {
    pub fn new(host: BpHost, cx: &mut Context<Self>) -> Self {
        Self {
            host,
            perf_studio: None,
            hud_customizer: None,
            system_hub: system_hub::SystemHubState::default(),
            picker: None,
            prefixes: prefixes::BpPrefixState::default(),
            _resume_task: Self::spawn_resume_task(cx),
        }
    }

    pub(crate) fn emit_cue(&self, cue: Cue, cx: &mut Context<Self>) {
        self.host.emit_cue(cue, cx);
    }

    pub(crate) fn set_overlay(&self, overlay: Option<Overlay>, cx: &mut Context<Self>) {
        self.host.set_overlay(overlay, cx);
    }

    pub(crate) fn current_overlay(&self, cx: &App) -> Option<Overlay> {
        self.host.current_overlay(cx)
    }

    pub(crate) fn refocus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.host.refocus(window, cx);
    }

    pub(crate) fn game_title_or_id(&self, id: &GameId, cx: &App) -> String {
        game_title_or_id(id, cx)
    }

    pub(crate) fn update_app_settings(
        &self,
        mutate: impl FnOnce(&mut irori_settings_schema::AppSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        update_app_settings(mutate, cx);
        self.host.notify(cx);
        cx.notify();
    }

    pub(crate) fn overlay_row(
        id: SharedString,
        icon: IconName,
        label: SharedString,
        (focused, danger, loading): (bool, bool, bool),
        c: Colors,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        bp_selectable_style(
            h_flex()
                .id(id)
                .role(Role::MenuItem)
                .aria_label(label.clone())
                .aria_selected(focused)
                .when(focused, |d| d.aria_active_descendant())
                .w_full()
                .h(rems(2.9))
                .px_4()
                .gap_3p5()
                .items_center()
                .rounded_full()
                .border_1()
                .cursor_pointer()
                .text_base(),
            focused,
            danger,
            c,
        )
        .child(Icon::new(icon))
        .child(div().flex_1().min_w_0().truncate().child(label))
        .when(loading, |d| d.child(Spinner::new()))
        .on_click(cx.listener(move |this, _, window, cx| {
            on_click(this, window, cx);
            this.refocus(window, cx);
        }))
        .into_any_element()
    }

    pub(crate) fn system_hub_snapshot(&self) -> SystemHubSnapshot {
        SystemHubSnapshot {
            uinput_status: self.system_hub.uinput_status.clone(),
            open_windows: self.system_hub.open_windows.clone(),
            confirm_close_window: self.system_hub.confirm_close_window.clone(),
            brightness_pct: self.system_hub.brightness,
            unlocking_keyring: self.system_hub.unlocking_keyring,
            wifi: self.system_hub.wifi.clone(),
            wifi_loaded: !self.system_hub.wifi_loading,
            bluetooth: self.system_hub.bluetooth.clone(),
            bluetooth_loaded: self.system_hub.bluetooth_loaded,
            displays: self.system_hub.displays.clone(),
            displays_loaded: !self.system_hub.displays_loading,
        }
    }

    fn page_perf_snapshot(&self, cx: &App) -> Option<PagePerfSnapshot> {
        let st = self.perf_studio.as_ref()?;
        let snap = self.perf_snapshot(cx);
        let rows = self.perf_studio_rows(cx);
        let conflicts = perf_studio::perf_conflicts(&snap, st);
        Some(PagePerfSnapshot {
            tab: st.tab,
            scope: st.scope.clone(),
            snap,
            rows,
            conflicts,
            steam_sync: st.steam_sync.clone(),
            steam_applying: st.busy_label.is_some(),
            optiscaler_installed: st.optiscaler_installed,
            optiscaler_enabled: st.optiscaler_enabled,
            optiscaler_version: st.optiscaler_version.clone(),
            optiscaler_unmanaged: st.optiscaler_unmanaged,
            optiscaler_anr_fg: st.optiscaler_anr_fg,
            has_active_downloads: st.busy_label.is_some(),
            busy_label: st.busy_label.clone(),
            status_msg: st.status_msg.clone(),
            rtss_running: st.rtss_status.running,
            rtss_installed: st.rtss_status.installed,
            rtss_status_desc: Some(perf_studio::rows::rtss_status_card_copy(&st.rtss_status).1),
            has_nvidia_gpu: st.has_nvidia_gpu,
            has_amd_gpu: st.frame_gen_status.has_amd_gpu,
            lsfg_vk_installed: st.frame_gen_status.lsfg_vk_installed,
            mako_installed: st.frame_gen_status.mako_installed,
        })
    }

    fn hints(&self, overlay: &Overlay, cx: &App) -> Option<Vec<Hint>> {
        use GamepadInput::*;
        let one = |input: GamepadInput, key: &str| (vec![input], t(key));
        let pair = |a: GamepadInput, b: GamepadInput, key: &str| (vec![a, b], t(key));
        let select = || one(Confirm, "bigpicture.hint.select");
        let back = || one(Back, "bigpicture.hint.back");
        let close = || one(Back, "bigpicture.hint.close");
        let cancel = || one(Back, "bigpicture.hint.cancel");
        let switch_tab = || pair(PrevPage, NextPage, "bigpicture.hint.switch_tab");

        match overlay {
            Overlay::PerfStudio => {
                if self.perf_studio.as_ref().is_some_and(|s| s.preview_only) {
                    return Some(vec![back()]);
                }
                let mut out = vec![select()];
                if self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.candidate_game.is_some())
                {
                    out.push(one(Search, "bigpicture.perf.scope"));
                }
                out.extend([switch_tab(), close()]);
                Some(out)
            }
            Overlay::HudCustomizer => Some(vec![
                select(),
                pair(PrevPage, NextPage, "bigpicture.perf.preset"),
                one(Alt, "bigpicture.perf.reset"),
                one(Back, "bigpicture.hint.done"),
            ]),
            Overlay::Picker => Some(match self.picker.as_ref().map(|p| &p.kind) {
                Some(PickerKind::Slider { .. }) => {
                    vec![
                        pair(Left, Right, "bigpicture.hint.change"),
                        select(),
                        cancel(),
                    ]
                }
                Some(PickerKind::RestoreConfirm { .. }) => vec![select(), cancel()],
                _ => vec![pair(Up, Down, "bigpicture.hint.choose"), select(), cancel()],
            }),
            Overlay::DisplaySheet => {
                let snap = self.host.read_snapshot(cx);
                let mut out = vec![select(), one(Alt, "bigpicture.bluetooth.refresh")];
                let show_end_session = (irori_core::platform::in_gamescope_session()
                    || self.system_hub.display_saved_next_session)
                    && snap
                        .power_actions
                        .contains(&irori_services::PowerAction::LogOut);
                if show_end_session {
                    out.push(one(Search, "bigpicture.menu.log_out"));
                }
                out.push(back());
                Some(out)
            }
            Overlay::WifiSheet => {
                if self.system_hub.wifi_prompt_ssid.is_some() {
                    return Some(vec![
                        select(),
                        one(Alt, "bigpicture.osk.backspace"),
                        one(Search, "bigpicture.osk.space"),
                        one(
                            Menu,
                            if self.system_hub.wifi_show_password {
                                "bigpicture.wifi.hide_password"
                            } else {
                                "bigpicture.wifi.show_password"
                            },
                        ),
                        cancel(),
                    ]);
                }
                if self.system_hub.confirm_forget_wifi.is_some() {
                    return Some(vec![one(Confirm, "bigpicture.wifi.forget"), cancel()]);
                }
                let nets = &self.system_hub.wifi.networks;
                let focused = nets.get(self.system_hub.sheet_ix.min(nets.len().saturating_sub(1)));
                let mut out = Vec::new();
                if let Some(net) = focused {
                    out.push(one(
                        Confirm,
                        if net.connected {
                            "bigpicture.wifi.disconnect"
                        } else {
                            "bigpicture.wifi.connect"
                        },
                    ));
                    if net.known {
                        out.push(one(Alt, "bigpicture.wifi.forget"));
                    }
                } else {
                    out.push(select());
                }
                out.push(one(NextPage, "bigpicture.wifi.scan"));
                out.push(one(
                    Search,
                    if self.system_hub.wifi.enabled {
                        "bigpicture.wifi.turn_off"
                    } else {
                        "bigpicture.wifi.turn_on"
                    },
                ));
                out.push(back());
                Some(out)
            }
            Overlay::BluetoothSheet => {
                if let Some(ref confirm) = self.system_hub.bt_confirm {
                    let key = match confirm {
                        system_hub::BtConfirm::Disconnect { .. } => {
                            "bigpicture.bluetooth.disconnect"
                        }
                        system_hub::BtConfirm::Remove { .. } => "bigpicture.bluetooth.remove",
                        system_hub::BtConfirm::TurnOff => "bigpicture.bluetooth.turn_off",
                    };
                    return Some(vec![one(Confirm, key), cancel()]);
                }
                let bt = &self.system_hub.bluetooth;
                let inline = bt.can_manage_inline;
                let total = bt.devices.len() + usize::from(!inline);
                let focused_dev = bt
                    .devices
                    .get(self.system_hub.sheet_ix.min(total.saturating_sub(1)));
                let confirm_key = match focused_dev {
                    Some(dev) if inline && dev.connected => "bigpicture.bluetooth.disconnect",
                    Some(dev) if inline && dev.paired => "bigpicture.bluetooth.connect",
                    Some(_) if inline => "bigpicture.bluetooth.pair",
                    _ => "bigpicture.hint.select",
                };
                let mut out = vec![one(Confirm, confirm_key)];
                if inline && focused_dev.is_some_and(|d| d.paired) {
                    out.push(one(Alt, "bigpicture.bluetooth.remove"));
                }
                out.push(one(
                    NextPage,
                    if !inline {
                        "bigpicture.bluetooth.refresh"
                    } else if self.system_hub.bt_scanning {
                        "bigpicture.bluetooth.stop_scan"
                    } else {
                        "bigpicture.bluetooth.scan"
                    },
                ));
                if inline {
                    out.push(one(
                        Search,
                        if bt.powered {
                            "bigpicture.bluetooth.turn_off"
                        } else {
                            "bigpicture.bluetooth.turn_on"
                        },
                    ));
                }
                out.push(back());
                Some(out)
            }
            Overlay::GameOsk => Some(vec![
                select(),
                one(Alt, "bigpicture.osk.backspace"),
                one(Search, "bigpicture.osk.space"),
                one(
                    Menu,
                    if self.system_hub.game_osk_press_enter {
                        "bigpicture.game_osk.press_enter_on"
                    } else {
                        "bigpicture.game_osk.press_enter_off"
                    },
                ),
                close(),
            ]),
            Overlay::Prefixes => Some(vec![
                pair(Up, Down, "bigpicture.hint.choose"),
                select(),
                back(),
            ]),
            _ => None,
        }
    }
}

struct BpTuningHandle(Entity<BpTuningView>);

/// Downcast a mounted [`BpTuningController`] back to its [`BpTuningView`] entity.
#[doc(hidden)]
pub fn entity(ctrl: &dyn BpTuningController) -> Option<Entity<BpTuningView>> {
    ctrl.as_any()
        .downcast_ref::<BpTuningHandle>()
        .map(|h| h.0.clone())
}

impl BpTuningController for BpTuningHandle {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn open_perf_studio(
        &self,
        tab: PerfTab,
        explicit_game: Option<(GameId, String)>,
        cx: &mut App,
    ) {
        self.0.update(cx, |this, cx| match explicit_game {
            Some(game) => this.open_perf_studio_inner(tab, Some(game), cx),
            None => this.open_perf_studio(tab, cx),
        });
    }

    fn ensure_page_perf_studio(&self, id: GameId, title: String, tab: PerfTab, cx: &mut App) {
        self.0.update(cx, |this, cx| {
            let scope = PerfScope::Game(id.clone(), title.clone());
            if let Some(st) = this.perf_studio.as_mut()
                && st.scope.game_id() == Some(&id)
            {
                st.tab = tab;
                st.status_msg = None;
                cx.notify();
                return;
            }
            this.spawn_perf_studio_state(tab, scope, Some((id.clone(), title)), Some(id), cx);
        });
    }

    fn clear_perf_studio(&self, cx: &mut App) {
        self.0.update(cx, |this, _| {
            this.perf_studio = None;
        });
    }

    fn take_pending_toast(&self, cx: &mut App) -> Option<(SharedString, bool)> {
        self.0.update(cx, |this, _| {
            this.perf_studio
                .as_mut()
                .and_then(|st| st.pending_toast.take())
        })
    }

    fn has_mangohud_bin(&self) -> bool {
        perf_studio::has_mangohud_bin()
    }

    fn perf_tab(&self, cx: &App) -> Option<PerfTab> {
        self.0.read(cx).perf_studio.as_ref().map(|p| p.tab)
    }

    fn page_perf_snapshot(&self, cx: &App) -> Option<PagePerfSnapshot> {
        self.0.read(cx).page_perf_snapshot(cx)
    }

    fn options_perf_rows(&self, tab: OptionsTab, game: &GameInfo, cx: &App) -> Vec<PerfRow> {
        self.0.read(cx).options_perf_rows(tab, game, cx)
    }

    fn page_perf_row_meta(
        &self,
        row: &PerfRow,
        cx: &App,
    ) -> Option<(SharedString, RowControl, bool)> {
        let this = self.0.read(cx);
        let st = this.perf_studio.as_ref()?;
        let snap = this.perf_snapshot(cx);
        let (label, ctrl) = this.perf_row_meta(row, &snap);
        let busy = match row {
            PerfRow::ShaderPack(pack) => st.busy_pack == Some(*pack),
            PerfRow::OptiInstall => st.opti_busy,
            PerfRow::FgInstall(kind) => st.busy_fg == Some(*kind),
            PerfRow::RtssStatus | PerfRow::SteamApply => st.busy_label.is_some(),
            _ => false,
        };
        Some((label, ctrl, busy))
    }

    fn activate_perf_row(&self, row: PerfRow, cx: &mut App) {
        self.0
            .update(cx, |this, cx| this.activate_perf_studio_row(row, cx));
    }

    fn step_perf_row(&self, row: PerfRow, delta: isize, cx: &mut App) {
        self.0
            .update(cx, |this, cx| this.perf_studio_apply_row(row, delta, cx));
    }

    fn reset_options_perf_tab(&self, tab: OptionsTab, cx: &mut App) {
        self.0
            .update(cx, |this, cx| this.reset_options_perf_tab(tab, cx));
    }

    fn copy_steam_launch_options(&self, cx: &mut App) {
        self.0
            .update(cx, |this, cx| this.copy_steam_launch_options(cx));
    }

    fn trigger_perf_steam_apply(&self, close_steam: bool, cx: &mut App) {
        self.0.update(cx, |this, cx| {
            this.trigger_perf_steam_apply(close_steam, cx)
        });
    }

    fn restart_game_for_perf(&self, cx: &mut App) {
        self.0
            .update(cx, |this, cx| this.perf_studio_restart_game(cx));
    }

    fn effective_game_settings(&self, id: &GameId, cx: &App) -> Option<GameSettings> {
        self.0
            .read(cx)
            .perf_studio
            .as_ref()
            .filter(|st| st.scope.game_id() == Some(id))
            .and_then(|st| st.game_settings.clone())
    }

    fn sync_mutated_game_settings(&self, id: &GameId, gs: &GameSettings, cx: &mut App) {
        self.0.update(cx, |this, cx| {
            if let Some(st) = this.perf_studio.as_mut()
                && st.scope.game_id() == Some(id)
            {
                st.game_settings = Some(gs.clone());
                this.recompute_steam_sync_status(cx);
                cx.notify();
            }
        });
    }

    fn perf_studio_input(&self, input: GamepadInput, window: &mut Window, cx: &mut App) {
        self.0
            .update(cx, |this, cx| this.perf_studio_input(input, window, cx));
    }

    fn render_perf_studio(
        &self,
        c: Colors,
        m: Metrics,
        hz: Option<u32>,
        cx: &mut App,
    ) -> AnyElement {
        self.0
            .update(cx, |this, cx| this.render_perf_studio(c, m, hz, cx))
    }

    fn open_hud_customizer(&self, cx: &mut App) {
        self.0.update(cx, |this, cx| this.open_hud_customizer(cx));
    }

    fn clear_hud_customizer(&self, cx: &mut App) {
        self.0.update(cx, |this, _| {
            this.hud_customizer = None;
        });
    }

    fn hud_customizer_input(&self, input: GamepadInput, cx: &mut App) {
        self.0
            .update(cx, |this, cx| this.hud_customizer_input(input, cx));
    }

    fn render_hud_customizer(&self, c: Colors, m: Metrics, cx: &mut App) -> AnyElement {
        self.0
            .update(cx, |this, cx| this.render_hud_customizer(c, m, cx))
    }

    fn refresh_system_hub(&self, cx: &mut App) {
        self.0.update(cx, |this, cx| this.refresh_system_hub(cx));
    }

    fn refresh_open_windows(&self, cx: &mut App) {
        self.0.update(cx, |this, cx| this.refresh_open_windows(cx));
    }

    fn system_hub_snapshot(&self, cx: &App) -> SystemHubSnapshot {
        self.0.read(cx).system_hub_snapshot()
    }

    fn set_confirm_close_window(&self, id: Option<WindowRef>, cx: &mut App) {
        self.0.update(cx, |this, cx| {
            this.system_hub.confirm_close_window = id;
            cx.notify();
        });
    }

    fn focus_open_window(&self, id: WindowRef, cx: &mut App) {
        self.0.update(cx, |this, cx| this.focus_open_window(id, cx));
    }

    fn close_open_window(&self, id: WindowRef, cx: &mut App) {
        self.0.update(cx, |this, cx| this.close_open_window(id, cx));
    }

    fn unlock_keyring(&self, window: &mut Window, cx: &mut App) {
        self.0
            .update(cx, |this, cx| this.unlock_keyring(window, cx));
    }

    fn configure_dsu_emulators(&self, window: &mut Window, cx: &mut App) {
        self.0
            .update(cx, |this, cx| this.configure_dsu_emulators(window, cx));
    }

    fn step_brightness(&self, delta: i8, window: &mut Window, cx: &mut App) {
        self.0.update(cx, |this, cx| {
            this.step_brightness(delta as isize, window, cx)
        });
    }

    fn open_system_sheet(&self, sheet: SystemSheet, cx: &mut App) {
        self.0.update(cx, |this, cx| match sheet {
            SystemSheet::Display => this.open_display_sheet(cx),
            SystemSheet::Wifi => this.open_wifi_sheet(cx),
            SystemSheet::Bluetooth => this.open_bluetooth_sheet(cx),
            SystemSheet::GameOsk => this.open_game_osk_modal(cx),
            SystemSheet::Prefixes => this.open_prefixes_sheet(cx),
        });
    }

    fn stop_bluetooth_discovery(&self, cx: &mut App) {
        self.0
            .update(cx, |this, cx| this.stop_bluetooth_discovery(cx));
    }

    fn revert_unconfirmed_display_mode(&self, cx: &mut App) {
        self.0.update(cx, |this, cx| {
            this.system_hub.revert_unconfirmed_display_mode(cx);
        });
    }

    fn clear_wifi_prompt(&self, cx: &mut App) {
        self.0.update(cx, |this, _| {
            this.system_hub.clear_wifi_prompt();
        });
    }

    fn cleanup_on_release(&self, cx: &mut App) {
        self.0.update(cx, |this, cx| {
            this.system_hub.revert_unconfirmed_display_mode(cx);
            if this.system_hub.bt_scanning {
                this.system_hub.bt_scanning = false;
                let b = irori_ui::backend(cx);
                irori_ui::run(cx, async move { b.hw.bluetooth_set_discovery(false).await })
                    .detach();
            }
            this.system_hub.clear_wifi_prompt();
        });
    }

    fn system_sheet_input(
        &self,
        sheet: SystemSheet,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.update(cx, |this, cx| match sheet {
            SystemSheet::Display => this.display_sheet_input(input, window, cx),
            SystemSheet::Wifi => this.wifi_sheet_input(input, window, cx),
            SystemSheet::Bluetooth => this.bluetooth_sheet_input(input, window, cx),
            SystemSheet::GameOsk => this.game_osk_input(input, window, cx),
            SystemSheet::Prefixes => this.prefixes_sheet_input(input, window, cx),
        });
    }

    fn render_system_sheet(
        &self,
        sheet: SystemSheet,
        c: Colors,
        m: Metrics,
        cx: &mut App,
    ) -> AnyElement {
        self.0.update(cx, |this, cx| match sheet {
            SystemSheet::Display => this.render_display_sheet(c, m, cx),
            SystemSheet::Wifi => this.render_wifi_sheet(c, m, cx),
            SystemSheet::Bluetooth => this.render_bluetooth_sheet(c, m, cx),
            SystemSheet::GameOsk => this.render_game_osk_modal(c, m, cx),
            SystemSheet::Prefixes => this.render_prefixes_sheet(c, m, cx),
        })
    }

    fn open_picker(&self, kind: PickerKind, cx: &mut App) {
        self.0.update(cx, |this, cx| this.open_picker(kind, cx));
    }

    fn close_picker(&self, cx: &mut App) {
        self.0.update(cx, |this, cx| this.close_picker(cx));
    }

    fn clear_picker(&self, cx: &mut App) {
        self.0.update(cx, |this, _| {
            this.picker = None;
        });
    }

    fn picker_ix(&self, cx: &App) -> Option<usize> {
        self.0.read(cx).picker.as_ref().map(|p| p.ix)
    }

    fn picker_input(&self, input: GamepadInput, window: &mut Window, cx: &mut App) {
        self.0
            .update(cx, |this, cx| this.picker_input(input, window, cx));
    }

    fn render_picker(&self, c: Colors, m: Metrics, cx: &mut App) -> AnyElement {
        self.0.update(cx, |this, cx| this.render_picker(c, m, cx))
    }

    fn hints(&self, overlay: &Overlay, cx: &App) -> Option<Vec<Hint>> {
        self.0.read(cx).hints(overlay, cx)
    }
}

pub use i18n::CATALOGS;

/// Register the [`BpTuningView`] factory with `irori_ui_bigpicture::hooks`
/// and the Desktop Big Picture appearance controls with `irori_ui::hooks`.
pub fn init(cx: &mut App) {
    i18n::register();
    irori_ui::hooks::set_bp_appearance_field(Rc::new(desktop_appearance::render_field), cx);
    register_hooks(
        |hooks| {
            hooks.tuning = Some(Rc::new(|host, _window, cx| {
                let entity = cx.new(|cx| BpTuningView::new(host, cx));
                Box::new(BpTuningHandle(entity))
            }));
        },
        cx,
    );
}
