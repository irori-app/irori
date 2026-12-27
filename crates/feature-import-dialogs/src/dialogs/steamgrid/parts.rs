//! Sub-views and visual helpers for the online Art Picker dialog:
//! inline SteamGridDB API key card, LaunchBox setup card, game disambiguation
//! rows, source sub-filter pills, and virtualized image tiles.

use gpui_kit::AppContext as _;
use gpui_kit::assets::IconName;

struct ArtworkZoom {
    url: String,
    alpha: bool,
    dims: Option<SharedString>,
    ratio: f32,
}
impl gpui_kit::Render for ArtworkZoom {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = (18. * self.ratio).min(24.);
        let height = width / self.ratio;
        let image = art_img(
            &self.url,
            physical_width(rems(width), window),
            self.alpha,
            cx,
        );
        v_flex()
            .rounded_lg()
            .shadow_lg()
            .bg(cx.theme().popover)
            .p_2()
            .gap_1()
            .items_center()
            .children(image.map(|img| {
                img.w(rems(width))
                    .h(rems(height))
                    .object_fit(ObjectFit::Contain)
                    .rounded_md()
            }))
            .text_xs()
            .children(self.dims.clone())
    }
}
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Rems, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, rems,
};
use irori_ui::components::{
    Pill, PillTone, SectionCard, StoreLogo, art_img, icon_capsule, physical_width,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;
use irori_ui::tooltip::info_tip;

use super::super::{
    CapsuleBtnExt as _, error_xs, muted_xs, outline_btn, primary_btn, selectable_pill,
};
use super::{
    API_KEY_PAGE, ArtAnimationFilter, ArtKind, ArtKindExt as _, ArtPicker, ArtPickerEvent,
    ArtSource, ArtSourceExt as _, Found, source_counts,
};

/// Cap a tile caption in characters so it fits under a thumbnail without
/// needing a nested `overflow_hidden()` mask inside the scrolled picker.
pub(super) fn ellipsize_caption(text: SharedString, max_chars: usize) -> SharedString {
    if max_chars == 0 || text.chars().count() <= max_chars {
        return text;
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    while out.ends_with(' ') {
        out.pop();
    }
    out.push('…');
    out.into()
}

/// Source pill leading icon (`StoreLogo::Steam` for Steam, bundled Lucide icons otherwise).
pub(super) fn source_icon(source: ArtSource, color: gpui_kit::Hsla) -> AnyElement {
    if source == ArtSource::Steam
        && let Some(logo) = StoreLogo::of_runner(&irori_core::Runner::Steam)
    {
        return logo.icon().xsmall().text_color(color).into_any_element();
    }
    let icon = match source {
        ArtSource::All => IconName::Layers,
        ArtSource::Steam | ArtSource::LaunchBox | ArtSource::Lutris => IconName::Gamepad2,
        ArtSource::GameDb => IconName::DatabaseBackup,
        ArtSource::SteamGridDb => IconName::LayoutGrid,
        ArtSource::Igdb => IconName::DatabaseBackup,
        ArtSource::Vndb => IconName::BookOpen,
        ArtSource::ScreenScraper | ArtSource::Web => IconName::Globe,
    };
    Icon::new(icon)
        .xsmall()
        .text_color(color)
        .into_any_element()
}

/// Whether dimensions `(w, h)` qualify for the compact `HD` pill on a tile.
fn is_hd_art(kind: ArtKind, w: u32, h: u32) -> bool {
    match kind {
        ArtKind::Cover => w >= 600 && h >= 850,
        ArtKind::Square | ArtKind::Icon => w >= 512 && h >= 512,
        ArtKind::Wide => w >= 920 && h >= 430,
        ArtKind::Background => w >= 1280 && h >= 400,
        ArtKind::Logo => w >= 600,
    }
}

impl ArtPicker {
    pub(super) fn render_no_key(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let can_save = !self.sgdb_key_input.read(cx).value().trim().is_empty() && !self.saving_key;

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .flex_wrap()
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .min_w_0()
                    .child(icon_halo(IconName::KeyRound, c.primary, rems(2.2), cx))
                    .child(
                        v_flex()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .child(t("library.art.no_key.card_title")),
                                    )
                                    .child(info_tip(
                                        "sgdb-key-info",
                                        t("library.art.no_key.tooltip"),
                                        cx,
                                    )),
                            )
                            .child(muted_xs(t("library.art.no_key.card_hint"), cx)),
                    ),
            )
            .child(
                outline_btn(
                    "sgdb-api-page",
                    t("library.art.no_key.open_page"),
                    |_, _, cx| cx.open_url(API_KEY_PAGE),
                )
                .with_icon(IconName::ExternalLink),
            )
            .into_any_element();

        let input_row = v_flex()
            .gap_1p5()
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().min_w_0().child(icon_capsule(
                        &self.sgdb_key_input,
                        IconName::Lock,
                        false,
                        false,
                        window,
                        cx,
                    )))
                    .child(
                        primary_btn(
                            "sgdb-save-key",
                            t("library.art.no_key.save_and_search"),
                            cx.listener(|this, _, w, cx| this.save_sgdb_key(w, cx)),
                        )
                        .with_size(Size::Medium)
                        .with_icon(IconName::Check)
                        .with_disabled(!can_save),
                    ),
            )
            .when_some(self.key_error.clone(), |col, err| {
                col.child(error_xs(err, cx))
            })
            .into_any_element();

        SectionCard::new()
            .padded(true)
            .row(header)
            .row(input_row)
            .into_any_element()
    }

    pub(super) fn render_no_launchbox(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let intro = h_flex()
            .items_center()
            .gap_3()
            .child(icon_halo(IconName::Gamepad2, c.info, rems(2.2), cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .text_color(c.muted)
                    .child(t("library.art.launchbox.intro")),
            )
            .into_any_element();
        let action = h_flex()
            .justify_end()
            .child(
                primary_btn(
                    "launchbox-download",
                    t("library.art.launchbox.download"),
                    cx.listener(|this, _, _, cx| this.download_launchbox(cx)),
                )
                .with_icon(IconName::ArrowDown),
            )
            .into_any_element();
        SectionCard::new()
            .padded(true)
            .row(intro)
            .row(action)
            .into_any_element()
    }

    pub(super) fn render_games(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let (hover_bg, hover_bd) = (c.primary.opacity(0.14), c.primary.opacity(0.5));
        let rows = self.found.games.iter().enumerate().map(|(ix, game)| {
            let chosen = game.clone();
            div()
                .id(ElementId::Name(format!("sgdb-game-{ix}").into()))
                .cursor_pointer()
                .w_full()
                .px_3()
                .py_2()
                .rounded_full()
                .bg(c.secondary.opacity(0.4))
                .border_1()
                .border_color(c.hairline)
                .hover(move |s| s.bg(hover_bg).border_color(hover_bd))
                .on_click(cx.listener(move |this, _, _, cx| this.load_images(chosen.clone(), cx)))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2p5()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap_2p5()
                                .child(icon_halo(IconName::Gamepad2, c.info, rems(1.55), cx))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_sm()
                                        .font_medium()
                                        .truncate()
                                        .child(game.name.clone()),
                                ),
                        )
                        .child(
                            Icon::new(IconName::ChevronRight)
                                .xsmall()
                                .text_color(c.muted)
                                .flex_shrink_0(),
                        ),
                )
        });
        v_flex()
            .gap_1p5()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .pb_1()
                    .child(muted_xs(t("library.art.choose_game"), cx).font_semibold())
                    .child(Pill::neutral(self.found.games.len().to_string().into()).mono()),
            )
            .children(rows)
            .into_any_element()
    }

    /// Compact pills to filter SteamGridDB results by All / Static / Animated.
    pub(super) fn render_animation_filter(
        &self,
        found: &[Found],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let has_sgdb = self.source == ArtSource::SteamGridDb
            || found.iter().any(|f| f.source == ArtSource::SteamGridDb);
        if !has_sgdb {
            return None;
        }
        let row = h_flex()
            .gap_1()
            .flex_wrap()
            .children(ArtAnimationFilter::ALL.into_iter().map(|mode| {
                selectable_pill(
                    SharedString::from(format!("art-anim-{}", mode.slug())),
                    mode.label(),
                    self.anim_filter == mode,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.set_anim_filter(mode, cx)))
            }));
        Some(row.into_any_element())
    }

    /// Compact tonal pills that filter results to one source when several found matches.
    pub(super) fn render_source_filter(
        &self,
        found: &[Found],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let counts = source_counts(found);
        if counts.is_empty() {
            return None;
        }
        let count_label = |name: SharedString, n: usize| {
            t_args(
                "library.art.source_count",
                &[("source", &name), ("count", &n.to_string())],
            )
        };
        let pill = |id: SharedString, filter: Option<ArtSource>, label: SharedString| {
            selectable_pill(id, label, self.filter == filter, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.set_filter(filter);
                    cx.notify();
                },
            ))
        };
        let mut row = h_flex().gap_1p5().flex_wrap().child(pill(
            "art-filter-all".into(),
            None,
            count_label(ArtSource::All.name(), found.len()),
        ));
        for (source, n) in counts {
            row = row.child(pill(
                format!("art-filter-{}", source.slug()).into(),
                Some(source),
                count_label(source.name(), n),
            ));
        }
        Some(row.into_any_element())
    }

    /// Render a single tile for the virtualized picker rows.
    pub(super) fn render_image_tile(
        &self,
        ix: usize,
        f: &Found,
        any_caption: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (w, h) = self.kind.thumb_rem();
        let width: Rems = rems(w);
        let max_caption_chars = ((w * 2.4).round() as usize).max(12);
        let pixels = physical_width(width, window);
        let cursor = self.cursor.filter(|_| self.focus.is_focused(window));
        let c = UiColors::of(cx);
        let (radius, ring, mono_font) = {
            let theme = cx.theme();
            (theme.radius, theme.ring, theme.mono_font_family.clone())
        };
        let (hover_bg, hover_bd, active_bg) = (
            c.primary.opacity(0.14),
            c.primary.opacity(0.55),
            c.primary.opacity(0.24),
        );

        let image = &f.image;
        let dims = self.sizes.get(&image.url).copied();
        let size = dims.map(|(w, h)| {
            t_args(
                "library.art.size",
                &[("width", &w.to_string()), ("height", &h.to_string())],
            )
        });
        let zoom_url = image.thumb.clone();
        let zoom_size = size.clone();
        let ratio = dims
            .filter(|&(x, y)| x > 0 && y > 0)
            .map_or(w / h, |(x, y)| x as f32 / y as f32)
            .clamp(0.4, 4.);
        let hd = dims.is_some_and(|(w, h)| is_hd_art(self.kind, w, h));
        let caption = self.captions.get(&image.url).cloned();
        let label = match &caption {
            Some(cap) => t_args(
                "library.art.image_label_captioned",
                &[("number", &(ix + 1).to_string()), ("caption", cap)],
            ),
            None => t_args(
                "library.art.image_label",
                &[("number", &(ix + 1).to_string())],
            ),
        };
        let keep_alpha = matches!(self.kind, ArtKind::Logo | ArtKind::Icon);
        let is_animated = f.source == ArtSource::SteamGridDb && image.is_animated();
        let tile_active = cursor == Some(ix) || self.hovered_tile == Some(ix);
        let url = image.url.clone();
        let selected = self
            .selection
            .as_ref()
            .is_some_and(|v| v.read(cx).value().trim() == url);
        let frame = Self::render_tile_frame(
            image,
            (width, rems(h), pixels, radius),
            keep_alpha,
            is_animated,
            tile_active,
            cx,
        );
        let tile = gpui_kit::base::Button::new(ElementId::Name(format!("sgdb-image-{ix}").into()))
            .cursor_pointer()
            .rounded(rems(0.68))
            .p_1()
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .hover(move |s| s.bg(hover_bg).border_color(hover_bd))
            .active(move |s| s.bg(active_bg))
            .accessibility_label(label)
            .child(
                v_flex()
                    .w(width)
                    .gap_1()
                    .child(frame)
                    .when(any_caption, |el| {
                        el.child(
                            div()
                                .h(rems(1.))
                                .min_w_0()
                                .text_xs()
                                .text_color(c.muted)
                                .whitespace_nowrap()
                                .children(
                                    caption.map(|cap| ellipsize_caption(cap, max_caption_chars)),
                                ),
                        )
                    })
                    .child(
                        h_flex()
                            .min_h(rems(1.05))
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .child(
                                div()
                                    .font_family(mono_font)
                                    .text_xs()
                                    .text_color(c.muted)
                                    .whitespace_nowrap()
                                    .children(size),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .items_center()
                                    .when(is_animated, |row| {
                                        row.child(
                                            Pill::tonal(
                                                t("library.art.animated_badge"),
                                                PillTone::Primary,
                                            )
                                            .mono(),
                                        )
                                    })
                                    .when(hd, |row| {
                                        row.child(
                                            Pill::tonal("HD".into(), PillTone::Success).mono(),
                                        )
                                    }),
                            ),
                    ),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.hovered_tile = Some(ix);
                } else if this.hovered_tile == Some(ix) {
                    this.hovered_tile = None;
                } else {
                    return;
                }
                cx.notify();
            }))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(ArtPickerEvent::Picked(url.clone()))));
        div()
            .rounded(rems(0.75))
            .border_2()
            .relative()
            .border_color(if selected {
                c.primary
            } else if cursor == Some(ix) {
                ring
            } else {
                gpui_kit::transparent_black()
            })
            .id(("art-zoom", ix))
            .debug_selector(move || format!("art-result-{ix}"))
            .tooltip(move |_, cx| {
                cx.new(|_| ArtworkZoom {
                    url: zoom_url.clone(),
                    alpha: keep_alpha,
                    dims: zoom_size.clone(),
                    ratio,
                })
                .into()
            })
            .child(tile)
            .when(selected, |el| {
                el.child(
                    div()
                        .absolute()
                        .top_2()
                        .right_2()
                        .rounded_full()
                        .bg(c.primary)
                        .text_color(c.bg)
                        .p_1()
                        .child(Icon::new(IconName::Check).small()),
                )
            })
            .into_any_element()
    }

    fn render_tile_frame(
        image: &irori_extras::steamgrid::SgdbImage,
        geom: (Rems, Rems, u32, gpui_kit::Pixels),
        keep_alpha: bool,
        is_animated: bool,
        tile_active: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let (width, height, pixels, radius) = geom;
        let c = UiColors::of(cx);
        let thumb = art_img(&image.thumb, pixels, keep_alpha, cx);
        let fit = || {
            if keep_alpha {
                ObjectFit::Contain
            } else {
                ObjectFit::Cover
            }
        };
        let anim_overlay = is_animated
            .then(|| {
                irori_ui::animated_backdrop::animated_art_overlay(
                    &image.url,
                    (pixels, pixels.saturating_mul(2)),
                    tile_active,
                    radius,
                    fit(),
                    1.0,
                    cx,
                )
            })
            .flatten();
        // Avoid nested `overflow_hidden()` inside the scrolled grid so GPUI's
        // `cover_bounds` doesn't leak off-screen rows below the dialog.
        div()
            .relative()
            .w(width)
            .h(height)
            .rounded(radius)
            .border_1()
            .border_color(c.hairline)
            .bg(c.muted_bg)
            .map(|el| match thumb {
                Some(img) => el
                    .child(img.size_full().rounded(radius).object_fit(fit()))
                    .children(anim_overlay),
                None => el.child(
                    v_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .text_color(c.muted)
                        .child(Icon::new(IconName::Image)),
                ),
            })
    }

    /// Where the pictures come from, for the compact attribution pill.
    pub(super) fn attribution(&self) -> SharedString {
        let names: String = match self.source {
            ArtSource::All => self
                .searchable()
                .into_iter()
                .map(|s| s.name().to_string())
                .collect::<Vec<_>>()
                .join(", "),
            other => other.name().to_string(),
        };
        t_args("library.art.attribution_sources", &[("sources", &names)])
    }
}
