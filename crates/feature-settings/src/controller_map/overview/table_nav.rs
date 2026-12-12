//! Navigation binding table for `Overview` (`Big Picture` and `Overlay open`).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_bigpicture::gamepad::bindings::{ButtonMap, REBINDABLE};
use irori_bigpicture::gamepad::{ControllerKind, GamepadInput, PadButton};
use irori_core::controller_prefs::ControllerPrefs;
use irori_ui::i18n::t;
use irori_ui::surface::hairline_color;

use crate::widgets::{CAPSULE_RADIUS, group_panel};

use super::super::{ButtonMapPanel, Job};

use super::*;

impl ButtonMapPanel {
    /// Unified `Action | Controller` table for `Big Picture` and `Overlay open`,
    /// listing only rebindable actions (non-rebindable `Guide` and `Move focus`
    /// stay on the SVG diagram callouts) and hover-synced with the diagram above.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_nav_table(
        &self,
        rows: &'static [NavBindingRow],
        prefs: &ControllerPrefs,
        map: &ButtonMap,
        actual: ControllerKind,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (fg, muted_fg, primary) = {
            let theme = cx.theme();
            (theme.foreground, theme.muted_foreground, theme.primary)
        };
        let border = hairline_color(cx);
        let rebound = !prefs.buttons.is_empty();
        let active_hover = self.resolved_overview_hover(rows, map, actual);

        let header = h_flex()
            .w_full()
            .px_4()
            .py_2p5()
            .gap_3()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .font_medium()
                    .text_color(muted_fg)
                    .child(t("settings.controller_map.overview.col_action")),
            )
            .when(rebound, |row| {
                row.child(
                    Button::new("overview-nav-reset")
                        .outline()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::RotateCcw)
                        .label(t("settings.controller_map.reset"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let next = ButtonMap::reset(&ButtonMapPanel::prefs(cx));
                            ButtonMapPanel::save(next, cx);
                            this.stop_editing(cx);
                        })),
                )
            })
            .child(
                div()
                    .w(rems(11.5))
                    .flex_shrink_0()
                    .text_xs()
                    .font_medium()
                    .text_color(muted_fg)
                    .child(t("settings.controller_map.overview.col_controller")),
            );

        let mut card = group_panel(cx)
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(header);

        for (ix, &row) in rows.iter().enumerate() {
            let Job::Input(input) = row.job else {
                continue;
            };
            let shortcut_id = HoveredShortcut::Nav(row.job);
            let row_hovered = active_hover == Some(shortcut_id);
            let current_btn = map.button_for(input, actual);
            let content = match current_btn {
                Some(btn) => h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(render_button_badge(btn, shown, cx))
                    .child(
                        div()
                            .text_xs()
                            .text_color(fg)
                            .child(shown.button_label(btn)),
                    )
                    .into_any_element(),
                None => div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child("-")
                    .into_any_element(),
            };
            let ctrl_el = Button::new(("overview-nav-btn", ix))
                .outline()
                .small()
                .rounded(CAPSULE_RADIUS)
                .dropdown_caret(true)
                .child(content)
                .dropdown_menu(move |mut menu, _, _| {
                    for btn in REBINDABLE {
                        menu = menu.item(
                            PopupMenuItem::new(shown.button_label(btn))
                                .checked(current_btn == Some(btn))
                                .on_click(move |_, window, cx| {
                                    assign_nav_button(input, btn, actual, window, cx);
                                }),
                        );
                    }
                    menu
                })
                .into_any_element();

            card = card.child(
                h_flex()
                    .id(("overview-nav-row", ix))
                    .debug_selector(move || format!("overview-nav-row-{ix}"))
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_3()
                    .items_center()
                    .border_t_1()
                    .border_color(border)
                    .when(row_hovered, |r| r.bg(primary.opacity(0.08)))
                    .on_hover(cx.listener(move |this, is_hovered: &bool, _, cx| {
                        let next = is_hovered.then_some(shortcut_id);
                        if this.hovered_shortcut != next {
                            this.hovered_shortcut = next;
                            if next.is_some() {
                                this.hovered_part = None;
                            }
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .font_medium()
                            .text_color(fg)
                            .child(t(row.label_key)),
                    )
                    .child(
                        h_flex()
                            .w(rems(11.5))
                            .flex_shrink_0()
                            .items_center()
                            .child(ctrl_el),
                    ),
            );
        }

        card.into_any_element()
    }
}

pub(super) fn assign_nav_button(
    input: GamepadInput,
    button: PadButton,
    actual: ControllerKind,
    window: &mut gpui_kit::Window,
    cx: &mut App,
) {
    let prefs = ButtonMapPanel::prefs(cx);
    match ButtonMap::assigning(&prefs, input, button, actual) {
        Some(next) => ButtonMapPanel::save(next, cx),
        None => window.push_notification(
            Notification::error(t("settings.controller_map.stranded"))
                .title(t("settings.controller_map.not_changed")),
            cx,
        ),
    }
}
