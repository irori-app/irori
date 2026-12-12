//! Bento studio rendering for [`super::ArtworkPanel`]: proportional Cover +
//! Background hero row, balanced Wide + Logo + Icon row, full-width screenshot
//! picker tray, and honest store/cache utility footer.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Rems, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, black, div, linear_color_stop, linear_gradient, rems,
    transparent_black,
};
use irori_core::{GameInfo, GameOverrides};
use irori_ui::art_picker::{self, ArtSlot};
use irori_ui::components::{ArtImage, art_image, art_loading, physical_width};
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::hairline_color;

use crate::widgets::{
    CAPSULE_RADIUS, group_panel, label_with_tooltip, neutral_pill_tag, plain_tooltip,
    semantic_pill_tag,
};

use super::ArtworkPanel;
use super::slots::{
    Source, accepts_screenshot, is_local_runner, override_of, slot_hint, slot_id, slot_label,
    source_with_exe, store_art,
};

/// Max content width in rem (keeps 21:9 / 32:9 ultrawide layouts balanced).
const MAX_PANEL_REM: f32 = 72.0;
/// Viewport width (rem) at which Row 1 places Cover (2:3) beside Background.
const ROW1_SPLIT_REM: f32 = 54.0;
/// Viewport width (rem) at which Row 2 renders all 3 secondary cards in one row.
const ROW2_THREE_COL_REM: f32 = 64.0;
/// Viewport width (rem) at which Row 2 places Wide cover beside Logo (Icon below).
const ROW2_TWO_COL_REM: f32 = 46.0;

const COVER_CARD_W: f32 = 13.0;
const ICON_CARD_W: f32 = 12.5;
const ROW1_WELL_H: f32 = 16.5;
const ROW2_WELL_H: f32 = 8.5;

impl ArtworkPanel {
    pub(super) fn render_studio(
        &self,
        overrides: &GameOverrides,
        store: Option<&GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let viewport_rem =
            f32::from(irori_ui::style::visible_size(window).width) / f32::from(window.rem_size());
        let wide_row1 = viewport_rem >= ROW1_SPLIT_REM;
        let three_col_row2 = viewport_rem >= ROW2_THREE_COL_REM;
        let two_col_row2 = viewport_rem >= ROW2_TWO_COL_REM;

        let logo_url = self.effective_url(ArtSlot::Logo, overrides, store, cx);

        let cover_card = self.render_slot_card(
            ArtSlot::Cover,
            overrides,
            store,
            None,
            wide_row1,
            window,
            cx,
        );
        let bg_card = self.render_slot_card(
            ArtSlot::Background,
            overrides,
            store,
            logo_url.as_deref(),
            wide_row1,
            window,
            cx,
        );

        let row1: AnyElement = if wide_row1 {
            h_flex()
                .w_full()
                .items_stretch()
                .gap_3p5()
                .child(
                    div()
                        .w(rems(COVER_CARD_W))
                        .flex_shrink_0()
                        .child(cover_card),
                )
                .child(div().flex_1().min_w_0().child(bg_card))
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_3p5()
                .child(cover_card)
                .child(bg_card)
                .into_any_element()
        };

        let wide_card = self.render_slot_card(
            ArtSlot::Wide,
            overrides,
            store,
            None,
            three_col_row2,
            window,
            cx,
        );
        let logo_card = self.render_slot_card(
            ArtSlot::Logo,
            overrides,
            store,
            None,
            three_col_row2,
            window,
            cx,
        );
        let icon_card = self.render_slot_card(
            ArtSlot::Icon,
            overrides,
            store,
            None,
            three_col_row2,
            window,
            cx,
        );

        let row2: AnyElement = if three_col_row2 {
            h_flex()
                .w_full()
                .items_stretch()
                .gap_3p5()
                .child(div().flex_1().min_w_0().child(wide_card))
                .child(div().flex_1().min_w_0().child(logo_card))
                .child(div().w(rems(ICON_CARD_W)).flex_shrink_0().child(icon_card))
                .into_any_element()
        } else if two_col_row2 {
            v_flex()
                .w_full()
                .gap_3p5()
                .child(
                    h_flex()
                        .w_full()
                        .items_stretch()
                        .gap_3p5()
                        .child(div().flex_1().min_w_0().child(wide_card))
                        .child(div().flex_1().min_w_0().child(logo_card)),
                )
                .child(icon_card)
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_3p5()
                .child(wide_card)
                .child(logo_card)
                .child(icon_card)
                .into_any_element()
        };

        let tray_row1 = self
            .choosing
            .filter(|s| matches!(s, ArtSlot::Cover | ArtSlot::Background))
            .map(|slot| self.render_shots_tray(slot, window, cx));
        let tray_row2 = self
            .choosing
            .filter(|s| matches!(s, ArtSlot::Wide))
            .map(|slot| self.render_shots_tray(slot, window, cx));

        let footer = self.render_footer(overrides, store, cx);

        v_flex()
            .w_full()
            .max_w(rems(MAX_PANEL_REM))
            .gap_3p5()
            .child(row1)
            .children(tray_row1)
            .child(row2)
            .children(tray_row2)
            .child(footer)
            .into_any_element()
    }

    fn effective_url(
        &self,
        slot: ArtSlot,
        overrides: &GameOverrides,
        store: Option<&GameInfo>,
        cx: &Context<Self>,
    ) -> Option<String> {
        let from_exe = models(cx).settings.read(cx).app.shortcut_icon_from_exe;
        let has_exe_icon = self.exe_icon.is_some();
        let source = source_with_exe(overrides, store, slot, from_exe, has_exe_icon);
        if source == Source::Program {
            self.exe_icon.clone()
        } else {
            override_of(overrides, slot)
                .or_else(|| store.and_then(|g| store_art(g, slot)))
                .map(str::to_string)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_slot_card(
        &self,
        slot: ArtSlot,
        overrides: &GameOverrides,
        store: Option<&GameInfo>,
        logo_for_overlay: Option<&str>,
        wide_layout: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = slot_id(slot);
        let id = |part: &str| ElementId::Name(format!("art-{part}-{name}").into());
        let from_exe = models(cx).settings.read(cx).app.shortcut_icon_from_exe;
        let has_exe_icon = self.exe_icon.is_some();
        let source = source_with_exe(overrides, store, slot, from_exe, has_exe_icon);
        let shown = if source == Source::Program {
            self.exe_icon.as_deref()
        } else {
            override_of(overrides, slot).or_else(|| store.and_then(|g| store_art(g, slot)))
        };
        let custom = matches!(source, Source::File | Source::Web);
        let show_exe_button = slot == ArtSlot::Icon && has_exe_icon && source != Source::Program;
        let online = art_picker::available(cx);
        let choosing = self.choosing == Some(slot);
        let local_runner = is_local_runner(self.id.runner);
        let reset_label = if slot == ArtSlot::Icon || local_runner {
            t("settings.art.use_default")
        } else {
            t("settings.art.use_store")
        };

        let info_tone = cx.theme().info;
        let muted_fg = cx.theme().muted_foreground;

        // Only surface badges on exceptions (Web, File, From .exe) so default
        // store slots stay visually quiet and custom overrides stand out immediately.
        let badge_cluster = h_flex()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .when(source == Source::Web, |row| {
                let tip = t("settings.art.source.web");
                row.child(
                    div()
                        .id(id("badge-web"))
                        .tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
                        .child(semantic_pill_tag(
                            t("settings.art.badge.web"),
                            info_tone,
                            cx,
                        )),
                )
            })
            .when(source == Source::File, |row| {
                let tip: SharedString = override_of(overrides, slot)
                    .map(|p| p.to_string().into())
                    .unwrap_or_else(|| t("settings.art.source.file"));
                row.child(
                    div()
                        .id(id("badge-file"))
                        .tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
                        .child(semantic_pill_tag(
                            t("settings.art.badge.file"),
                            info_tone,
                            cx,
                        )),
                )
            })
            .when(source == Source::Program, |row| {
                let tip = t("settings.art.source.program");
                row.child(
                    div()
                        .id(id("badge-exe"))
                        .tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
                        .child(neutral_pill_tag(t("settings.art.badge.exe"), cx)),
                )
            })
            .when(custom, |row| {
                row.child(
                    Button::new(id("reset"))
                        .ghost()
                        .xsmall()
                        .compact()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::RotateCcw)
                        .tooltip(reset_label.clone())
                        .accessibility_label(reset_label)
                        .on_click(cx.listener(move |this, _, _, cx| this.set_art(slot, None, cx))),
                )
            });

        let can_preview_logo =
            slot == ArtSlot::Background && shown.is_some() && logo_for_overlay.is_some();

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .min_h(rems(1.5))
            .child(label_with_tooltip(
                slot_label(slot),
                Some((format!("art-{name}").into(), slot_hint(slot))),
                muted_fg,
            ))
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .when(can_preview_logo, |row| {
                        row.child(
                            Button::new("art-preview-logo")
                                .outline()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::Eye)
                                .label(t("settings.art.preview_logo"))
                                .selected(self.preview_logo)
                                .tooltip(t("settings.art.preview_logo_tip"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.preview_logo = !this.preview_logo;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(badge_cluster),
            );

        let well = self.render_well(
            slot,
            shown,
            logo_for_overlay.filter(|_| self.preview_logo),
            wide_layout,
            online,
            window,
            cx,
        );

        let actions = h_flex()
            .items_center()
            .gap_1p5()
            .flex_wrap()
            .child(
                Button::new(id("online"))
                    .outline()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Globe)
                    .label(t("settings.art.search"))
                    .disabled(!online)
                    .when(!online, |b| b.tooltip(t("settings.art.search_unavailable")))
                    .when(online, |b| b.tooltip(t("settings.art.search_online")))
                    .on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.search_online(slot, window, cx)
                        }),
                    ),
            )
            .child(
                Button::new(id("file"))
                    .outline()
                    .small()
                    .compact()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::FolderOpen)
                    .tooltip(t("settings.art.choose_file"))
                    .accessibility_label(t("settings.art.choose_file"))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.choose_file(slot, window, cx)),
                    ),
            )
            .when(accepts_screenshot(slot), |row| {
                row.child(
                    Button::new(id("shot"))
                        .outline()
                        .small()
                        .compact()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Camera)
                        .selected(choosing)
                        .tooltip(t("settings.art.use_screenshot"))
                        .accessibility_label(t("settings.art.use_screenshot"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.choose_screenshot(slot, window, cx)
                        })),
                )
            })
            .when(show_exe_button, |row| {
                row.child(
                    Button::new(id("exe"))
                        .outline()
                        .small()
                        .compact()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::AppWindow)
                        .tooltip(t("settings.art.use_exe_icon"))
                        .accessibility_label(t("settings.art.use_exe_icon"))
                        .on_click(cx.listener(|this, _, window, cx| this.use_exe_icon(window, cx))),
                )
            });

        group_panel(cx)
            .id(id("slot"))
            .p_3p5()
            .gap_3()
            .when(custom, |card| card.border_color(info_tone.opacity(0.45)))
            .child(header)
            .child(well)
            .child(actions)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_well(
        &self,
        slot: ArtSlot,
        url: Option<&str>,
        logo_overlay: Option<&str>,
        wide_layout: bool,
        online: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = slot_id(slot);
        let theme = cx.theme();
        let is_dark = theme.mode.is_dark();
        let radius = theme.radius;
        let radius_lg = theme.radius_lg;
        let ring = theme.ring;
        let border = hairline_color(cx);
        let muted_fg = theme.muted_foreground;

        let well_h = match slot {
            ArtSlot::Cover | ArtSlot::Background => ROW1_WELL_H,
            ArtSlot::Wide | ArtSlot::Logo | ArtSlot::Icon => ROW2_WELL_H,
        };
        let decode_rem = match slot {
            ArtSlot::Cover => 12.0,
            ArtSlot::Background => 36.0,
            ArtSlot::Wide => 22.0,
            ArtSlot::Logo => 18.0,
            ArtSlot::Icon => 6.0,
        };
        let contain = matches!(slot, ArtSlot::Logo | ArtSlot::Icon);
        let stage_bg = if slot == ArtSlot::Logo {
            // Keep Logo on a dark neutral stage in both Dark and Light themes so
            // white transparent title art stays legible.
            if is_dark {
                theme.background
            } else {
                theme.foreground.opacity(0.90)
            }
        } else {
            theme.muted
        };
        let empty_icon_fg = if slot == ArtSlot::Logo && !is_dark {
            theme.background.opacity(0.55)
        } else {
            muted_fg
        };

        let image =
            url.map(|u| art_image(u, physical_width(Rems(decode_rem), window), contain, cx));

        let inner: AnyElement = match slot {
            ArtSlot::Icon => {
                let icon_box = div()
                    .size(rems(5.0))
                    .rounded(radius_lg)
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .justify_center();
                let icon_el = match image {
                    Some(ArtImage::Ready(img)) => icon_box
                        .child(img.size_full().object_fit(ObjectFit::Contain))
                        .into_any_element(),
                    Some(ArtImage::Loading) => icon_box.child(art_loading()).into_any_element(),
                    _ => icon_box
                        .border_1()
                        .border_color(border)
                        .text_color(empty_icon_fg)
                        .child(Icon::new(IconName::ImageOff))
                        .into_any_element(),
                };
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon_el)
                    .into_any_element()
            }
            _ => match image {
                Some(ArtImage::Ready(img)) => div()
                    .size_full()
                    .when(contain, |f| f.p_4())
                    .child(img.size_full().object_fit(if contain {
                        ObjectFit::Contain
                    } else {
                        ObjectFit::Cover
                    }))
                    .into_any_element(),
                Some(ArtImage::Loading) => {
                    div().size_full().child(art_loading()).into_any_element()
                }
                _ => v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .text_color(empty_icon_fg)
                    .child(Icon::new(IconName::ImageOff))
                    .into_any_element(),
            },
        };

        // Optional live composite: render the game's Logo over the Background
        // hero with a subtle bottom scrim matching the Game Page.
        let composite_overlay: Option<AnyElement> = logo_overlay.and_then(|u| {
            match art_image(u, physical_width(Rems(18.0), window), true, cx) {
                ArtImage::Ready(img) => Some(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(transparent_black(), 0.35),
                            linear_color_stop(black().opacity(0.76), 1.0),
                        ))
                        .flex()
                        .items_end()
                        .justify_start()
                        .p_4()
                        .child(
                            div()
                                .max_w(rems(18.0))
                                .max_h(rems(5.5))
                                .child(img.size_full().object_fit(ObjectFit::Contain)),
                        )
                        .into_any_element(),
                ),
                _ => None,
            }
        });

        let well_tip = if online {
            t("settings.art.search_online")
        } else {
            t("settings.art.choose_file")
        };

        let well = div()
            .id(ElementId::Name(format!("art-well-{name}").into()))
            .relative()
            .when(slot == ArtSlot::Cover && !wide_layout, |d| {
                // Keep exact 2:3 portrait proportion even when Cover stacks full-width.
                d.w(rems(11.0)).mx_auto()
            })
            .when(slot != ArtSlot::Cover || wide_layout, |d| d.w_full())
            .h(rems(well_h))
            .overflow_hidden()
            .rounded(radius)
            .bg(stage_bg)
            .border_1()
            .border_color(border)
            .cursor_pointer()
            .hover(move |s| s.border_color(ring))
            .focus(move |s| s.border_color(ring))
            .keyboard_focusable(cx)
            .tooltip(move |window, cx| plain_tooltip(well_tip.clone(), window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                if online {
                    this.search_online(slot, window, cx);
                } else {
                    this.choose_file(slot, window, cx);
                }
            }))
            .child(inner)
            .children(composite_overlay);

        well.into_any_element()
    }
}
