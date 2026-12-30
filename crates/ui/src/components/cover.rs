use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, Entity, Hsla, Img, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement, Pixels, Rems, RenderOnce, Resource, SharedString, Styled, StyledImage as _,
    Window, div, img, linear_color_stop, linear_gradient, px, rems, rgb,
};
use irori_core::GameInfo;
use irori_settings_schema::{CoverCorners, CoverShape};
use irori_ui_kit::components::icon_side;
pub use irori_ui_kit::components::{
    art_loading, art_missing, missing_art_fill, program_icon_cover,
};

use crate::art::{Art, LruImageCache, art_store};
use crate::motion::fade_in;

/// What there is to show for a piece of art right now.
// Built and consumed within one render, so the size of `Img` costs nothing.
#[allow(
    clippy::large_enum_variant,
    reason = "enum variant is short-lived or matches upstream layout"
)]
pub enum ArtImage {
    Ready(Img),
    /// Being downloaded or thumbnailed; observers of the art store re-render.
    Loading,
    /// No URL, or the download or decode failed.
    Missing,
}

/// Thumbnail of `url` at `width` physical pixels, starting its production when
/// it is not on disk yet. `keep_alpha` for logos.
pub fn art_image(url: &str, width: u32, keep_alpha: bool, cx: &mut App) -> ArtImage {
    match art_store(cx).update(cx, |s, cx| s.get(url, width, keep_alpha, cx)) {
        Art::Ready(path) => ArtImage::Ready(img(path)),
        Art::Loading => ArtImage::Loading,
        Art::Missing => ArtImage::Missing,
    }
}

/// Start decoding `game`'s hero thumbnail into `cache` on the background pool
/// before frame 1 paints when the thumbnail is already on disk.
pub fn prefetch_hero_art(
    game: Option<&Arc<GameInfo>>,
    width: u32,
    cache: &Entity<LruImageCache>,
    cx: &mut App,
) {
    if let Some(url) = game.and_then(|g| g.hero_art())
        && let Art::Ready(path) = art_store(cx).update(cx, |s, cx| s.get(url, width, false, cx))
    {
        cache.update(cx, |c, cx| c.prefetch(Resource::Path(path), cx));
    }
}

/// Alpha-trimmed game logo at `width` physical pixels. When `allow_fetch` is
/// `false`, returns `Ready` only for already-cached logos and `Loading`
/// otherwise (preventing network churn and text flashes during fast scroll).
pub fn art_logo_image(url: &str, width: u32, allow_fetch: bool, cx: &mut App) -> ArtImage {
    match art_store(cx).update(cx, |s, cx| s.get_logo(url, width, allow_fetch, cx)) {
        Art::Ready(path) => ArtImage::Ready(img(path)),
        Art::Loading => ArtImage::Loading,
        Art::Missing => ArtImage::Missing,
    }
}

/// Non-blocking lookup of a trimmed logo's `height / width` aspect ratio.
pub fn art_logo_aspect(url: &str, cx: &App) -> Option<f32> {
    crate::art::try_art_store(cx).and_then(|s| s.read(cx).logo_aspect(url))
}

/// Non-blocking lookup of a trimmed logo's perceptual lightness tone.
pub fn art_logo_tone(url: &str, cx: &App) -> Option<crate::art::LogoTone> {
    crate::art::try_art_store(cx).and_then(|s| s.read(cx).logo_tone(url))
}

/// Thumbnail of `url` sized to fill a `width × height` physical-pixel container
/// under `ObjectFit::Cover` without upscaling either axis.
pub fn art_image_cover(
    url: &str,
    width: u32,
    height: u32,
    keep_alpha: bool,
    cx: &mut App,
) -> ArtImage {
    match art_store(cx).update(cx, |s, cx| s.get_cover(url, width, height, keep_alpha, cx)) {
        Art::Ready(path) => ArtImage::Ready(img(path)),
        Art::Loading => ArtImage::Loading,
        Art::Missing => ArtImage::Missing,
    }
}

/// Whether the thumbnail for these arguments arrived moments ago, so it
/// should fade in rather than pop.
pub fn art_is_fresh(url: &str, width: u32, keep_alpha: bool, cx: &mut App) -> bool {
    art_store(cx).update(cx, |s, _| s.is_fresh(url, width, keep_alpha))
}

/// Whether the `ObjectFit::Cover` thumbnail for these arguments arrived moments
/// ago, so it should fade in rather than pop.
pub fn art_is_fresh_cover(
    url: &str,
    width: u32,
    height: u32,
    keep_alpha: bool,
    cx: &mut App,
) -> bool {
    art_store(cx).update(cx, |s, _| s.is_fresh_cover(url, width, height, keep_alpha))
}

/// Art that fills its parent, fading in under `id` when it just arrived.
pub fn art_arrival(id: impl Into<ElementId>, fresh: bool, art: impl IntoElement) -> AnyElement {
    if fresh {
        fade_in(id, div().size_full().child(art))
    } else {
        art.into_any_element()
    }
}

/// Thumbnail of `url` at `width` physical pixels if it is ready, starting its
/// production otherwise. `keep_alpha` for logos.
pub fn art_img(url: &str, width: u32, keep_alpha: bool, cx: &mut App) -> Option<Img> {
    match art_image(url, width, keep_alpha, cx) {
        ArtImage::Ready(img) => Some(img),
        ArtImage::Loading | ArtImage::Missing => None,
    }
}

/// Thumbnail of `url` sized for `ObjectFit::Cover` inside `width × height`
/// physical pixels if ready, starting its production otherwise.
pub fn art_img_cover(
    url: &str,
    width: u32,
    height: u32,
    keep_alpha: bool,
    cx: &mut App,
) -> Option<Img> {
    match art_image_cover(url, width, height, keep_alpha, cx) {
        ArtImage::Ready(img) => Some(img),
        ArtImage::Loading | ArtImage::Missing => None,
    }
}

/// Thumbnail of a local file `path` resized to at most `width` physical pixels
/// via [`crate::art::ArtStore`], preventing full-resolution image decodes.
pub fn art_img_path(
    path: &std::path::Path,
    width: u32,
    keep_alpha: bool,
    cx: &mut App,
) -> Option<Img> {
    let url = path.to_str()?;
    art_img(url, width, keep_alpha, cx)
}

/// The icon of the game's own program, when it has one, it is ready and
/// the game has no cover art, for a stand-in cover `width` wide and `ratio`
/// times as tall. Starts producing the thumbnail when it isn't on disk yet.
pub fn program_icon_img(
    game: &GameInfo,
    width: Rems,
    ratio: f32,
    window: &Window,
    cx: &mut App,
) -> Option<Img> {
    if game.cover_art().is_some() {
        return None;
    }
    let url = game.program_icon.as_deref()?;
    let px = physical_width(icon_side(width, ratio), window);
    art_img(url, px, true, cx)
}

/// A `#rrggbb` colour of the systems catalog.
fn catalog_color(hex: &str) -> Option<Hsla> {
    let v = u32::from_str_radix(hex.strip_prefix('#')?, 16).ok()?;
    Some(rgb(v).into())
}

/// The generated cover of an emulated game without box art: the system's
/// colours, its short name and the title. Like box art, it carries its own
/// colours in every theme, with text that stays legible on them.
fn system_cover(
    system: &str,
    title: &SharedString,
    small: bool,
    compact_h: bool,
) -> Option<AnyElement> {
    let sys = irori_engines::systems::get(system)?;
    let (base, accent) = (
        catalog_color(&sys.colors[0])?,
        catalog_color(&sys.colors[1])?,
    );
    let text = if base.l > 0.6 {
        gpui_kit::black()
    } else {
        gpui_kit::white()
    };
    Some(
        v_flex()
            .size_full()
            .justify_between()
            .when_else(compact_h, |d| d.px_2().py_1().gap_0p5(), |d| d.p_3())
            .bg(linear_gradient(
                160.,
                linear_color_stop(base, 0.55),
                linear_color_stop(accent, 1.),
            ))
            .text_color(text)
            .child(
                div()
                    .when_else(
                        compact_h,
                        |d| d.text_size(rems(0.625)).line_height(rems(0.75)),
                        |d| d.text_xs(),
                    )
                    .font_bold()
                    .opacity(0.85)
                    .child(sys.short.clone()),
            )
            .child(
                div()
                    .debug_selector(|| "cover-placeholder-title".into())
                    .min_w_0()
                    .when_else(
                        compact_h,
                        |d| d.text_xs().line_height(rems(0.9)).truncate(),
                        |d| {
                            d.when_else(small, |d| d.text_sm(), |d| d.text_lg())
                                .line_clamp(4)
                        },
                    )
                    .font_bold()
                    .child(title.clone()),
            )
            .into_any_element(),
    )
}

/// Physical pixel width of a length in rems in this window.
pub fn physical_width(width: Rems, window: &Window) -> u32 {
    let logical: f32 = (window.rem_size() * width.0).into();
    (logical * window.scale_factor()).ceil() as u32
}

/// The corner radius of library covers in the user's `coverCorners`.
pub fn cover_radius(corners: CoverCorners, cx: &App) -> Pixels {
    let large = cx.theme().radius_lg;
    match corners {
        CoverCorners::Square => Pixels::ZERO,
        CoverCorners::Rounded => large,
        // At least a little rounder than the theme's, which may be square.
        CoverCorners::Round => (large * 2.).max(px(12.)),
    }
}

/// The art a cover of `shape` shows: box art for the usual 2:3 cover, the
/// store's square art for a square one, the wide hero art for a banner,
/// each falling back through the others the game has.
pub fn cover_art_for(game: &GameInfo, shape: CoverShape) -> Option<&str> {
    match shape {
        CoverShape::Portrait => game.cover_art(),
        CoverShape::Square => game
            .art_square
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| game.cover_art()),
        CoverShape::Banner => game.wide_cover_art(),
    }
}

/// A 2:3 cover tile. Pulses while its art loads; a game without cover art
/// gets its title on a quiet wash instead, under its program's icon when it
/// has one ([`program_icon_cover`]).
#[derive(IntoElement)]
pub struct GameCover {
    game: Arc<GameInfo>,
    width: Rems,
    shape: CoverShape,
    /// Set for art drawn whole in its own shape; 2:3 otherwise.
    height: Option<Rems>,
    radius: Option<Pixels>,
    /// Whether this cover is currently hovered, focused, selected, or hero.
    animated_active: bool,
}

impl GameCover {
    pub fn new(game: Arc<GameInfo>) -> Self {
        Self {
            game,
            width: rems(11.),
            shape: CoverShape::Portrait,
            height: None,
            radius: None,
            animated_active: false,
        }
    }

    /// Tile width; height follows the 2:3 cover ratio.
    pub fn width(mut self, width: Rems) -> Self {
        self.width = width;
        self
    }

    /// The cover's shape: which art it shows, and its height for its width.
    pub fn shape(mut self, shape: CoverShape) -> Self {
        self.shape = shape;
        self
    }

    /// Tile height, for art drawn whole in its own shape (sized to it by the
    /// caller); the 2:3 cover ratio otherwise.
    pub fn height(mut self, height: Rems) -> Self {
        self.height = Some(height);
        self
    }

    /// Corner radius; the theme's large radius by default. Small thumbnails
    /// want less.
    pub fn radius(mut self, radius: Pixels) -> Self {
        self.radius = Some(radius);
        self
    }

    /// Mark whether this cover is active (hovered, focused, selected, or hero)
    /// for `AnimatedArtworkMode::HoverOrSelection`.
    pub fn animated_active(mut self, active: bool) -> Self {
        self.animated_active = active;
        self
    }
}

/// Whether a fixed-ratio cover tile would severely crop an emulated game's box
/// art (for example a horizontal N64 or SNES box, or a square PS1 case, inside
/// a 2:3 portrait card). `card_ratio` and `img_aspect` are both `height / width`.
fn should_contain_emulated_cover(card_ratio: f32, img_aspect: f32) -> bool {
    if !card_ratio.is_finite() || !img_aspect.is_finite() || card_ratio <= 0.0 || img_aspect <= 0.0
    {
        return false;
    }
    (img_aspect / card_ratio).max(card_ratio / img_aspect) > 1.35
}

fn emulated_system_default_aspect(system_id: &str) -> f32 {
    match system_id {
        "snes" | "n64" | "lynx" | "virtualboy" | "atari2600" | "atari5200" | "atari7800" => 0.72,
        "gb" | "gbc" | "gba" | "psx" | "dreamcast" | "saturn" | "segacd" | "pce" | "pcecd"
        | "neogeocd" | "ngp" | "gamegear" | "3do" | "cdi" | "pcfx" | "pokemini" => 1.0,
        "nds" | "3ds" => 0.90,
        "switch" | "switch2" => 1.62,
        _ => 1.5,
    }
}

/// Compute `(width_rem, height_rem)` for a standalone cover given its `aspect`
/// (`height / width`), preserving visual area while clamping to `max_w` and `max_h`.
pub fn emulated_box_size_for_aspect(
    aspect: f32,
    base_w: f32,
    max_w: f32,
    max_h: f32,
) -> (f32, f32) {
    let ratio = if aspect.is_finite() && aspect > 0.0 {
        aspect.clamp(0.60, 1.65)
    } else {
        1.5
    };
    let area = base_w * (base_w * 1.5);
    let mut w = (area / ratio)
        .sqrt()
        .clamp(base_w * 0.85, max_w.max(base_w));
    let mut h = w * ratio;
    if h > max_h {
        h = max_h;
        w = h / ratio;
    }
    (w, h)
}

/// Standalone cover `(width_rem, height_rem)` for `game` in hero and drawer
/// headers: keeps standard 2:3 for PC games and adapts to authentic retro box
/// proportions for emulated systems so horizontal/square boxes never stack
/// inside a tall portrait slot.
pub fn standalone_cover_size(
    game: &GameInfo,
    base_w: f32,
    max_w: f32,
    max_h: f32,
    cx: &mut App,
) -> (f32, f32) {
    if game.runner() != irori_core::Runner::Emulation {
        let h = (base_w * 1.5).min(max_h);
        return (h / 1.5, h);
    }
    let aspect = game
        .cover_art()
        .and_then(|url| crate::art::aspect(url, cx))
        .or_else(|| game.system.as_deref().map(emulated_system_default_aspect))
        .unwrap_or(1.5);
    emulated_box_size_for_aspect(aspect, base_w, max_w, max_h)
}

/// True when an emulated game's cover is rendered with `ObjectFit::Contain`
/// inside a fixed-ratio `shape` cell (so callers can omit resting card chrome).
pub fn is_contained_emulated_cover(game: &GameInfo, shape: CoverShape, cx: &mut App) -> bool {
    if game.runner() != irori_core::Runner::Emulation {
        return false;
    }
    cover_art_for(game, shape)
        .and_then(|url| crate::art::aspect(url, cx))
        .is_some_and(|aspect| should_contain_emulated_cover(shape.ratio(), aspect))
}

impl RenderOnce for GameCover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let card_ratio = self.shape.ratio();
        let box_height = self.height.unwrap_or(rems(self.width.0 * card_ratio));
        let px_w = physical_width(self.width, window);
        let px_h = physical_width(box_height, window);
        let art_url = cover_art_for(&self.game, self.shape);
        let contain_box = self.height.is_none()
            && self.game.runner() == irori_core::Runner::Emulation
            && art_url
                .and_then(|url| crate::art::aspect(url, cx))
                .is_some_and(|aspect| should_contain_emulated_cover(card_ratio, aspect));
        let (image, fresh) = match art_url {
            Some(url) if self.height.is_none() && !contain_box => (
                art_image_cover(url, px_w, px_h, false, cx),
                art_is_fresh_cover(url, px_w, px_h, false, cx),
            ),
            Some(url) => (
                art_image(url, px_w, false, cx),
                art_is_fresh(url, px_w, false, cx),
            ),
            None => (ArtImage::Missing, false),
        };
        let icon = matches!(image, ArtImage::Missing)
            .then(|| program_icon_img(&self.game, self.width, 1.5, window, cx))
            .flatten();
        let (radius, muted, fg, muted_fg) = {
            let theme = cx.theme();
            (
                self.radius.unwrap_or(theme.radius_lg),
                theme.muted,
                theme.foreground,
                theme.muted_foreground,
            )
        };
        let transparent_contain = contain_box && matches!(image, ArtImage::Ready(_));
        let base = div()
            .relative()
            .w(self.width)
            .h(box_height)
            .flex_shrink_0()
            .overflow_hidden()
            .rounded(radius)
            .when(!transparent_contain, |d| d.bg(muted));
        match image {
            // Landscape or square console boxes in a fixed-ratio cell float
            // whole over a transparent stage (no dark card box behind the art).
            ArtImage::Ready(image) if contain_box => {
                let anim = art_url.and_then(|u| {
                    crate::animated_backdrop::animated_art_overlay(
                        u,
                        (px_w, px_h),
                        self.animated_active,
                        Pixels::ZERO,
                        ObjectFit::Contain,
                        1.0,
                        cx,
                    )
                });
                base.child(art_arrival(
                    SharedString::from(format!("cover-in:{}", self.game.id().key())),
                    fresh,
                    div()
                        .relative()
                        .size_full()
                        .p_1()
                        .child(
                            image
                                .size_full()
                                .rounded(radius)
                                .object_fit(ObjectFit::Contain),
                        )
                        .children(anim),
                ))
            }
            // Images are clipped to rectangles, so they carry the corners themselves.
            // Whole-fit covers (explicit caller height) use Contain so sub-pixel rounding never crops.
            ArtImage::Ready(image) => {
                let fit = || {
                    if self.height.is_some() {
                        ObjectFit::Contain
                    } else {
                        ObjectFit::Cover
                    }
                };
                let anim = art_url.and_then(|u| {
                    crate::animated_backdrop::animated_art_overlay(
                        u,
                        (px_w, px_h),
                        self.animated_active,
                        radius,
                        fit(),
                        1.0,
                        cx,
                    )
                });
                base.child(art_arrival(
                    SharedString::from(format!("cover-in:{}", self.game.id().key())),
                    fresh,
                    image
                        .w(self.width)
                        .h(box_height)
                        .rounded(radius)
                        .object_fit(fit()),
                ))
                .children(anim)
            }
            ArtImage::Loading => base.child(art_loading()),
            ArtImage::Missing if let Some(icon) = icon => base.child(program_icon_cover(
                icon,
                &self.game.title.clone().into(),
                self.width,
                1.5,
                fg,
                cx,
            )),
            // Tiny thumbnails (download rows, sidebar) have no room for a title.
            ArtImage::Missing if self.width.0 < 5. => base.child(art_missing(cx)),
            ArtImage::Missing
                if let Some(cover) = self.game.system.as_deref().and_then(|s| {
                    system_cover(
                        s,
                        &self.game.title.clone().into(),
                        self.width.0 < 9.,
                        box_height.0 < 4.5,
                    )
                }) =>
            {
                base.child(cover)
            }
            ArtImage::Missing => {
                let compact_h = box_height.0 < 4.5;
                base.child(
                    v_flex()
                        .size_full()
                        .justify_between()
                        .when_else(compact_h, |d| d.px_2().py_1().gap_0p5(), |d| d.p_3())
                        .bg(missing_art_fill(cx))
                        .child(
                            Icon::new(IconName::Gamepad2)
                                .when_else(compact_h, |i| i.xsmall(), |i| i.small())
                                .text_color(muted_fg),
                        )
                        .child(
                            div()
                                .debug_selector(|| "cover-placeholder-title".into())
                                .min_w_0()
                                .when_else(
                                    compact_h,
                                    |d| d.text_xs().line_height(rems(0.9)).truncate(),
                                    |d| {
                                        d.when_else(
                                            self.width.0 < 9.,
                                            |d| d.text_sm(),
                                            |d| d.text_lg(),
                                        )
                                        .line_clamp(4)
                                    },
                                )
                                .font_bold()
                                .text_color(fg)
                                .child(self.game.title.clone()),
                        ),
                )
            }
        }
    }
}

/// Crisp full-bleed banner photo card with bottom legibility scrim, game title,
/// and store/origin row (used in the Game Settings sidebar header).
pub fn game_banner_card(
    art_url: Option<&str>,
    title: SharedString,
    runner: &irori_core::Runner,
    origin: SharedString,
    cache: &gpui_kit::Entity<crate::art::LruImageCache>,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let hairline = crate::surface::hairline_color(cx);
    let bg = cx.theme().background;
    let banner = art_url.and_then(|url| {
        let image = match art_image(url, physical_width(rems(18.), window), false, cx) {
            ArtImage::Ready(image) => image,
            ArtImage::Loading | ArtImage::Missing => return None,
        };
        Some(
            div()
                .debug_selector(|| "game-settings-sidebar-banner".into())
                .absolute()
                .inset_0()
                .size_full()
                .child(
                    image
                        .image_cache(cache)
                        .size_full()
                        .rounded_xl()
                        .object_fit(ObjectFit::Cover),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .size_full()
                        .rounded_xl()
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(bg.opacity(0.04), 0.),
                            linear_color_stop(bg.opacity(0.92), 0.78),
                        )),
                )
                .into_any_element(),
        )
    });
    let has_banner = banner.is_some();
    v_flex()
        .w_full()
        .h(rems(7.))
        .flex_shrink_0()
        .mb_3()
        .relative()
        .rounded_xl()
        .overflow_hidden()
        .border_1()
        .border_color(hairline)
        .justify_end()
        .bg(bg)
        .children(banner)
        .child(
            v_flex()
                .relative()
                .gap_1()
                .p_3()
                .when(!has_banner, |el| el.bg(bg.opacity(0.72)))
                .child(div().truncate().font_semibold().child(title))
                .child(
                    gpui_kit::component::h_flex()
                        .gap_2()
                        .items_center()
                        .text_xs()
                        .child(crate::components::runner_icon(runner, IconName::Gamepad2).small())
                        .child(origin),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_shape_shows_its_own_art_and_falls_back() {
        let mut game = GameInfo {
            art_cover: Some("box".into()),
            art_square: Some("square".into()),
            art_wide: Some("wide".into()),
            art_background: Some("hero".into()),
            ..Default::default()
        };
        assert_eq!(cover_art_for(&game, CoverShape::Portrait), Some("box"));
        assert_eq!(cover_art_for(&game, CoverShape::Square), Some("square"));
        assert_eq!(cover_art_for(&game, CoverShape::Banner), Some("wide"));
        game.art_wide = None;
        assert_eq!(cover_art_for(&game, CoverShape::Banner), Some("hero"));
        game.art_square = None;
        game.art_background = None;
        assert_eq!(cover_art_for(&game, CoverShape::Square), Some("box"));
        assert_eq!(cover_art_for(&game, CoverShape::Banner), Some("box"));
        game.art_square = Some(String::new());
        assert_eq!(cover_art_for(&game, CoverShape::Square), Some("box"));
        game.art_cover = None;
        assert_eq!(cover_art_for(&game, CoverShape::Portrait), None);
    }

    #[test]
    fn mismatched_emulated_boxes_contain_while_tall_boxes_cover() {
        let portrait = CoverShape::Portrait.ratio(); // 1.5
        // Horizontal N64/SNES box (~0.70) and square PS1/GB case (1.0) should not crop.
        assert!(should_contain_emulated_cover(portrait, 0.70));
        assert!(should_contain_emulated_cover(portrait, 1.0));
        // Tall PS2/GameCube/Switch covers (~1.38..1.60) fill cleanly with Cover.
        assert!(!should_contain_emulated_cover(portrait, 1.40));
        assert!(!should_contain_emulated_cover(portrait, 1.50));
        // Invalid inputs never trigger contain.
        assert!(!should_contain_emulated_cover(portrait, 0.0));
        assert!(!should_contain_emulated_cover(portrait, f32::NAN));
    }

    #[gpui_kit::test]
    fn banner_mini_card_system_cover_keeps_title_inside_card_bounds(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{
            AppContext as _, Bounds, Context, IntoElement, Render, Window, WindowBounds,
            WindowOptions, px, size,
        };

        struct MiniCardView(Arc<GameInfo>);
        impl Render for MiniCardView {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().debug_selector(|| "mini-card-outer".into()).child(
                    GameCover::new(self.0.clone())
                        .shape(CoverShape::Banner)
                        .width(rems(5.8)),
                )
            }
        }

        cx.update(gpui_kit::init);
        let game = Arc::new(GameInfo {
            runner: Some(irori_core::Runner::Emulation),
            app_name: "ps2-irori".into(),
            title: "Irori".into(),
            system: Some("ps2".into()),
            ..Default::default()
        });
        let (handle, _) = cx.update(|cx| {
            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(640.), px(480.)),
                    cx,
                ))),
                ..Default::default()
            };
            gpui_kit::open_window(opts, cx, |w, cx| {
                w.set_rem_size(px(18.));
                cx.new(|_| MiniCardView(game))
            })
            .expect("open cover test window")
        });
        let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        let card = vcx
            .debug_bounds("mini-card-outer")
            .expect("mini card rendered");
        let title = vcx
            .debug_bounds("cover-placeholder-title")
            .expect("placeholder title rendered");
        assert!(
            title.bottom() <= card.bottom() + px(0.5),
            "mini-card title {title:?} clipped past card bottom {card:?}"
        );
    }

    #[test]
    fn emulated_box_size_adapts_landscape_square_and_portrait_within_limits() {
        let (n64_w, n64_h) = emulated_box_size_for_aspect(0.72, 6.2, 9.2, 9.3);
        assert!(
            n64_w > n64_h,
            "N64 box must stay horizontal: {n64_w}x{n64_h}"
        );
        assert!(n64_w <= 9.21 && n64_h <= 9.31);

        let (psx_w, psx_h) = emulated_box_size_for_aspect(1.0, 6.2, 9.2, 9.3);
        assert!(
            (psx_w - psx_h).abs() < 0.01,
            "PS1 box must stay square: {psx_w}x{psx_h}"
        );

        let (sw_w, sw_h) = emulated_box_size_for_aspect(1.62, 6.2, 9.2, 9.3);
        assert!(
            sw_h > sw_w && sw_h <= 9.31,
            "Switch box must stay clamped portrait: {sw_w}x{sw_h}"
        );
        assert!(should_contain_emulated_cover(1.5, 0.72));
        assert!(!should_contain_emulated_cover(1.5, 1.48));
    }
}
