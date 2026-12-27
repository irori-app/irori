//! Full-width screenshot picker tray and quiet store/cache utility footer for
//! [`super::ArtworkPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Rems, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, rems, transparent_black,
};
use irori_core::{GameInfo, GameOverrides};
use irori_ui::art_picker::ArtSlot;
use irori_ui::components::{ArtImage, art_image, art_loading, label_with_tooltip, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::theme::UiColors;

use crate::widgets::{CAPSULE_RADIUS, group_panel, muted};

use super::slots::{custom_count, is_local_runner, slot_id, slot_label};
use super::{ArtworkPanel, Shots};

impl ArtworkPanel {
    pub(super) fn render_shots_tray(
        &self,
        slot: ArtSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let info_tone = cx.theme().info;
        let slot_name = slot_label(slot);
        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().text_xs().font_medium().child(t_args(
                "settings.art.pick_screenshot_for",
                &[("slot", &slot_name)],
            )))
            .child(
                Button::new("art-shots-close")
                    .debug_selector(|| "art-shots-close".into())
                    .ghost()
                    .xsmall()
                    .compact()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::X)
                    .accessibility_label(t("settings.common.cancel"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.choosing = None;
                        cx.notify();
                    })),
            );

        let body: AnyElement = match &self.shots {
            Shots::NotLoaded | Shots::Loading => muted(t("settings.art.screenshots_loading"), cx)
                .text_xs()
                .into_any_element(),
            Shots::Loaded(shots) if shots.is_empty() => muted(t("settings.art.no_screenshots"), cx)
                .text_xs()
                .into_any_element(),
            Shots::Loaded(shots) => {
                let (w, h) = (8.5, 4.78);
                let width = physical_width(Rems(w), window);
                let c = UiColors::of(cx);
                let (radius, ring) = (cx.theme().radius, cx.theme().ring);
                let tiles: Vec<AnyElement> = shots
                    .iter()
                    .enumerate()
                    .map(|(ix, path)| {
                        let image = art_image(path, width, false, cx);
                        let label =
                            t_args("settings.art.screenshot_n", &[("n", &(ix + 1).to_string())]);
                        let tile = div()
                            .id(ElementId::Name(
                                format!("art-shot-{}-{ix}", slot_id(slot)).into(),
                            ))
                            .w(rems(w))
                            .h(rems(h))
                            .flex_shrink_0()
                            .overflow_hidden()
                            .rounded(radius)
                            .bg(c.muted_bg)
                            .cursor_pointer()
                            .border_2()
                            .border_color(transparent_black())
                            .hover(|s| s.border_color(ring))
                            .focus(|s| s.border_color(ring))
                            .keyboard_focusable(cx)
                            .aria_label(label);
                        let tile = match image {
                            ArtImage::Ready(img) => {
                                tile.child(img.size_full().object_fit(ObjectFit::Cover))
                            }
                            ArtImage::Loading => tile.child(art_loading()),
                            ArtImage::Missing => tile,
                        };
                        let pick = path.clone();
                        tile.on_click(cx.listener(move |this, _, _, cx| {
                            this.set_art(slot, Some(pick.clone()), cx)
                        }))
                        .into_any_element()
                    })
                    .collect();
                h_flex()
                    .w_full()
                    .gap_2p5()
                    .flex_wrap()
                    .children(tiles)
                    .into_any_element()
            }
        };

        group_panel(cx)
            .p_3p5()
            .gap_2p5()
            .border_color(info_tone.opacity(0.45))
            .child(header)
            .child(body)
            .into_any_element()
    }

    pub(super) fn render_footer(
        &self,
        overrides: &GameOverrides,
        store: Option<&GameInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let local = is_local_runner(self.id.runner.clone());
        let store_name = self.id.runner.store_name();
        let from_exe = models(cx).settings.read(cx).app.shortcut_icon_from_exe;
        let custom_n = custom_count(overrides, store, from_exe, self.exe_icon.is_some());

        let (title, tip, action_label) = if local {
            (
                t("settings.art.cache_title"),
                t("settings.art.cache_help"),
                t("settings.art.cache_reload"),
            )
        } else {
            (
                t_args("settings.art.store_metadata", &[("store", store_name)]),
                t_args("settings.art.refetch_help", &[("store", store_name)]),
                t("settings.art.refetch_action"),
            )
        };

        group_panel(cx)
            .px_4()
            .py_2p5()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap_3()
                    .child(label_with_tooltip(
                        title,
                        Some((SharedString::new_static("art-footer"), tip)),
                        cx,
                    ))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .flex_wrap()
                            .when(custom_n >= 2, |row| {
                                row.child(
                                    Button::new("art-reset-all")
                                        .debug_selector(|| "art-reset-all".into())
                                        .ghost()
                                        .small()
                                        .rounded(CAPSULE_RADIUS)
                                        .icon(IconName::RotateCcw)
                                        .label(t_args(
                                            "settings.art.reset_all",
                                            &[("count", &custom_n.to_string())],
                                        ))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.confirm_reset_all_art(window, cx)
                                        })),
                                )
                            })
                            .child(
                                Button::new("art-refetch")
                                    .debug_selector(|| "art-refetch".into())
                                    .outline()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::RefreshCw)
                                    .label(action_label)
                                    .loading(self.refetching)
                                    .disabled(self.refetching)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.refetch(window, cx)),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}
