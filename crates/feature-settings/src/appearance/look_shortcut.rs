//! Tactile shortcut row inside Settings -> Appearance jumping straight to
//! Library -> Look where layout, cover size, shape, corners, captions, badges,
//! and list columns are edited live on the library itself.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window, div, rems,
};
use irori_core::settings::{CoverCorners, CoverShape, LibraryLayout};
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::style::{ICON_CONTRAST, legible};

use super::ui_prefs;

fn live_look_summary(cx: &App) -> SharedString {
    let prefs = ui_prefs(cx);
    let layout = match prefs.library_layout {
        LibraryLayout::Grid => t("settings.option.library_layout.grid"),
        LibraryLayout::List => t("settings.option.library_layout.list"),
        LibraryLayout::Focus => t("settings.option.library_layout.focus"),
    };
    let shape = match prefs.cover_shape {
        CoverShape::Portrait => t("settings.option.cover_shape.portrait"),
        CoverShape::Square => t("settings.option.cover_shape.square"),
        CoverShape::Banner => t("settings.option.cover_shape.banner"),
    };
    let corners = match prefs.cover_corners {
        CoverCorners::Square => t("settings.option.cover_corners.square"),
        CoverCorners::Rounded => t("settings.option.cover_corners.rounded"),
        CoverCorners::Round => t("settings.option.cover_corners.round"),
    };
    format!("{layout} · {shape} · {corners}").into()
}

/// Shortcut row pointing users to the live Library -> Look popover with a
/// live summary of the active layout and cover style.
pub(crate) struct LibraryLookShortcut {
    _subscriptions: Vec<Subscription>,
}

impl LibraryLookShortcut {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        Self {
            _subscriptions: vec![cx.observe(&settings, |_, _, cx| cx.notify())],
        }
    }
}

impl Render for LibraryLookShortcut {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let primary = theme.primary;
        let muted = theme.muted_foreground;
        let halo_bg = primary.opacity(if theme.mode.is_dark() { 0.18 } else { 0.14 });
        let halo_fg = legible(
            primary,
            &[theme.secondary, theme.background],
            ICON_CONTRAST,
            cx,
        );
        let summary = live_look_summary(cx);

        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .justify_center()
                            .size(rems(1.9))
                            .rounded_full()
                            .bg(halo_bg)
                            .child(Icon::new(IconName::Palette).small().text_color(halo_fg)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .truncate()
                                    .child(t("settings.appearance.look_shortcut_title")),
                            )
                            .child(div().text_xs().text_color(muted).truncate().child(summary)),
                    ),
            )
            .child(
                Button::new("open-library-look")
                    .debug_selector(|| "open-library-look".into())
                    .outline()
                    .small()
                    .rounded(crate::widgets::CAPSULE_RADIUS)
                    .icon(IconName::ArrowRight)
                    .label(t("settings.appearance.open_look"))
                    .on_click(|_, window, cx| irori_ui::hooks::open_library_look(window, cx)),
            )
    }
}
