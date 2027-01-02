//! Compact content inside the same drag, click and context-menu target as covers.
use crate::commands;
use crate::view::{LibraryView, icons, render_list::pick_mark};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, ThemeStyled as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement, ParentElement as _, Styled as _, Window, div, rems,
};
use irori_core::{GameInfo, StatusKind};
use irori_settings_schema::{IconStyle, LibraryLayout};
use irori_ui::{UiColors, models};
use std::sync::Arc;

impl LibraryView {
    pub(super) fn compact_tile(
        &self,
        game: &Arc<GameInfo>,
        style: IconStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = game.id();

        let c = UiColors::of(cx);
        let side = self.frame.metrics.tile_rem;
        let radius = irori_ui::components::cover_radius(self.ui_prefs.cover_corners, cx);
        let selected = self.focused.as_ref() == Some(&id);
        let hover = self.hovered.as_ref() == Some(&id);
        let keyboard = selected && self.grid_focus.is_focused(window);
        let picking = self.selection.is_active();
        let picked = self.selection.contains(&id);
        let highlighted = hover || self.menu_open.as_ref() == Some(&id);
        let (kind, pct) = {
            let status = models(cx).statuses.read(cx).get(&id);
            (
                status.map(|s| s.kind),
                status.and_then(|s| s.progress.and_then(|p| p.percent)),
            )
        };
        let busy = kind.is_some_and(|k| k.is_busy());
        let mut tile = div()
            .relative()
            .size(rems(side))
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius)
            .when(highlighted, |el| el.bg(c.secondary.opacity(0.50)))
            .when(selected || picked, |el| {
                el.border_2().border_color(c.primary)
            })
            .when(keyboard, |el| el.focus_ring_style(window, cx))
            .child(
                div()
                    .opacity(if picking && !picked { 0.58 } else { 1. })
                    .child(icons::card_artwork(game, rems(side), radius, window, cx)),
            );
        if keyboard && !hover && self.layout == LibraryLayout::Grid {
            tile = tile.child(div().absolute().top(rems(side)).left_0().child(
                irori_ui_dialogs::library_icon::keyboard_title(&game.title, cx),
            ));
        }
        if picking {
            tile = tile.child(
                div()
                    .absolute()
                    .top_0p5()
                    .left_0p5()
                    .child(pick_mark(picked, cx)),
            );
        } else if hover && !busy && self.layout == LibraryLayout::Grid {
            let state = self.state_for(game, false, cx);
            if let Some(command) = commands::primary(&state) {
                let label = command.label(&state);
                let target = id.clone();
                tile = tile.child(
                    div().absolute().bottom_0p5().right_0p5().child(
                        Button::new(ElementId::Name(format!("tile-primary:{}", id.key()).into()))
                            .primary()
                            .small()
                            .rounded_full()
                            .icon(command.icon(&state))
                            .tooltip(label.clone())
                            .accessibility_label(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.run_command(&target, command.clone(), window, cx)
                            })),
                    ),
                );
            }
        } else if !game.is_installed && kind.is_none() {
            tile = tile.child(
                div()
                    .absolute()
                    .bottom_0()
                    .right_0()
                    .rounded_full()
                    .p_0p5()
                    .bg(c.bg.opacity(0.72))
                    .text_color(c.muted.opacity(0.86))
                    .child(Icon::new(IconName::Download).with_size(window.rem_size() * 0.52)),
            );
        }
        if kind == Some(StatusKind::Playing) {
            tile = tile.child(
                div()
                    .absolute()
                    .bottom_1()
                    .right_1()
                    .size_2()
                    .rounded_full()
                    .bg(c.success),
            );
        } else if busy || kind == Some(StatusKind::Queued) {
            tile = tile.child(div().absolute().left_1().right_1().bottom_1().child(
                irori_ui::motion::gliding_progress(
                    ElementId::Name(format!("progress:{}", id.key()).into()),
                    pct,
                ),
            ));
        }
        let title = (!style.hide_titles).then(|| {
            // Let labels use part of the gap without changing the tile hitbox.
            let extra = self.frame.metrics.gap_rem * 0.30;
            div()
                .relative()
                .left(rems(-extra))
                .w(rems(side + 2. * extra))
                .text_center()
                .text_xs()
                .line_height(rems(1.1))
                .font_medium()
                .truncate()
                .child(game.title.clone())
                .into_any_element()
        });
        self.tile_shell(game, id, rems(side), tile.into_any_element(), title, cx)
    }
}
