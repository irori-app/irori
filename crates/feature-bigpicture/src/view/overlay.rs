//! What opens above everything: the quick menu, a sheet sliding in from the
//! right, and the question before uninstalling a game.

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::fade_in;

use super::row_helpers::{bp_centered_overlay, bp_muted, bp_selectable_style};
use super::tab_rail::{bp_modal_backdrop, bp_sheet_box};
use super::{BigPictureView, Colors, Overlay};
use crate::layout::Metrics;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::hooks::SystemSheet;

/// Step a clamped vertical list index on `Up` / `Down`.
pub(super) fn step_index(ix: usize, len: usize, input: GamepadInput) -> Option<usize> {
    let last = len.saturating_sub(1);
    let cur = ix.min(last);
    match input {
        GamepadInput::Up => Some(cur.saturating_sub(1)),
        GamepadInput::Down => Some((cur + 1).min(last)),
        _ => None,
    }
}

impl BigPictureView {
    pub(super) fn simple_row(
        id: SharedString,
        icon: IconName,
        label: SharedString,
        focused: bool,
        c: Colors,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        Self::overlay_row(id, icon, label, focused, false, false, c, on_click, cx)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "internal helper takes explicit parameters matching its call site"
    )]
    pub(crate) fn overlay_row(
        id: SharedString,
        icon: IconName,
        label: SharedString,
        focused: bool,
        danger: bool,
        loading: bool,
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
                .min_h(rems(2.9))
                .py_2()
                .px_4()
                .gap_3p5()
                .items_center()
                .rounded(rems(0.8))
                .border_1()
                .cursor_pointer()
                .text_base(),
            focused,
            danger,
            c,
        )
        .child(Icon::new(icon))
        .child(div().flex_1().min_w_0().line_clamp(2).child(label))
        .when(loading, |d| d.child(Spinner::new()))
        .on_click(cx.listener(move |this, _, window, cx| {
            on_click(this, window, cx);
            this.focus.focus(window, cx);
        }))
        .into_any_element()
    }

    /// Two-button Cancel (choice 0) + destructive Confirm (choice 1) footer row.
    pub(super) fn confirm_buttons(
        id: &'static str,
        (confirm, icon, loading): (SharedString, IconName, bool),
        choice: usize,
        c: Colors,
        on_confirm: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        h_flex()
            .gap_3()
            .child(div().flex_1().child(Self::simple_row(
                format!("{id}-cancel").into(),
                IconName::X,
                t("bigpicture.uninstall.cancel"),
                choice == 0,
                c,
                |this, _, cx| {
                    this.overlay = None;
                    cx.notify();
                },
                cx,
            )))
            .child(div().flex_1().child(Self::overlay_row(
                format!("{id}-confirm").into(),
                icon,
                confirm,
                choice == 1,
                true,
                loading,
                c,
                on_confirm,
                cx,
            )))
            .into_any_element()
    }

    /// A question before a destructive command: Cancel (choice 0) or the
    /// command (choice 1), centred over a scrim.
    #[allow(
        clippy::too_many_arguments,
        reason = "internal helper takes explicit parameters matching its call site"
    )]
    fn confirm_dialog(
        id: &'static str,
        title: SharedString,
        description: SharedString,
        action: (SharedString, IconName, bool),
        choice: usize,
        c: Colors,
        m: Metrics,
        on_confirm: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dialog = bp_sheet_box(
            id,
            Role::AlertDialog,
            title.clone(),
            36.,
            m.width - 2.0 * m.gutter,
            c,
        )
        .p_6()
        .gap_5()
        .child(
            v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .items_center()
                        .gap_3()
                        .child(Icon::new(IconName::TriangleAlert).text_color(c.muted_foreground))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .text_2xl()
                                .font_bold()
                                .line_clamp(2)
                                .child(title),
                        ),
                )
                .child(
                    div()
                        .text_lg()
                        .text_color(c.muted_foreground)
                        .child(description),
                ),
        )
        .child(Self::confirm_buttons(id, action, choice, c, on_confirm, cx));
        bp_modal_backdrop(0.0, fade_in(SharedString::from(format!("{id}-in")), dialog))
    }

    pub(super) fn render_overlay(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let overlay = self.overlay.clone()?;
        let scrim_alpha = if self.appearance_preview_open() {
            // Keep the click shield but show the unmodified game, artwork and palette.
            0.0
        } else if matches!(overlay, Overlay::Menu { .. }) {
            if c.hearth { 0.36 } else { 0.15 }
        } else {
            0.6
        };
        let scrim = div()
            .id("bp-scrim")
            .absolute()
            .inset_0()
            .when(self.appearance_preview_open(), |d| d.bottom(rems(m.hints)))
            .bg(c.background.opacity(scrim_alpha))
            .on_click(cx.listener(|this, _, _, cx| {
                if matches!(this.overlay, Some(Overlay::Picker)) {
                    this.close_picker(cx);
                    return;
                }
                this.dismiss_transient_overlays(cx);
            }));
        let _bridge_guard = self.enter_bridge_read(cx);
        let panel = match overlay {
            Overlay::Menu { ix } => self
                .quick_access
                .as_ref()
                .map(|qa| qa.render(ix, c, m, cx))
                .unwrap_or_else(|| div().into_any_element()),
            Overlay::InstallSheet { ix } => self.render_install_sheet(ix, c, m, cx),
            Overlay::ManageGame { id, ix } => self.render_manage_sheet(id, ix, c, m, cx),
            Overlay::FilePicker => self.render_file_picker(c, m, cx),
            Overlay::TransferSheet => self
                .store
                .as_ref()
                .map(|s| s.render_transfer_sheet(c, m, cx))
                .unwrap_or_else(|| div().into_any_element()),
            Overlay::ModStore => self
                .store
                .as_ref()
                .map(|s| s.render_mod_store(c, m, cx))
                .unwrap_or_else(|| div().into_any_element()),
            Overlay::MediaActivity => self
                .store
                .as_ref()
                .map(|s| s.render_media_activity(c, m, cx))
                .unwrap_or_else(|| div().into_any_element()),
            Overlay::PerfStudio => self
                .tuning
                .as_ref()
                .map(|t| t.render_perf_studio(c, m, cx))
                .unwrap_or_else(|| div().into_any_element()),
            Overlay::HudCustomizer => self
                .tuning
                .as_ref()
                .map(|t| t.render_hud_customizer(c, m, cx))
                .unwrap_or_else(|| div().into_any_element()),
            Overlay::Picker => self
                .tuning
                .as_ref()
                .map(|t| t.render_picker(c, m, cx))
                .unwrap_or_else(|| div().into_any_element()),
            Overlay::Uninstall { id, choice } => self.render_uninstall_sheet(id, choice, c, m, cx),
            Overlay::PowerMenu { ix } => self.render_power_menu(ix, c, m, cx),
            Overlay::DisplaySheet => self
                .tuning
                .as_ref()
                .map(|t| t.render_system_sheet(SystemSheet::Display, c, m, cx))
                .unwrap_or_else(|| div().into_any_element()),
            Overlay::WifiSheet => self
                .tuning
                .as_ref()
                .map(|t| t.render_system_sheet(SystemSheet::Wifi, c, m, cx))
                .unwrap_or_else(|| div().into_any_element()),
            Overlay::BluetoothSheet => self
                .tuning
                .as_ref()
                .map(|t| t.render_system_sheet(SystemSheet::Bluetooth, c, m, cx))
                .unwrap_or_else(|| div().into_any_element()),
            Overlay::GameOsk => self
                .tuning
                .as_ref()
                .map(|t| t.render_system_sheet(SystemSheet::GameOsk, c, m, cx))
                .unwrap_or_else(|| div().into_any_element()),
            Overlay::Prefixes => self
                .tuning
                .as_ref()
                .map(|t| t.render_system_sheet(SystemSheet::Prefixes, c, m, cx))
                .unwrap_or_else(|| div().into_any_element()),
            Overlay::Power { action, choice } => Self::confirm_dialog(
                "bp-power",
                super::system::power_title(action),
                self.power_description(action, cx),
                (
                    t(crate::model::power_label(action)),
                    crate::model::MenuItem::Power(action).icon(),
                    self.power_pending == Some(action),
                ),
                choice,
                c,
                m,
                move |this, window, cx| this.power(action, window, cx),
                cx,
            ),
            Overlay::DeleteTheme { id, choice } => {
                let name = self
                    .look
                    .user
                    .iter()
                    .find(|u| u.id == id)
                    .map_or_else(|| id.clone(), |u| u.theme.name.clone());
                Self::confirm_dialog(
                    "bp-delete-theme",
                    t_args("bigpicture.editor.delete_title", &[("name", name.as_str())]),
                    t("bigpicture.editor.delete_description"),
                    (t("bigpicture.editor.delete"), IconName::Trash, false),
                    choice,
                    c,
                    m,
                    move |this, window, cx| {
                        this.overlay = None;
                        this.delete_theme(id.clone(), window, cx);
                    },
                    cx,
                )
            }
            Overlay::ChooseExecutable {
                id,
                title,
                candidates,
                loading,
                ix,
                retry_verbose,
            } => self.render_choose_executable(
                (id, title, &candidates, loading, ix, retry_verbose),
                c,
                m,
                cx,
            ),
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .size_full()
                .child(fade_in("bp-scrim-in", scrim))
                .child(panel)
                .into_any_element(),
        )
    }

    fn render_choose_executable(
        &self,
        (id, title, candidates, loading, ix, retry_verbose): (
            irori_core::GameId,
            String,
            &[irori_core::ExecutableCandidate],
            bool,
            usize,
            Option<bool>,
        ),
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = 44.0_f32.min(m.width * 0.9);
        let focused = ix.min(candidates.len().saturating_sub(1));
        let body: AnyElement = if loading || candidates.is_empty() {
            bp_muted(
                t(if loading {
                    "bigpicture.exe_picker.scanning"
                } else {
                    "bigpicture.exe_picker.empty"
                }),
                c,
            )
            .py_3()
            .into_any_element()
        } else {
            v_flex()
                .id("bp-exe-candidates")
                .gap_2()
                .max_h(rems(22.))
                .overflow_y_scroll()
                .children(candidates.iter().enumerate().map(|(i, cand)| {
                    let (rel, game_id) = (cand.rel_string(), id.clone());
                    let rel_click = rel.clone();
                    Self::simple_row(
                        format!("bp-exe-cand-{i}").into(),
                        IconName::AppWindow,
                        rel.into(),
                        i == focused,
                        c,
                        move |this, window, cx| {
                            this.overlay = None;
                            this.pick_executable(
                                game_id.clone(),
                                Some(rel_click.clone()),
                                retry_verbose,
                                window,
                                cx,
                            );
                        },
                        cx,
                    )
                }))
                .into_any_element()
        };
        let dialog = bp_sheet_box(
            "bp-choose-executable",
            Role::Dialog,
            t("bigpicture.exe_picker.title"),
            width,
            width,
            c,
        )
        .p_6()
        .gap_3()
        .rounded_xl()
        .child(
            div()
                .text_2xl()
                .font_extrabold()
                .child(t("bigpicture.exe_picker.title")),
        )
        .child(bp_muted(
            t_args(
                "bigpicture.exe_picker.subtitle",
                &[("title", title.as_str())],
            ),
            c,
        ))
        .child(body);
        bp_centered_overlay("bp-choose-executable-in", dialog.into_any_element())
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "internal helper takes explicit parameters matching its call site"
    )]
    pub(super) fn handle_exe_picker_input(
        &mut self,
        input: GamepadInput,
        id: irori_core::GameId,
        title: String,
        candidates: Vec<irori_core::ExecutableCandidate>,
        loading: bool,
        ix: usize,
        retry_verbose: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match input {
            GamepadInput::Confirm | GamepadInput::Alt if !loading => {
                self.overlay = None;
                if let Some(cand) = candidates.get(ix) {
                    self.pick_executable(id, Some(cand.rel_string()), retry_verbose, window, cx);
                }
            }
            GamepadInput::Back | GamepadInput::Menu => self.overlay = None,
            _ => {
                let next_ix = if !loading && !candidates.is_empty() {
                    step_index(ix, candidates.len(), input).unwrap_or(ix)
                } else {
                    ix
                };
                self.overlay = Some(Overlay::ChooseExecutable {
                    id,
                    title,
                    candidates,
                    loading,
                    ix: next_ix,
                    retry_verbose,
                });
            }
        }
    }
}
