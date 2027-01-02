//! Session title, active game, tab rail, device details and controller hints.
use super::rows::RowAccessory;
use super::{DrawerPane, DrawerRow, DrawerTab, OverlayDrawerView};
use crate::gamepad::GamepadInput;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_ui::i18n::t;
use irori_ui_bigpicture::{
    Colors,
    glyphs::glyph,
    row_helpers::{bp_art_box, bp_dot, bp_h_box, bp_tint},
};

impl OverlayDrawerView {
    pub(super) fn render_header(
        &self,
        pane: DrawerPane,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        h_flex()
            .w_full()
            .flex_shrink_0()
            .h(rems(2.35))
            .gap_2()
            .when(!pane.is_root(), |d| {
                d.child(
                    h_flex()
                        .id("overlay-drawer-back")
                        .cursor_pointer()
                        .size(rems(2.0))
                        .justify_center()
                        .rounded_full()
                        .hover(|s| s.bg(c.foreground.opacity(0.14)))
                        .on_click(cx.listener(|this, _, _, cx| this.go_back(cx)))
                        .child(Icon::new(IconName::ArrowLeft).text_color(c.foreground)),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(rems(1.55))
                    .font_bold()
                    .text_color(c.foreground)
                    .child(pane.title()),
            )
            .child(
                div()
                    .text_size(rems(0.94))
                    .font_semibold()
                    .text_color(c.muted_foreground)
                    .child(irori_ui_bigpicture::types::clock_text()),
            )
            .child(
                h_flex()
                    .id("overlay-drawer-close")
                    .debug_selector(|| "overlay-close".into())
                    .cursor_pointer()
                    .size(rems(2.0))
                    .justify_center()
                    .items_center()
                    .rounded(rems(0.5))
                    .bg(c.foreground.opacity(0.08))
                    .hover(|s| s.bg(c.foreground.opacity(0.14)))
                    .on_click(cx.listener(|this, _, _, cx| (this.on_close)(cx)))
                    .child(Icon::new(IconName::Close).small().text_color(c.foreground)),
            )
            .into_any_element()
    }

    pub(super) fn render_identity(
        &self,
        compact: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let elapsed = irori_ui::backend(cx)
            .playing_for(&self.game_id)
            .map(format_session_elapsed);
        let art = self
            .cover_url
            .as_deref()
            .and_then(|url| irori_ui::components::art_img_cover(url, 96, 132, false, cx));
        h_flex()
            .w_full()
            .flex_shrink_0()
            .gap_3()
            .px_1()
            .pb(rems(if compact { 0.375 } else { 0.8125 }))
            .border_b_1()
            .border_color(c.foreground.opacity(0.12))
            .child(
                bp_art_box(
                    art,
                    IconName::Gamepad2,
                    c.muted_foreground,
                    c.foreground.opacity(0.08),
                    rems(0.375),
                )
                .w(rems(if compact { 1.625 } else { 2.4375 }))
                .h(rems(if compact { 2.125 } else { 3.375 })),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_bold()
                            .text_color(c.foreground)
                            .text_size(rems(1.1875))
                            .child(self.game_title.clone()),
                    )
                    .when(!compact, |d| {
                        let paused = self.is_game_paused();
                        let (dot_color, label, text_color) = if paused {
                            (c.yellow, t("bigpicture.overlay.drawer.paused"), c.yellow)
                        } else {
                            (
                                c.green,
                                t("bigpicture.overlay.drawer.running"),
                                c.muted_foreground,
                            )
                        };
                        d.child(
                            h_flex().gap_1p5().child(bp_dot(0.44, dot_color)).child(
                                div()
                                    .truncate()
                                    .text_color(text_color)
                                    .text_size(rems(0.875))
                                    .child(label),
                            ),
                        )
                    }),
            )
            .children(elapsed.map(|time| {
                div()
                    .font_semibold()
                    .text_sm()
                    .text_color(c.muted_foreground)
                    .child(time)
            }))
            .into_any_element()
    }

    pub(super) fn render_tab_rail(
        &self,
        kind: Option<crate::gamepad::ControllerKind>,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_tab = self.stack.root_tab();
        let (prev_g, next_g) = (
            glyph(GamepadInput::PrevPage, kind, c, cx),
            glyph(GamepadInput::NextPage, kind, c, cx),
        );
        bp_h_box(
            0.75,
            bp_tint(c.background, c, 0.44, 0.30),
            c.foreground.opacity(0.08),
        )
        .id("overlay-drawer-tabs")
        .role(Role::TabList)
        .flex_shrink_0()
        .p_1()
        .gap_1()
        .child(div().px_1().flex_shrink_0().child(prev_g))
        .children(DrawerTab::ALL.into_iter().map(|tab| {
            let active = active_tab == tab;
            h_flex()
                .id(SharedString::from(format!("overlay-drawer-tab-{tab:?}")))
                .role(Role::Tab)
                .aria_selected(active)
                .aria_label(tab.label())
                .flex_1()
                .w_0()
                .h(rems(2.75))
                .justify_center()
                .items_center()
                .rounded(rems(0.55))
                .cursor_pointer()
                .map(|d| irori_ui_bigpicture::row_helpers::bp_section_style(d, active, false, c))
                .child(Icon::new(tab.icon()).size(rems(1.25)))
                .when(active, |d| {
                    d.child(
                        div()
                            .absolute()
                            .bottom_0()
                            .w(rems(2.25))
                            .h(rems(0.125))
                            .bg(c.primary),
                    )
                })
                .on_click(cx.listener(move |this, _, _, cx| this.select_tab(tab, cx)))
        }))
        .child(div().px_1().flex_shrink_0().child(next_g))
        .into_any_element()
    }

    pub(super) fn controller_info(&self, c: Colors, cx: &gpui_kit::App) -> Option<AnyElement> {
        let model = crate::gamepad::model(cx)?;
        let pad = model.read(cx).primary()?;
        let battery = irori_ui_dialogs::controller_ui::strip::battery_text(pad.battery);
        let connection = irori_ui_dialogs::controller_ui::strip::connection_label(pad.connection);
        Some(
            bp_h_box(0.75, c.foreground.opacity(0.055), c.foreground.opacity(0.1))
                .p_3()
                .gap_2()
                .text_color(c.muted_foreground)
                .text_sm()
                .child(Icon::new(IconName::Gamepad2))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(c.foreground)
                        .font_semibold()
                        .child(pad.name.clone()),
                )
                .children(connection)
                .children(battery)
                .into_any_element(),
        )
    }
    pub(super) fn render_footer(
        &self,
        pane: DrawerPane,
        kind: Option<crate::gamepad::ControllerKind>,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let items = self.current_items(cx);
        let row = items.get(self.stack.focused_row()).map(|item| &item.row);
        let mut hints = Vec::with_capacity(4);
        if let Some(row) = row {
            match row {
                DrawerRow::GameVolume
                | DrawerRow::SystemVolume
                | DrawerRow::MediaVolume
                | DrawerRow::InputVolume
                | DrawerRow::Brightness => {
                    if let RowAccessory::VolumeBar { muted, .. } = self.row_spec(row, cx).accessory
                    {
                        if muted && *row == DrawerRow::InputVolume {
                            hints.push((GamepadInput::Confirm, t("bigpicture.hint.select")));
                        } else {
                            hints.push((GamepadInput::Left, t("bigpicture.hint.change")));
                        }
                    }
                }
                DrawerRow::SessionFps
                | DrawerRow::TrialFps
                | DrawerRow::TrialHud
                | DrawerRow::GsFpsLimit
                | DrawerRow::GsSharpness
                | DrawerRow::GsScalingFilter => {
                    hints.push((GamepadInput::Left, t("bigpicture.hint.change")))
                }
                DrawerRow::Resume => {
                    hints.push((GamepadInput::Confirm, t("bigpicture.action.resume")))
                }
                DrawerRow::Favorite(fav) if self.favorites.contains(fav) => {
                    if self.favorites.len() > 1 {
                        hints.push((GamepadInput::Left, t("bigpicture.overlay.drawer.move")));
                    }
                    hints.push((GamepadInput::Confirm, t("bigpicture.mods.remove")));
                }
                DrawerRow::Favorite(_) => {
                    if !self.pin_blocked(row) {
                        hints.push((GamepadInput::Confirm, t("bigpicture.overlay.drawer.pin")));
                    }
                }
                _ => hints.push((GamepadInput::Confirm, t("bigpicture.hint.select"))),
            }
        } else if pane.is_keyboard() {
            hints.push((GamepadInput::Confirm, t("bigpicture.hint.select")));
        }
        hints.push((
            GamepadInput::Back,
            if pane.is_root() {
                t("bigpicture.hint.close")
            } else {
                t("bigpicture.hint.back")
            },
        ));
        if pane == DrawerPane::Root(DrawerTab::Performance) && self.live.undo.is_some() {
            hints.push((GamepadInput::Alt, t("bigpicture.hint.undo")));
        } else if pane == DrawerPane::Root(DrawerTab::Menu) && kind.is_some() {
            if let Some(state) = self.live.hud {
                hints.push((
                    GamepadInput::Alt,
                    t(if state.visible {
                        "bigpicture.overlay.drawer.hud_hide"
                    } else {
                        "bigpicture.overlay.drawer.hud_show"
                    }),
                ));
            }
            hints.push((GamepadInput::Search, t("bigpicture.overlay.drawer.notes")));
        }
        h_flex()
            .debug_selector(|| "overlay-footer".into())
            .w_full()
            .flex_shrink_0()
            .border_t_1()
            .border_color(c.foreground.opacity(0.14))
            .pt_3()
            .gap_3()
            .text_size(rems(0.8125))
            .font_semibold()
            .text_color(c.foreground.opacity(0.88))
            .children(hints.into_iter().map(|(key, label)| {
                h_flex()
                    .id(SharedString::from(format!("ov-hint-{key:?}")))
                    .when(key != GamepadInput::Left, |d| {
                        d.cursor_pointer().on_click(
                            cx.listener(move |this, _, _, cx| this.on_gamepad_input(key, cx)),
                        )
                    })
                    .min_w_0()
                    .gap_1()
                    .child(glyph(key, kind, c, cx))
                    .when(key == GamepadInput::Left, |d| {
                        d.child(glyph(GamepadInput::Right, kind, c, cx))
                    })
                    .child(div().min_w_0().truncate().child(label))
            }))
            .into_any_element()
    }
}

fn format_session_elapsed(dur: std::time::Duration) -> SharedString {
    let mins = dur.as_secs() / 60;
    let hours = mins / 60;
    let rem = mins % 60;
    if hours > 0 {
        format!("{hours}h {rem:02}m").into()
    } else {
        format!("{mins}m").into()
    }
}
