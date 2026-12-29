//! Compact desktop roster. Share the existing snapshots, favorite pins,
//! virtual list, filter, focus and chat, with smaller native window chrome.

mod rows;
#[cfg(test)]
mod tests;

use super::{
    FriendsDialog, FriendsSource as Source,
    activity::{Group, Presence},
    floating, groups,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    WindowControlArea, div, rems,
};
use irori_ui::components::{BrandMark, icon_capsule};
use irori_ui::i18n::t;
use irori_ui::style::{KeyboardFocusable as _, visible_size};
use irori_ui::surface::hairline_color;

const HEADER: f32 = 3.45;
const FOOTER: f32 = 3.8;
const SECTION_HEIGHT: f32 = 2.625;
pub(super) const CONTACT_HEIGHT: f32 = 3.125;

/// These bundled sprites are shared across the roster and compact chat.
/// Nothing is allocated per contact in the image cache.
pub(super) fn avatar(key: u32) -> AnyElement {
    use gpui_kit::{Image, ImageFormat, img};
    use std::sync::{Arc, LazyLock};
    static SPRITES: LazyLock<[Arc<Image>; 7]> = LazyLock::new(|| {
        let data: [&[u8]; 7] = [
            include_bytes!("mini/avatars/moon.svg"),
            include_bytes!("mini/avatars/mask.svg"),
            include_bytes!("mini/avatars/sun.svg"),
            include_bytes!("mini/avatars/headset.svg"),
            include_bytes!("mini/avatars/fox.svg"),
            include_bytes!("mini/avatars/cat.svg"),
            include_bytes!("mini/avatars/robot.svg"),
        ];
        data.map(|bytes| Arc::new(Image::from_bytes(ImageFormat::Svg, bytes.to_vec())))
    });
    let index = (key ^ (key >> 8)) as usize % SPRITES.len();
    let Some(sprite) = SPRITES.get(index) else {
        return div().into_any_element();
    };
    img(sprite.clone())
        .size_full()
        .rounded_full()
        .into_any_element()
}

/// Keep action buttons outside the drag region so Windows hit testing
/// never turns a button press into a non-client title-bar drag.
pub(super) fn draggable(el: Div) -> Div {
    el.window_control_area(WindowControlArea::Drag)
        .when(!cfg!(target_os = "windows"), |d| {
            d.on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.start_window_move();
                cx.stop_propagation();
            })
        })
}

pub(super) fn action(id: &'static str, icon: IconName, label: SharedString, cx: &App) -> Button {
    Button::new(id)
        .debug_selector(move || id.into())
        .ghost()
        .size(rems(2.))
        .icon(Icon::new(icon).text_color(cx.theme().muted_foreground))
        .accessibility_label(label.clone())
        .tooltip(label)
}

impl FriendsDialog {
    fn mini_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (icon, label) = if floating::is_free(cx) {
            (IconName::Minimize, t("manage.friends.float.dock"))
        } else {
            (IconName::ExternalLink, t("manage.friends.float.detach"))
        };
        let title =
            draggable(
                h_flex()
                    .debug_selector(|| "mini-drag".into())
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(BrandMark::new(rems(1.5)))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(rems(1.125))
                            .font_bold()
                            .child(t("manage.friends.title")),
                    )
                    .when(self.activity.total > 0, |d| {
                        d.child(
                            h_flex()
                                .min_w_0()
                                .flex_1()
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(div().size_2().flex_shrink_0().rounded_full().bg(
                                    if self.activity.online > 0 {
                                        theme.success
                                    } else {
                                        theme.muted_foreground
                                    },
                                ))
                                .child(div().min_w_0().truncate().child(groups::summary(
                                    self.activity.online,
                                    self.activity.total,
                                ))),
                        )
                    }),
            );
        h_flex()
            .w_full()
            .min_w_0()
            .h(rems(HEADER))
            .flex_shrink_0()
            .items_center()
            .pl_4()
            .pr_2p5()
            .gap_1()
            .child(title)
            .child(
                action("mini-detach", icon, label, cx)
                    .on_click(|_, w, cx| floating::toggle_free(w, cx)),
            )
            .child(
                action(
                    "mini-fold",
                    IconName::Minus,
                    t("manage.friends.float.collapse"),
                    cx,
                )
                .on_click(|_, w, cx| floating::minimize(w, cx)),
            )
            .into_any_element()
    }

    pub(super) fn mini_filter(&mut self, cx: &mut Context<Self>) {
        let choice = if self.filter == Presence::Playing {
            Presence::All
        } else {
            Presence::Playing
        };
        self.set_filter(choice, cx);
    }

    fn mini_tools_height(&self) -> f32 {
        // The sign-in hint wraps at compact widths even with short store names.
        if !self.filters_available() && !self.owners.offline {
            4.25
        } else {
            2.85
        }
    }

    fn mini_tools(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let available = self.filters_available();
        let muted = cx.theme().muted_foreground;
        let selected = self.filter == Presence::Playing;
        let tip = if selected {
            t("manage.friends.all")
        } else {
            t("ui.status.playing")
        };
        h_flex()
            .w_full()
            .min_w_0()
            .h(rems(self.mini_tools_height()))
            .pb_2()
            .px_4()
            .gap_2()
            .flex_shrink_0()
            .items_center()
            .when_else(
                available,
                |d| {
                    let search =
                        icon_capsule(&self.search, IconName::Search, false, true, window, cx);
                    d.child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(search)
                            .capture_key_down(cx.listener(
                                |this, event: &gpui_kit::KeyDownEvent, w, cx| {
                                    if event.keystroke.key == "escape"
                                        && !event.keystroke.modifiers.modified()
                                    {
                                        this.search.update(cx, |s, cx| s.replace_all("", w, cx));
                                        this.focus.focus(w, cx);
                                        cx.stop_propagation();
                                    }
                                },
                            )),
                    )
                    .child(
                        Button::new("mini-playing")
                            .debug_selector(|| "mini-playing".into())
                            .ghost()
                            .bg(cx.theme().secondary)
                            .size(rems(2.2))
                            .selected(selected)
                            .toggled(selected)
                            .when(self.filter_focus, |b| {
                                b.border_1().border_color(cx.theme().primary)
                            })
                            .icon(Icon::new(IconName::Gamepad2).text_color(if selected {
                                cx.theme().primary
                            } else {
                                muted
                            }))
                            .tooltip(tip.clone())
                            .accessibility_label(tip)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.filter_focus = false;
                                this.mini_filter(cx);
                                this.focus.focus(window, cx);
                            })),
                    )
                },
                |d| {
                    d.text_size(rems(0.8125))
                        .line_height(rems(1.1))
                        .text_color(muted)
                        .when(self.owners.offline, |el| {
                            el.child(Icon::new(IconName::WifiOff).small())
                        })
                        .child(if self.owners.offline {
                            t("manage.friends.offline")
                        } else {
                            t("manage.friends.connect")
                        })
                },
            )
            .into_any_element()
    }

    fn mini_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = !self.refreshing.is_empty();
        let theme = cx.theme();
        let label = t("manage.friends.float.full");
        let hover = theme.foreground.opacity(0.055);
        let online = irori_ui::models(cx).accounts.read(cx).online && !self.owners.offline;
        let status = if online {
            t("manage.friends.online")
        } else {
            t("manage.friends.offline")
        };
        let tint = if online {
            theme.success
        } else {
            theme.muted_foreground
        };
        h_flex()
            .w_full()
            .min_w_0()
            .h(rems(FOOTER))
            .flex_shrink_0()
            .px_3()
            .gap_1()
            .bg(theme.sidebar)
            .border_t_1()
            .border_color(hairline_color(cx))
            .items_center()
            .child(
                h_flex()
                    .id("mini-full")
                    .debug_selector(|| "mini-full".into())
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .aria_label(label.clone())
                    .min_w_0()
                    .flex_1()
                    .items_center()
                    .gap_2p5()
                    .p_1p5()
                    .rounded(theme.radius)
                    .hover(move |s| s.bg(hover))
                    .on_click(|_, _, cx| floating::show_full(cx))
                    .child(
                        h_flex()
                            .size(rems(2.15))
                            .flex_shrink_0()
                            .items_center()
                            .justify_center()
                            .bg(theme.secondary)
                            .rounded_full()
                            .child(Icon::new(IconName::Users)),
                    )
                    .child(
                        v_flex()
                            .min_w_0()
                            .line_height(rems(1.15))
                            .child(div().text_sm().font_semibold().truncate().child(label))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(div().size_1p5().rounded_full().bg(tint))
                                    .child(status),
                            ),
                    ),
            )
            .when(self.filters_available(), |d| {
                d.child(
                    action(
                        "mini-refresh",
                        IconName::RefreshCw,
                        t("manage.friends.refresh"),
                        cx,
                    )
                    .loading(busy)
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.reload_visible(true, cx))),
                )
            })
            .child(
                action(
                    "mini-settings",
                    IconName::Settings,
                    t("shell.nav.settings"),
                    cx,
                )
                .on_click(|_, _, cx| floating::settings(cx)),
            )
            .into_any_element()
    }

    pub(super) fn mini_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let size = visible_size(window);
        let available = size.height / window.rem_size();
        let remaining = (available - HEADER - self.mini_tools_height() - FOOTER - 0.4).max(1.);
        let art = irori_ui::models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .friends_bubble_art;
        if art && !self.activity.games.is_empty() {
            self.artwork.sync_roster(&self.activity.games, cx);
        } else {
            self.artwork = Default::default();
        }
        let body = self.list(remaining, window, cx);
        v_flex()
            .debug_selector(|| "friends-mini".into())
            .window_surface()
            .size_full()
            .min_w_0()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .rounded(rems(1.1))
            .border_1()
            .border_color(hairline_color(cx))
            .overflow_hidden()
            .child(self.mini_header(cx))
            .child(self.mini_tools(window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px_2p5()
                    .overflow_hidden()
                    .child(body),
            )
            .child(self.mini_footer(cx))
            .into_any_element()
    }

    pub(super) fn group_height(&self, group: &Group) -> f32 {
        if !self.mini {
            return group.height();
        }
        SECTION_HEIGHT
            + if group.details() {
                self.detail_height()
            } else {
                0.
            }
    }

    fn mini_group(
        &self,
        source: Source,
        group: &Group,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (name, icon) = match source {
            Source::All => (
                t("manage.friends.pinned"),
                Icon::new(IconName::StarFill)
                    .size(rems(1.))
                    .text_color(theme.primary)
                    .into_any_element(),
            ),
            Source::Steam => ("Steam".into(), source.mark(1.05, theme.info)),
            Source::Xbox => ("Xbox".into(), source.mark(1.05, theme.success)),
            Source::BattleNet => ("Battle.net".into(), source.mark(1.05, theme.info)),
            Source::Other => return div().into_any_element(),
        };
        let count = if self.filtering(cx) {
            group.shown.to_string()
        } else {
            format!("{} / {}", group.online, group.total)
        };
        let accent = theme.primary;
        let muted = theme.muted_foreground;
        let hover = theme.foreground.opacity(0.055);
        let head = h_flex()
            .id(("mini-group", source as usize))
            .debug_selector(move || format!("mini-group-{source:?}"))
            .aria_label(format!("{name} · {count} · {}", group.action()))
            .aria_expanded(group.expanded)
            .keyboard_focusable(cx)
            .cursor_pointer()
            .h(rems(SECTION_HEIGHT - 0.25))
            .w_full()
            .flex_shrink_0()
            .items_center()
            .px_2()
            .gap_2()
            .rounded(theme.radius)
            .when_else(
                selected,
                |d| d.border_1().border_color(accent),
                |d| d.hover(move |s| s.bg(hover)),
            )
            .on_click(cx.listener(move |this, _, w, cx| {
                this.toggle_group(source, cx);
                this.focus.focus(w, cx);
            }))
            .child(icon)
            .child(
                div()
                    .text_size(rems(0.8125))
                    .font_semibold()
                    .min_w_0()
                    .truncate()
                    .flex_1()
                    .child(name),
            )
            .when(self.refreshing.contains(&source), |d| {
                d.child(gpui_kit::component::spinner::Spinner::new().small())
            })
            .when(group.total > 0, |d| {
                d.child(div().text_xs().text_color(muted).child(count))
            })
            .child(
                Icon::new(if group.expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .small()
                .text_color(muted),
            );
        v_flex()
            .w_full()
            .h(rems(self.group_height(group)))
            .justify_center()
            .when(self.activity.heading(source) != Some(0), |d| {
                d.border_t_1().border_color(hairline_color(cx))
            })
            .child(head)
            .when(group.details(), |d| d.child(self.empty_body(source, cx)))
            .into_any_element()
    }
}
