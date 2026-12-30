//! Tactile shortcut row inside Settings -> Appearance jumping straight to
//! Library -> Look where layout, cover size, shape, corners, captions, badges,
//! and list columns are edited live on the library itself.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window, div, rems,
};
use irori_settings_schema::{CoverCorners, CoverShape, LibraryLayout};
use irori_ui::hooks::{ActiveLibraryLook, active_library_look};
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;

use super::ui_prefs;

fn live_look_summary(tab: ActiveLibraryLook, cx: &App) -> SharedString {
    let prefs = ui_prefs(cx);
    let layout = match tab.layout.unwrap_or(prefs.library_layout) {
        LibraryLayout::Grid => t("settings.option.library_layout.grid"),
        LibraryLayout::List => t("settings.option.library_layout.list"),
        LibraryLayout::Focus => t("settings.option.library_layout.focus"),
    };
    let shape = match tab.shape.unwrap_or(prefs.cover_shape) {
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
    tab: Option<gpui_kit::Entity<ActiveLibraryLook>>,
    _subscriptions: Vec<Subscription>,
}

impl LibraryLookShortcut {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        let tab = active_library_look(cx);
        let mut subscriptions = vec![cx.observe(&settings, |_, _, cx| cx.notify())];
        if let Some(look) = &tab {
            subscriptions.push(cx.observe(look, |_, _, cx| cx.notify()));
        }
        Self {
            tab,
            _subscriptions: subscriptions,
        }
    }
}

impl Render for LibraryLookShortcut {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let tab = self.tab.as_ref().map(|t| *t.read(cx)).unwrap_or_default();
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
                    .child(icon_halo(IconName::Palette, c.primary, rems(1.9), cx))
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
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c.muted)
                                    .child(live_look_summary(tab, cx)),
                            ),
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
