//! Sub-views and visual helpers for the online Art Picker dialog:
//! inline SteamGridDB API key card, LaunchBox setup card, game disambiguation
//! rows, source sub-filter pills, and virtualized image tiles.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Rems, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, px, rems,
};
use irori_ui::components::{StoreLogo, art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use super::super::collection_look::capsule_input;
use super::{API_KEY_PAGE, ArtKind, ArtPicker, ArtPickerEvent, ArtSource, Found, source_counts};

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
        && let Some(logo) = StoreLogo::of_runner(irori_core::Runner::Steam)
    {
        return logo.icon().xsmall().text_color(color).into_any_element();
    }
    let icon = match source {
        ArtSource::All => IconName::Layers,
        ArtSource::Steam => IconName::Gamepad2,
        ArtSource::SteamGridDb => IconName::LayoutGrid,
        ArtSource::Igdb => IconName::DatabaseBackup,
        ArtSource::LaunchBox => IconName::Gamepad2,
        ArtSource::Vndb => IconName::BookOpen,
        ArtSource::Web => IconName::Globe,
    };
    Icon::new(icon)
        .xsmall()
        .text_color(color)
        .into_any_element()
}

/// Circular tinted icon halo used in empty/setup cards and game rows.
pub(super) fn halo(
    icon: IconName,
    tone: gpui_kit::Hsla,
    size_rem: f32,
    large: bool,
    cx: &App,
) -> AnyElement {
    let surface = cx.theme().popover;
    let ink = irori_ui::style::legible(tone, &[surface], 4.5, cx);
    let icon_el = if large {
        Icon::new(icon).small().text_color(ink)
    } else {
        Icon::new(icon).xsmall().text_color(ink)
    };
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(rems(size_rem))
        .rounded_full()
        .flex_shrink_0()
        .bg(tone.opacity(0.16))
        .border_1()
        .border_color(tone.opacity(0.32))
        .child(icon_el)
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
        let theme = cx.theme();
        let border = hairline_color(cx);
        let muted = theme.muted_foreground;
        let key_value = self.sgdb_key_input.read(cx).value();
        let can_save = !key_value.trim().is_empty() && !self.saving_key;

        v_flex()
            .w_full()
            .p_4()
            .gap_3p5()
            .rounded(px(14.))
            .bg(theme.secondary.opacity(0.45))
            .border_1()
            .border_color(border)
            .child(
                h_flex()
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
                            .child(halo(IconName::KeyRound, theme.primary, 2.2, true, cx))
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
                                            .child(
                                                Button::new("sgdb-key-info")
                                                    .xsmall()
                                                    .ghost()
                                                    .rounded_full()
                                                    .icon(IconName::Info)
                                                    .tooltip(t("library.art.no_key.tooltip")),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .child(t("library.art.no_key.card_hint")),
                                    ),
                            ),
                    )
                    .child(
                        Button::new("sgdb-api-page")
                            .small()
                            .outline()
                            .rounded_full()
                            .icon(IconName::ExternalLink)
                            .label(t("library.art.no_key.open_page"))
                            .on_click(|_, _, cx| cx.open_url(API_KEY_PAGE)),
                    ),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .items_center()
                            .child(
                                div().flex_1().min_w_0().child(capsule_input(
                                    &self.sgdb_key_input,
                                    Some(
                                        Icon::new(IconName::Lock)
                                            .xsmall()
                                            .text_color(muted)
                                            .into_any_element(),
                                    ),
                                    false,
                                    false,
                                    window,
                                    cx,
                                )),
                            )
                            .child(
                                Button::new("sgdb-save-key")
                                    .primary()
                                    .rounded_full()
                                    .icon(IconName::Check)
                                    .label(t("library.art.no_key.save_and_search"))
                                    .disabled(!can_save)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.save_sgdb_key(window, cx)
                                    })),
                            ),
                    )
                    .when_some(self.key_error.clone(), |col, err| {
                        col.child(div().text_xs().text_color(theme.danger).child(err))
                    }),
            )
            .into_any_element()
    }

    pub(super) fn render_no_launchbox(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let border = hairline_color(cx);
        v_flex()
            .w_full()
            .p_4()
            .gap_3()
            .rounded(px(14.))
            .bg(theme.secondary.opacity(0.45))
            .border_1()
            .border_color(border)
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(halo(IconName::Gamepad2, theme.info, 2.2, true, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(t("library.art.launchbox.intro")),
                    ),
            )
            .child(
                h_flex().justify_end().child(
                    Button::new("launchbox-download")
                        .primary()
                        .small()
                        .rounded_full()
                        .icon(IconName::ArrowDown)
                        .label(t("library.art.launchbox.download"))
                        .on_click(cx.listener(|this, _, _, cx| this.download_launchbox(cx))),
                ),
            )
            .into_any_element()
    }

    pub(super) fn render_games(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let border = hairline_color(cx);
        let muted = theme.muted_foreground;
        let hover_bg = theme.primary.opacity(0.14);
        let hover_bd = theme.primary.opacity(0.5);
        let rows = self.games.iter().enumerate().map(|(ix, game)| {
            let chosen = game.clone();
            div()
                .id(ElementId::Name(format!("sgdb-game-{ix}").into()))
                .cursor_pointer()
                .w_full()
                .px_3()
                .py_2()
                .rounded_full()
                .bg(theme.secondary.opacity(0.4))
                .border_1()
                .border_color(border)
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
                                .child(halo(IconName::Gamepad2, theme.info, 1.55, false, cx))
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
                                .text_color(muted)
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
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(t("library.art.choose_game")),
                    )
                    .child(
                        div()
                            .px_2()
                            .py(px(1.))
                            .rounded_full()
                            .bg(theme.secondary.opacity(0.5))
                            .border_1()
                            .border_color(border)
                            .font_family(theme.mono_font_family.clone())
                            .text_xs()
                            .text_color(muted)
                            .child(self.games.len().to_string()),
                    ),
            )
            .children(rows)
            .into_any_element()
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
        let theme = cx.theme();
        let surface = theme.popover;
        let border = hairline_color(cx);
        let primary_ink = irori_ui::style::legible(theme.primary, &[surface], 4.5, cx);
        let muted = theme.muted_foreground;

        let pill = |id: &'static str, filter: Option<ArtSource>, label: SharedString| {
            let active = self.filter == filter;
            div()
                .id(id)
                .cursor_pointer()
                .px_2p5()
                .py(px(3.))
                .rounded_full()
                .border_1()
                .text_xs()
                .font_medium()
                .when(active, |el| {
                    el.bg(theme.primary.opacity(0.16))
                        .border_color(theme.primary.opacity(0.55))
                        .text_color(primary_ink)
                })
                .when(!active, |el| {
                    el.bg(theme.secondary.opacity(0.4))
                        .border_color(border)
                        .text_color(muted)
                        .hover(|s| {
                            s.bg(theme.secondary.opacity(0.75))
                                .text_color(theme.foreground)
                        })
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.filter = filter;
                    this.cursor = None;
                    cx.notify();
                }))
                .child(label)
        };
        let count = |name: SharedString, n: usize| {
            t_args(
                "library.art.source_count",
                &[("source", &name), ("count", &n.to_string())],
            )
        };
        let mut row = h_flex().gap_1p5().flex_wrap().child(pill(
            "art-filter-all",
            None,
            count(ArtSource::All.name(), found.len()),
        ));
        for (source, n) in counts {
            let id = match source {
                ArtSource::Steam => "art-filter-steam",
                ArtSource::Igdb => "art-filter-igdb",
                ArtSource::LaunchBox => "art-filter-launchbox",
                ArtSource::Vndb => "art-filter-vndb",
                ArtSource::Web => "art-filter-web",
                _ => "art-filter-sgdb",
            };
            row = row.child(pill(id, Some(source), count(source.name(), n)));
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
        let (
            radius,
            muted_bg,
            muted,
            ring,
            hover_bg,
            hover_bd,
            active_bg,
            hd_bg,
            hd_ink,
            mono_font,
        ) = {
            let theme = cx.theme();
            let surface = theme.popover;
            (
                theme.radius,
                theme.muted,
                theme.muted_foreground,
                theme.ring,
                theme.primary.opacity(0.14),
                theme.primary.opacity(0.55),
                theme.primary.opacity(0.24),
                theme.success.opacity(0.15),
                irori_ui::style::legible(theme.success, &[surface], 4.5, cx),
                theme.mono_font_family.clone(),
            )
        };
        let border = hairline_color(cx);

        let image = &f.image;
        let dims = self.sizes.get(&image.url).copied();
        let size = dims.map(|(w, h)| {
            t_args(
                "library.art.size",
                &[("width", &w.to_string()), ("height", &h.to_string())],
            )
        });
        let hd = dims.is_some_and(|(w, h)| is_hd_art(self.kind, w, h));
        let caption = self.captions.get(&image.url).cloned();
        let label = match &caption {
            Some(c) => t_args(
                "library.art.image_label_captioned",
                &[("number", &(ix + 1).to_string()), ("caption", c)],
            ),
            None => t_args(
                "library.art.image_label",
                &[("number", &(ix + 1).to_string())],
            ),
        };
        let keep_alpha = matches!(self.kind, ArtKind::Logo | ArtKind::Icon);
        let thumb = art_img(&image.thumb, pixels, keep_alpha, cx);
        let url = image.url.clone();
        // Avoid nested `overflow_hidden()` inside the scrolled grid: GPUI's
        // `cover_bounds` expands an empty intersected content mask at a
        // fractional y coordinate to a 1px strip, leaking off-screen rows
        // below the dialog. `Img` already clips `ObjectFit::Cover` and
        // applies `rounded(radius)` directly.
        let frame = div()
            .w(width)
            .h(rems(h))
            .rounded(radius)
            .border_1()
            .border_color(border)
            .bg(muted_bg)
            .map(|el| match thumb {
                Some(img) => el.child(img.size_full().rounded(radius).object_fit(if keep_alpha {
                    ObjectFit::Contain
                } else {
                    ObjectFit::Cover
                })),
                None => el.child(
                    v_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .text_color(muted)
                        .child(Icon::new(IconName::Image)),
                ),
            });
        let tile = gpui_kit::base::Button::new(ElementId::Name(format!("sgdb-image-{ix}").into()))
            .cursor_pointer()
            .rounded(px(11.))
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
                                .text_color(muted)
                                .whitespace_nowrap()
                                .children(caption.map(|c| ellipsize_caption(c, max_caption_chars))),
                        )
                    })
                    .child(
                        h_flex()
                            .h(rems(1.05))
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .child(
                                div()
                                    .font_family(mono_font.clone())
                                    .text_xs()
                                    .text_color(muted)
                                    .whitespace_nowrap()
                                    .children(size),
                            )
                            .when(hd, |row| {
                                row.child(
                                    div()
                                        .px_1()
                                        .rounded_full()
                                        .bg(hd_bg)
                                        .font_family(mono_font.clone())
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(hd_ink)
                                        .child("HD"),
                                )
                            }),
                    ),
            )
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(ArtPickerEvent::Picked(url.clone()))));
        div()
            .rounded(px(12.))
            .border_2()
            .border_color(if cursor == Some(ix) {
                ring
            } else {
                gpui_kit::transparent_black()
            })
            .child(tile)
            .into_any_element()
    }

    /// Where the pictures come from, for the compact attribution pill.
    pub(super) fn attribution(&self) -> SharedString {
        match self.source {
            ArtSource::Steam => t("library.art.attribution_steam"),
            ArtSource::SteamGridDb => t("library.art.attribution"),
            ArtSource::Igdb => t("library.art.attribution_igdb"),
            ArtSource::LaunchBox => t("library.art.attribution_launchbox"),
            ArtSource::Vndb => t("library.art.attribution_vndb"),
            ArtSource::Web => t("library.art.attribution_web"),
            ArtSource::All => {
                let searchable = self.searchable();
                if searchable == [ArtSource::SteamGridDb, ArtSource::Igdb] {
                    t("library.art.attribution_both")
                } else {
                    let names: Vec<SharedString> =
                        searchable.into_iter().map(ArtSource::name).collect();
                    t_args(
                        "library.art.attribution_sources",
                        &[("sources", &names.join(", "))],
                    )
                }
            }
        }
    }
}
