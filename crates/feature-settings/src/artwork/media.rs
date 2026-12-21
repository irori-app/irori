//! Compact optional physical-media override row for emulated games in
//! `Game Settings -> Artwork` when `iroriPhysicalMediaLogos` is enabled.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Rems,
    SharedString, Styled as _, StyledImage as _, Window, div, rems,
};
use irori_core::{GameInfo, GameOverrides};
use irori_ui::art::physical_art_img;
use irori_ui::components::{label_with_tooltip, physical_width};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;

use crate::widgets::{
    CAPSULE_RADIUS, capsule_input_shell, group_panel, neutral_pill_tag, semantic_pill_tag,
};

use super::ArtworkPanel;
use super::slots::physical_media_label;

impl ArtworkPanel {
    pub(super) fn render_physical_media_row(
        &self,
        overrides: &GameOverrides,
        store: Option<&GameInfo>,
        candidates: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let (is_dark, radius) = {
            let th = cx.theme();
            (th.mode.is_dark(), th.radius)
        };
        let stage_bg = if is_dark { c.bg } else { c.fg.opacity(0.90) };
        let empty_fg = if is_dark { c.muted } else { c.bg.opacity(0.55) };
        let label = physical_media_label(store.and_then(|g| g.system.as_deref()));
        let override_val = overrides.art_media.as_deref();
        let is_hidden = override_val.is_some_and(|v| v.trim().is_empty());
        let is_web = override_val.is_some_and(|v| v.starts_with("https://"));
        let is_file = override_val.is_some() && !is_hidden && !is_web;
        let has_override = override_val.is_some();
        let can_hide = !has_override && !candidates.is_empty();

        let preview_img = physical_art_img(candidates, physical_width(Rems(5.0), window), cx);
        let thumb = div()
            .w(rems(4.25))
            .h(rems(4.25))
            .flex_shrink_0()
            .rounded(radius)
            .bg(stage_bg)
            .border_1()
            .border_color(c.hairline)
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .p_1p5()
            .child(match preview_img {
                Some(img) => img
                    .size_full()
                    .object_fit(ObjectFit::Contain)
                    .into_any_element(),
                None => Icon::new(if is_hidden {
                    IconName::EyeOff
                } else {
                    IconName::ImageOff
                })
                .text_color(empty_fg)
                .into_any_element(),
            });

        let badge = if is_web {
            Some(semantic_pill_tag(t("settings.art.badge.web"), c.info, cx))
        } else if is_file {
            Some(semantic_pill_tag(t("settings.art.badge.file"), c.info, cx))
        } else if is_hidden {
            Some(neutral_pill_tag(t("settings.art.media_hidden"), cx))
        } else {
            None
        };

        let actions = h_flex()
            .items_center()
            .gap_1p5()
            .flex_wrap()
            .child(
                Button::new("art-media-file")
                    .outline()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::FolderOpen)
                    .label(t("settings.art.choose_file"))
                    .disabled(self.validating_media)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.choose_physical_media_file(window, cx)
                    })),
            )
            .child(
                Button::new("art-media-url-toggle")
                    .outline()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Link)
                    .label(t("settings.art.media_paste_url"))
                    .selected(self.media_url_open)
                    .disabled(self.validating_media)
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_media_url(window, cx))),
            )
            .when(can_hide, |row| {
                row.child(
                    Button::new("art-media-hide")
                        .ghost()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::EyeOff)
                        .label(t("settings.art.media_hide"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_art_media(Some(String::new()), cx)
                        })),
                )
            })
            .when(has_override, |row| {
                row.child(
                    Button::new("art-media-reset")
                        .ghost()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::RotateCcw)
                        .label(t("settings.art.media_use_launchbox"))
                        .on_click(cx.listener(|this, _, _, cx| this.set_art_media(None, cx))),
                )
            });

        let url_bar = self
            .media_url_open
            .then(|| self.media_url_input.clone())
            .flatten()
            .map(|input_state| {
                let apply_state = input_state.clone();
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(
                        capsule_input_shell(cx)
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&input_state).appearance(false).small()),
                    )
                    .child(
                        Button::new("art-media-url-apply")
                            .primary()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Check)
                            .label(t("settings.art.media_apply"))
                            .loading(self.validating_media)
                            .disabled(self.validating_media)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let url = apply_state.read(cx).value().to_string();
                                this.validate_and_set_art_media(url, window, cx);
                            })),
                    )
            });

        group_panel(cx)
            .id("art-slot-media")
            .p_3p5()
            .gap_3()
            .when(has_override, |card| card.border_color(c.info.opacity(0.45)))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_3p5()
                    .flex_wrap()
                    .child(thumb)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .flex_wrap()
                                    .child(label_with_tooltip(
                                        label,
                                        Some((
                                            SharedString::new_static("art-media-tip"),
                                            t("settings.art.media_hint"),
                                        )),
                                        cx,
                                    ))
                                    .children(badge),
                            )
                            .child(actions),
                    ),
            )
            .children(url_bar)
            .into_any_element()
    }
}
