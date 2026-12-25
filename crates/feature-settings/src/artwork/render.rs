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
    ParentElement as _, Rems, StatefulInteractiveElement as _, Styled as _, StyledImage as _,
    Window, black, div, linear_color_stop, linear_gradient, rems, transparent_black,
};
use irori_core::{GameInfo, GameOverrides};
use irori_ui::art::physical_art_img;
use irori_ui::art_picker::{self, ArtSlot};
use irori_ui::components::{
    ArtImage, art_image, art_loading, label_with_tooltip, logo_with_media, physical_width,
};
use irori_ui::i18n::t;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::widgets::{CAPSULE_RADIUS, group_panel, neutral_pill_tag, semantic_pill_tag};

use super::ArtworkPanel;
use super::slots::{
    Source, accepts_screenshot, effective_physical_media, is_local_runner, override_of,
    show_physical_media_row, slot_hint, slot_id, slot_kind, slot_label, source_with_auto,
    store_art,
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
pub(super) const ROW2_WELL_H: f32 = 8.5;

struct SlotCardCtx<'a> {
    overrides: &'a GameOverrides,
    store: Option<&'a GameInfo>,
    logo_overlay: Option<&'a str>,
    media_candidates: &'a [String],
    wide_layout: bool,
}

struct WellSpec<'a> {
    slot: ArtSlot,
    url: Option<&'a str>,
    logo_overlay: Option<&'a str>,
    media_candidates: &'a [String],
    wide_layout: bool,
    online: bool,
}

pub(super) fn compact_art_btn(id: ElementId, icon: IconName, tip_key: &str) -> Button {
    let tip = t(tip_key);
    Button::new(id)
        .outline()
        .small()
        .compact()
        .rounded(CAPSULE_RADIUS)
        .icon(icon)
        .tooltip(tip.clone())
        .accessibility_label(tip)
}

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

        let show_physical = show_physical_media_row(
            self.id.runner,
            models(cx).settings.read(cx).app.physical_media_logos,
        );
        let media_candidates = if show_physical {
            effective_physical_media(overrides, store)
        } else {
            Vec::new()
        };
        let logo_url = self.effective_url(ArtSlot::Logo, overrides, store, cx);
        let ctx_of = |logo_overlay, wide_layout| SlotCardCtx {
            overrides,
            store,
            logo_overlay,
            media_candidates: &media_candidates,
            wide_layout,
        };

        let cover_card = self.render_slot_card(ArtSlot::Cover, ctx_of(None, wide_row1), window, cx);
        let bg_card = self.render_slot_card(
            ArtSlot::Background,
            ctx_of(logo_url.as_deref(), wide_row1),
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

        let wide_card =
            self.render_slot_card(ArtSlot::Wide, ctx_of(None, three_col_row2), window, cx);
        let logo_card =
            self.render_slot_card(ArtSlot::Logo, ctx_of(None, three_col_row2), window, cx);
        let icon_card =
            self.render_slot_card(ArtSlot::Icon, ctx_of(None, three_col_row2), window, cx);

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

        let physical_row = show_physical.then(|| {
            self.render_physical_media_row(overrides, store, &media_candidates, window, cx)
        });
        use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
        let view = cx.entity().downgrade();
        let online = art_picker::available(cx);
        let search = Button::new("art-search")
            .outline()
            .rounded_full()
            .icon(IconName::Search)
            .label(t("settings.art.search"))
            .disabled(!online)
            .dropdown_caret(true)
            .tooltip(t(if online {
                "settings.art.search_online"
            } else {
                "settings.art.search_unavailable"
            }))
            .dropdown_menu(move |mut menu, _, _| {
                for slot in [
                    ArtSlot::Cover,
                    ArtSlot::Background,
                    ArtSlot::Wide,
                    ArtSlot::Logo,
                    ArtSlot::Icon,
                ] {
                    let v = view.clone();
                    menu = menu.item(PopupMenuItem::new(slot_label(slot)).on_click(
                        move |_, w, cx| {
                            v.update(cx, |this, cx| this.search_online(slot, w, cx))
                                .ok();
                        },
                    ));
                }
                menu
            });
        let media_row = self.render_media_row(overrides, two_col_row2, window, cx);

        v_flex()
            .w_full()
            .max_w(rems(MAX_PANEL_REM))
            .gap_3p5()
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .flex_wrap()
                    .child(t("settings.game.section.artwork"))
                    .child(search),
            )
            .child(row1)
            .children(tray_row1)
            .child(row2)
            .children(tray_row2)
            .children(physical_row)
            .child(media_row)
            .child(self.render_footer(overrides, store, cx))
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
        let auto_art = backend(cx).learned_art_slot(&self.id, slot_kind(slot));
        let source = source_with_auto(
            overrides,
            store,
            slot,
            from_exe,
            self.exe_icon.is_some(),
            auto_art.is_some(),
        );
        match source {
            Source::Program => self.exe_icon.clone(),
            Source::Auto => auto_art,
            _ => override_of(overrides, slot)
                .or_else(|| store.and_then(|g| store_art(g, slot)))
                .map(str::to_string),
        }
    }

    fn render_slot_badge_cluster(
        &self,
        slot: ArtSlot,
        source: Source,
        overrides: &GameOverrides,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = slot_id(slot);
        let id = |part: &str| ElementId::Name(format!("art-{part}-{name}").into());
        let custom = matches!(source, Source::File | Source::Web);
        let is_auto = source == Source::Auto;
        let reset_label = t(
            if slot == ArtSlot::Icon || is_local_runner(self.id.runner) {
                "settings.art.use_default"
            } else {
                "settings.art.use_store"
            },
        );
        let clear_label = t("settings.art.clear_slot");
        let info_tone = UiColors::of(cx).info;
        let source_badge = match source {
            Source::Web => Some((
                id("badge-web"),
                t("settings.art.source.web"),
                semantic_pill_tag(t("settings.art.badge.web"), info_tone, cx),
            )),
            Source::File => Some((
                id("badge-file"),
                override_of(overrides, slot)
                    .map(|p| p.to_string().into())
                    .unwrap_or_else(|| t("settings.art.source.file")),
                semantic_pill_tag(t("settings.art.badge.file"), info_tone, cx),
            )),
            Source::Program => Some((
                id("badge-exe"),
                t("settings.art.source.program"),
                neutral_pill_tag(t("settings.art.badge.exe"), cx),
            )),
            Source::Auto => Some((
                id("badge-auto"),
                t("settings.art.source.auto"),
                neutral_pill_tag(t("settings.art.badge.auto"), cx),
            )),
            Source::Store | Source::None => None,
        };
        h_flex()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .when_some(source_badge, |row, (bid, tip, pill)| {
                row.child(
                    div()
                        .id(bid)
                        .tooltip(move |window, cx| {
                            irori_ui::tooltip::plain(tip.clone(), window, cx)
                        })
                        .child(pill),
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
            })
            .when(is_auto, |row| {
                row.child(
                    Button::new(id("clear-auto"))
                        .ghost()
                        .xsmall()
                        .compact()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::X)
                        .tooltip(clear_label.clone())
                        .accessibility_label(clear_label)
                        .on_click(cx.listener(move |this, _, _, cx| this.clear_slot(slot, cx))),
                )
            })
            .into_any_element()
    }

    fn render_slot_card(
        &self,
        slot: ArtSlot,
        ctx: SlotCardCtx<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let SlotCardCtx {
            overrides,
            store,
            logo_overlay,
            media_candidates,
            wide_layout,
        } = ctx;
        let name = slot_id(slot);
        let id = |part: &str| ElementId::Name(format!("art-{part}-{name}").into());
        let from_exe = models(cx).settings.read(cx).app.shortcut_icon_from_exe;
        let has_exe_icon = self.exe_icon.is_some();
        let auto_art = backend(cx).learned_art_slot(&self.id, slot_kind(slot));
        let source = source_with_auto(
            overrides,
            store,
            slot,
            from_exe,
            has_exe_icon,
            auto_art.is_some(),
        );
        let shown: Option<&str> = match source {
            Source::Program => self.exe_icon.as_deref(),
            Source::Auto => auto_art.as_deref(),
            _ => override_of(overrides, slot).or_else(|| store.and_then(|g| store_art(g, slot))),
        };
        let custom = matches!(source, Source::File | Source::Web);
        let info_tone = UiColors::of(cx).info;
        let show_exe_button = slot == ArtSlot::Icon && has_exe_icon && source != Source::Program;
        let online = art_picker::available(cx);
        let choosing = self.choosing == Some(slot);
        let badge_cluster = self.render_slot_badge_cluster(slot, source, overrides, cx);

        let can_preview_logo =
            slot == ArtSlot::Background && shown.is_some() && logo_overlay.is_some();

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .min_h(rems(1.5))
            .child(label_with_tooltip(
                slot_label(slot),
                Some((format!("art-{name}").into(), slot_hint(slot))),
                cx,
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
            WellSpec {
                slot,
                url: shown,
                logo_overlay: logo_overlay.filter(|_| self.preview_logo),
                media_candidates,
                wide_layout,
                online,
            },
            window,
            cx,
        );

        let actions = h_flex()
            .items_center()
            .gap_1p5()
            .flex_wrap()
            .child(
                compact_art_btn(id("file"), IconName::FolderOpen, "settings.art.choose_file")
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.choose_file(slot, window, cx)),
                    ),
            )
            .when(accepts_screenshot(slot), |row| {
                row.child(
                    compact_art_btn(id("shot"), IconName::Camera, "settings.art.use_screenshot")
                        .selected(choosing)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.choose_screenshot(slot, window, cx)
                        })),
                )
            })
            .when(show_exe_button, |row| {
                row.child(
                    compact_art_btn(id("exe"), IconName::AppWindow, "settings.art.use_exe_icon")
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

    fn render_well(
        &self,
        spec: WellSpec<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let WellSpec {
            slot,
            url,
            logo_overlay,
            media_candidates,
            wide_layout,
            online,
        } = spec;
        let name = slot_id(slot);
        let c = UiColors::of(cx);
        let th = cx.theme();
        let (is_dark, radius, radius_lg, ring) =
            (th.mode.is_dark(), th.radius, th.radius_lg, th.ring);

        let (well_h, decode_rem) = match slot {
            ArtSlot::Cover => (ROW1_WELL_H, 12.0),
            ArtSlot::Background => (ROW1_WELL_H, 36.0),
            ArtSlot::Wide => (ROW2_WELL_H, 22.0),
            ArtSlot::Logo => (ROW2_WELL_H, 18.0),
            ArtSlot::Icon => (ROW2_WELL_H, 6.0),
        };
        let contain = matches!(slot, ArtSlot::Logo | ArtSlot::Icon);
        let stage_bg = if slot == ArtSlot::Logo {
            if is_dark { c.bg } else { c.fg.opacity(0.90) }
        } else {
            c.muted_bg
        };
        let empty_icon_fg = if slot == ArtSlot::Logo && !is_dark {
            c.bg.opacity(0.55)
        } else {
            c.muted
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
                        .border_color(c.hairline)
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

        let composite_overlay: Option<AnyElement> = logo_overlay.and_then(|u| {
            let media_img =
                physical_art_img(media_candidates, physical_width(Rems(10.0), window), cx);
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
                        .child(logo_with_media(img, media_img, 5.0, 18.0, false, None))
                        .into_any_element(),
                ),
                _ => None,
            }
        });

        let well_tip = t(if online {
            "settings.art.search_online"
        } else {
            "settings.art.choose_file"
        });

        div()
            .id(ElementId::Name(format!("art-well-{name}").into()))
            .relative()
            .when(slot == ArtSlot::Cover && !wide_layout, |d| {
                d.w(rems(11.0)).mx_auto()
            })
            .when(slot != ArtSlot::Cover || wide_layout, |d| d.w_full())
            .h(rems(well_h))
            .overflow_hidden()
            .rounded(radius)
            .bg(stage_bg)
            .border_1()
            .border_color(c.hairline)
            .cursor_pointer()
            .hover(move |s| s.border_color(ring))
            .focus(move |s| s.border_color(ring))
            .keyboard_focusable(cx)
            .tooltip(move |window, cx| irori_ui::tooltip::plain(well_tip.clone(), window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                if online {
                    this.search_online(slot, window, cx);
                } else {
                    this.choose_file(slot, window, cx);
                }
            }))
            .child(inner)
            .children(composite_overlay)
            .into_any_element()
    }
}
