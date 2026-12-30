//! Irori's pure visual vocabulary on top of the theme: contrast helpers,
//! captions, stats, menu tones, keyboard focus, scroll caps, and visible bounds.
//!
//! Domain-coupled helpers (`SidebarPalette`, `reduce_motion`) live in
//! `irori-ui::style`, which re-exports everything from this module.

#[path = "pinned_rail.rs"]
mod pinned_rail;
pub use pinned_rail::pinned_rail;

use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _, Theme, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Bounds, BoxShadow, Div, Edges, ElementId, Hsla, InteractiveElement, IntoElement, Length,
    ParentElement as _, Pixels, Rems, Rgba, SharedString, Size, Styled as _, div, point, px, size,
};

/// Text on an interactive row, including a translucent badge or search hit.
/// The hover fill replaces the row background while the overlay stays put.
pub fn row_ink(color: Hsla, row: Option<Hsla>, overlay: Option<Hsla>, cx: &App) -> Hsla {
    let t = cx.theme();
    let wash = row.unwrap_or(Hsla::transparent_black());
    let surfaces = [
        t.background.blend(wash),
        t.secondary.blend(wash),
        t.background.blend(t.list_hover),
        t.secondary.blend(t.list_hover),
    ];
    let tint = overlay.unwrap_or(Hsla::transparent_black());
    let on = surfaces.map(|bg| bg.blend(tint));
    legible(color, &on, TEXT_CONTRAST + 0.15, cx)
}

/// Render search hits over text, leaving the enclosing row in charge of text colour.
pub fn highlighted_text(
    text: String,
    ranges: Vec<std::ops::Range<usize>>,
    tint: Hsla,
) -> gpui_kit::AnyElement {
    use gpui_kit::{FontWeight, HighlightStyle, StyledText};
    if ranges.is_empty() {
        return SharedString::from(text).into_any_element();
    }
    let style = HighlightStyle {
        background_color: Some(tint),
        font_weight: Some(FontWeight::SEMIBOLD),
        ..Default::default()
    };
    StyledText::new(text)
        .with_highlights(ranges.into_iter().map(|r| (r, style)))
        .into_any_element()
}

/// A game's art colour made fit for the chrome around it: its hue kept, its
/// saturation and lightness pulled into a band that reads on the theme's
/// background without competing with the content.
pub fn art_tint(rgb: [u8; 3], cx: &App) -> Hsla {
    art_tint_in(rgb, cx.theme().mode.is_dark())
}

/// [`art_tint`] for a dark or light theme. Saturation is only ever lowered
/// and lightness held to a middle band, so the tint can't make light art
/// lighter or any art more vivid.
fn art_tint_in(rgb: [u8; 3], dark: bool) -> Hsla {
    let [r, g, b] = rgb.map(|c| c as f32 / 255.0);
    let color: Hsla = Rgba { r, g, b, a: 1.0 }.into();
    let (min_l, max_l) = if dark { (0.45, 0.62) } else { (0.38, 0.52) };
    Hsla {
        h: color.h,
        s: color.s.min(0.7),
        l: color.l.clamp(min_l, max_l),
        a: 1.0,
    }
}

/// Minimum contrast of text against its background (WCAG AA).
pub const TEXT_CONTRAST: f32 = 4.5;
/// Minimum contrast of icons and other meaningful graphics (WCAG 1.4.11).
pub const ICON_CONTRAST: f32 = 3.0;

/// Snapshot of the most-used theme colors plus WCAG-checked semantic text inks.
/// Replaces repeated 10-16 line `let theme = cx.theme(); ...` blocks in `render*`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiColors {
    pub fg: Hsla,
    pub muted: Hsla,
    pub bg: Hsla,
    pub secondary: Hsla,
    pub muted_bg: Hsla,
    pub border: Hsla,
    pub hairline: Hsla,
    pub primary: Hsla,
    pub info: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    pub danger: Hsla,
    pub warn_fg: Hsla,
    pub success_fg: Hsla,
    pub danger_fg: Hsla,
}

impl UiColors {
    pub fn of(cx: &App) -> Self {
        let t = cx.theme();
        let surfaces = [t.background, t.secondary];
        Self {
            fg: t.foreground,
            muted: t.muted_foreground,
            bg: t.background,
            secondary: t.secondary,
            muted_bg: t.muted,
            border: t.border,
            hairline: crate::surface::hairline_color(cx),
            primary: t.primary,
            info: t.info,
            success: t.success,
            warning: t.warning,
            danger: t.danger,
            warn_fg: legible(t.warning, &surfaces, TEXT_CONTRAST, cx),
            success_fg: legible(t.success, &surfaces, TEXT_CONTRAST, cx),
            danger_fg: legible(t.danger, &surfaces, TEXT_CONTRAST, cx),
        }
    }
}

/// WCAG contrast ratio of two opaque colours, from 1 to 21.
pub fn contrast(a: Hsla, b: Hsla) -> f32 {
    fn luminance(c: Hsla) -> f32 {
        let c = c.to_rgb();
        let ch = |v: f32| {
            if v <= 0.039_28 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(c.r) + 0.7152 * ch(c.g) + 0.0722 * ch(c.b)
    }
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// `fg`, or the least change of it that reads at `min` contrast on every
/// background in `on`: moved towards white in dark themes and black in light
/// ones, which keeps its hue as long as it can. Themes pick their colours by
/// eye, and translucent chrome can sit over anything, so views that know
/// their surfaces hold colours to this rather than trusting them.
pub fn legible(fg: Hsla, on: &[Hsla], min: f32, cx: &App) -> Hsla {
    let towards = if cx.theme().mode.is_dark() {
        gpui_kit::white()
    } else {
        gpui_kit::black()
    };
    legible_towards(fg, on, min, towards)
}

/// [`legible`] towards a chosen colour, for surfaces whose lightness is not
/// the interface theme's (Big Picture's themes bring their own background).
pub fn legible_towards(fg: Hsla, on: &[Hsla], min: f32, towards: Hsla) -> Hsla {
    let reads = |c: Hsla| on.iter().all(|bg| contrast(c, *bg) >= min);
    let fg = Hsla { a: 1.0, ..fg };
    if reads(fg) {
        return fg;
    }
    let mix = |t: f32| {
        let (a, b) = (fg.to_rgb(), towards.to_rgb());
        Hsla::from(Rgba {
            r: a.r + (b.r - a.r) * t,
            g: a.g + (b.g - a.g) * t,
            b: a.b + (b.b - a.b) * t,
            a: 1.0,
        })
    };
    // Contrast grows monotonically along the way; find where it suffices.
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    if !reads(mix(hi)) {
        return towards;
    }
    for _ in 0..14 {
        let mid = (lo + hi) / 2.0;
        if reads(mix(mid)) { hi = mid } else { lo = mid }
    }
    mix(hi)
}

/// A small uppercase label above a value or a group ("PLAY TIME", "LIBRARY").
pub fn caption(text: impl Into<SharedString>, cx: &App) -> Div {
    let text: SharedString = text.into();
    div()
        .text_xs()
        .font_bold()
        .text_color(cx.theme().muted_foreground)
        .child(SharedString::from(text.to_uppercase()))
}

/// A caption above its value, as in a game's play bar.
pub fn stat(label: impl Into<SharedString>, value: impl IntoElement, cx: &App) -> Div {
    v_flex()
        .gap_0p5()
        .min_w_0()
        .child(caption(label, cx))
        .child(div().text_sm().font_semibold().truncate().child(value))
}

/// Semantic emphasis for a [`PopupMenuItem`] label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuItemTone {
    /// Standard menu foreground.
    Default,
    /// Primary call to action (e.g. Play or Back to game).
    Primary,
    /// Destructive action (e.g. Uninstall or Remove).
    Danger,
}

impl MenuItemTone {
    /// Foreground colour override in `theme`, or `None` to inherit the menu's
    /// default text colour.
    pub fn color(self, theme: &Theme) -> Option<Hsla> {
        match self {
            Self::Default => None,
            Self::Primary => Some(theme.primary),
            Self::Danger => Some(theme.danger),
        }
    }
}

/// Build a [`PopupMenuItem`] whose label carries a [`MenuItemTone`] colour,
/// weight (`font_semibold` for primary, `font_medium` for danger), and optional
/// row height.
///
/// Disabled items omit the tone colour and weight so the label inherits the
/// menu's muted disabled foreground alongside its icon instead of staying
/// accented or red.
pub fn styled_menu_item(
    label: impl Into<SharedString>,
    icon: impl Into<Icon>,
    tone: MenuItemTone,
    height: Option<Rems>,
    disabled: bool,
) -> PopupMenuItem {
    let label: SharedString = label.into();
    let effective_tone = if disabled {
        MenuItemTone::Default
    } else {
        tone
    };
    if effective_tone == MenuItemTone::Default && height.is_none() {
        return PopupMenuItem::new(label).icon(icon).disabled(disabled);
    }
    PopupMenuItem::element(move |_, cx| {
        let color = effective_tone.color(cx.theme());
        let mut row = h_flex()
            .when_some(height, |row, h| row.h(h))
            .items_center()
            .when_some(color, |row, c| row.text_color(c));
        match effective_tone {
            MenuItemTone::Primary => row = row.font_semibold(),
            MenuItemTone::Danger => row = row.font_medium(),
            MenuItemTone::Default => {}
        }
        row.child(label.clone())
    })
    .icon(icon)
    .disabled(disabled)
}

/// Build a [`PopupMenuItem`] styled for a destructive action (e.g. Uninstall).
pub fn danger_menu_item(
    label: impl Into<SharedString>,
    icon: impl Into<Icon>,
    disabled: bool,
) -> PopupMenuItem {
    styled_menu_item(label, icon, MenuItemTone::Danger, None, disabled)
}

/// A raised surface grouping related content with a whisper-quiet hairline
/// border rather than a heavy solid outline.
pub fn panel(cx: &App) -> Div {
    crate::surface::surface(cx)
}

/// Keyboard reach for Irori's own clickable surfaces (sidebar rows, cards,
/// screenshot tiles), which gpui-kit's controls already have.
pub trait KeyboardFocusable: InteractiveElement {
    /// Makes the element a Tab and gamepad stop: Enter and Space trigger its
    /// `on_click`, and a ring in the theme's focus colour shows while it is
    /// focused from the keyboard. The element needs an `id`. The ring is drawn
    /// just outside the element, so a clipping parent must leave it room.
    fn keyboard_focusable(self, cx: &App) -> Self {
        let ring = cx.theme().ring;
        self.tab_index(0).focus_visible(move |style| {
            style.shadow(vec![BoxShadow {
                color: ring,
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(2.),
                inset: false,
            }])
        })
    }
}

impl<E: InteractiveElement> KeyboardFocusable for E {}

/// Wrap `content` in a vertical scroll viewport capped at `max_h`.
///
/// `gpui-component` 0.8.0's `Scrollable` copies `max_size` onto its outer
/// wrapper while keeping it on the inner content element, which caps content
/// height to the viewport and disables vertical scrolling. Placing `max_h` on
/// an outer `v_flex` with `overflow_hidden()` lets short content fit snugly
/// and long content shrink into the cap and scroll.
///
/// Returns the outer viewport `Div` so callers can attach outer layout or
/// frame styles (`w(...)`, `flex_1().min_w_0()`, `bg(...)`, `border_1()`,
/// `rounded(...)`, `debug_selector(...)`).
pub fn max_h_scroll<E>(id: impl Into<ElementId>, max_h: impl Into<Length>, content: E) -> Div
where
    E: ScrollableElement + 'static,
{
    v_flex()
        .w_full()
        .max_h(max_h.into())
        .overflow_hidden()
        .child(content.overflow_y_scrollbar().id(id))
}

/// The window as the user sees it, in window coordinates: its surface less
/// the margin client-side decorations keep around it for their shadow
/// (Linux), where nothing may be laid out or drawn. Size layouts and
/// window-covering overlays to this, not to `Window::viewport_size`.
pub fn visible_bounds(window: &gpui_kit::Window) -> Bounds<Pixels> {
    #[expect(
        clippy::disallowed_methods,
        reason = "visible_bounds subtracts Linux CSD paddings from raw viewport_size"
    )]
    let viewport = window.viewport_size();
    inside(viewport, gpui_kit::component::window_paddings(window))
}

/// The size of [`visible_bounds`].
pub fn visible_size(window: &gpui_kit::Window) -> Size<Pixels> {
    visible_bounds(window).size
}

/// Clamp a scrollable dropdown or select popup's max height to the smaller of
/// `target_rems` and half the visible viewport height (with an `8 rem` floor
/// capped below the visible viewport) so menus fit above or below their trigger
/// without clipping off the bottom of compact windows (e.g. 960x600 at 22 px).
pub fn clamped_dropdown_max_h(target_rems: f32, window: &gpui_kit::Window) -> Pixels {
    let rem = window.rem_size();
    let vis_h = visible_size(window).height;
    let cap = (vis_h * 0.5)
        .max(rem * 8.0)
        .min((vis_h - rem * 4.0).max(px(0.)));
    (rem * target_rems).min(cap)
}

/// Maximum height for a popup submenu so tall menus scroll instead of
/// clipping off compact viewports or high interface scales.
pub fn clamped_submenu_max_h(window: &gpui_kit::Window) -> Pixels {
    let rem = window.rem_size();
    let vis_h = visible_size(window).height;
    (vis_h - rem * 1.5).max(rem * 8.0).min(vis_h)
}

/// Enable vertical scrolling on a submenu capped to [`clamped_submenu_max_h`].
pub fn scrollable_submenu(menu: PopupMenu, window: &gpui_kit::Window) -> PopupMenu {
    menu.scrollable(true).max_h(clamped_submenu_max_h(window))
}

/// `surface` less `paddings`, never below zero.
fn inside(surface: Size<Pixels>, paddings: Edges<Pixels>) -> Bounds<Pixels> {
    let width = (surface.width - paddings.left - paddings.right).max(px(0.));
    let height = (surface.height - paddings.top - paddings.bottom).max(px(0.));
    Bounds::new(point(paddings.left, paddings.top), size(width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_visible_window_leaves_out_the_shadow_margin() {
        let shadowed = inside(size(px(1440.), px(900.)), Edges::all(px(20.)));
        assert_eq!(shadowed.origin, point(px(20.), px(20.)));
        assert_eq!(shadowed.size, size(px(1400.), px(860.)));
        // Tiled to the left half: no margin on the tiled sides.
        let tiled = Edges {
            top: px(0.),
            bottom: px(0.),
            left: px(0.),
            right: px(20.),
        };
        let half = inside(size(px(960.), px(1080.)), tiled);
        assert_eq!(half.origin, point(px(0.), px(0.)));
        assert_eq!(half.size, size(px(940.), px(1080.)));
        // Server decorations (and macOS, Windows) have none.
        let plain = inside(size(px(800.), px(600.)), Edges::all(px(0.)));
        assert_eq!(plain.size, size(px(800.), px(600.)));
        let tiny = inside(size(px(10.), px(10.)), Edges::all(px(20.)));
        assert_eq!(tiny.size, size(px(0.), px(0.)));
    }

    #[gpui_kit::test]
    fn clamped_dropdown_max_h_bounds_popups_on_compact_viewports(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{AppContext as _, WindowBounds, WindowOptions};

        cx.update(gpui_kit::init);
        let open = |w: f32, h: f32, cx: &mut gpui_kit::TestAppContext| {
            let options = cx.update(|cx| WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(w), px(h)),
                    cx,
                ))),
                ..Default::default()
            });
            cx.update(|cx| {
                gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| gpui_kit::Empty))
                    .expect("open dropdown clamp test window")
                    .0
            })
        };

        let compact = open(960., 600., cx);
        cx.update_window(compact, |_, window, _| {
            window.set_rem_size(px(22.));
            let vis_h = visible_size(window).height;
            let capped_24 = clamped_dropdown_max_h(24.0, window);
            let capped_20 = clamped_dropdown_max_h(20.0, window);
            assert!(
                capped_24 <= vis_h * 0.5 + px(0.5) && capped_24 < px(24.0 * 22.0),
                "24 rem dropdown must clamp below half of 960x600 viewport at 22px rem: {capped_24:?} vs {vis_h:?}"
            );
            assert!(
                capped_20 <= vis_h * 0.5 + px(0.5) && capped_20 < px(20.0 * 22.0),
                "20 rem select must clamp below half of 960x600 viewport at 22px rem: {capped_20:?} vs {vis_h:?}"
            );
            assert_eq!(clamped_dropdown_max_h(6.0, window), px(6.0 * 22.0));
            let submenu_cap = clamped_submenu_max_h(window);
            assert!(
                submenu_cap <= vis_h - px(22.0 * 1.5) + px(0.5) && submenu_cap >= px(22.0 * 8.0),
                "submenu max height must stay inside compact viewport: {submenu_cap:?} vs {vis_h:?}"
            );
        })
        .expect("compact window open");

        let desktop = open(1440., 900., cx);
        cx.update_window(desktop, |_, window, _| {
            window.set_rem_size(px(18.));
            assert_eq!(clamped_dropdown_max_h(20.0, window), px(20.0 * 18.0));
            let vis_h = visible_size(window).height;
            assert_eq!(clamped_submenu_max_h(window), vis_h - px(18.0 * 1.5));
        })
        .expect("desktop window open");
    }

    fn hex(rgb: u32) -> Hsla {
        gpui_kit::rgb(rgb).into()
    }

    #[test]
    fn art_tint_never_brightens_light_art_or_adds_colour() {
        let art = |rgb: [u8; 3]| -> Hsla {
            let [r, g, b] = rgb.map(|c| c as f32 / 255.0);
            Rgba { r, g, b, a: 1.0 }.into()
        };
        for dark in [true, false] {
            for rgb in [
                [255, 255, 255],
                [250, 240, 200],
                [255, 40, 40],
                [120, 200, 255],
                [30, 30, 30],
                [0, 0, 0],
            ] {
                let (a, tint) = (art(rgb), art_tint_in(rgb, dark));
                assert!(tint.s <= a.s + 1e-4, "{rgb:?}: more vivid than the art");
                assert!(tint.l <= 0.62 + 1e-4, "{rgb:?}: past the band");
                if a.l >= 0.62 {
                    assert!(tint.l <= a.l, "{rgb:?}: lighter than light art");
                }
            }
        }
    }

    #[test]
    fn contrast_matches_wcag() {
        assert!((contrast(gpui_kit::black(), gpui_kit::white()) - 21.0).abs() < 0.01);
        assert!((contrast(hex(0x777777), gpui_kit::white()) - 4.48).abs() < 0.02);
        assert_eq!(contrast(hex(0x336699), hex(0x336699)), 1.0);
    }

    #[test]
    fn readable_colours_are_left_alone() {
        let fg = hex(0xf0f0f0);
        assert_eq!(
            legible_towards(fg, &[hex(0x101010)], 4.5, gpui_kit::white()),
            fg
        );
    }

    #[test]
    fn faint_colours_move_just_far_enough() {
        // Gruvbox Light's yellow on its own highlight reads at 1.65.
        let (fg, bg) = (hex(0xd79921), hex(0xe6d19e));
        let fixed = legible_towards(fg, &[bg], 3.0, gpui_kit::black());
        let ratio = contrast(fixed, bg);
        assert!((3.0..3.2).contains(&ratio), "{ratio}");
    }

    #[test]
    fn every_background_is_satisfied() {
        let fixed = legible_towards(
            hex(0x6c7086),
            &[hex(0x000000), hex(0x7a7a7a)],
            3.0,
            gpui_kit::white(),
        );
        for bg in [hex(0x000000), hex(0x7a7a7a)] {
            assert!(contrast(fixed, bg) >= 3.0);
        }
    }

    #[test]
    fn menu_item_tone_maps_to_expected_theme_colours() {
        let theme = Theme::default();
        assert_eq!(MenuItemTone::Default.color(&theme), None);
        assert_eq!(MenuItemTone::Primary.color(&theme), Some(theme.primary));
        assert_eq!(MenuItemTone::Danger.color(&theme), Some(theme.danger));
    }

    #[test]
    fn danger_menu_item_uses_custom_element_when_enabled_and_standard_item_when_disabled() {
        use gpui_kit::assets::IconName;

        let enabled = danger_menu_item("Uninstall", IconName::Trash, false);
        assert!(matches!(
            enabled,
            PopupMenuItem::ElementItem {
                icon: Some(_),
                disabled: false,
                ..
            }
        ));

        let disabled = danger_menu_item("Uninstall", IconName::Trash, true);
        assert!(matches!(
            disabled,
            PopupMenuItem::Item {
                icon: Some(_),
                disabled: true,
                ..
            }
        ));
    }

    #[test]
    fn styled_menu_item_only_uses_element_when_tone_or_height_is_set() {
        use gpui_kit::assets::IconName;
        use gpui_kit::rems;

        let plain = styled_menu_item(
            "Open",
            IconName::FolderOpen,
            MenuItemTone::Default,
            None,
            false,
        );
        assert!(matches!(
            plain,
            PopupMenuItem::Item {
                disabled: false,
                ..
            }
        ));

        let tall = styled_menu_item(
            "Open",
            IconName::FolderOpen,
            MenuItemTone::Default,
            Some(rems(2.05)),
            false,
        );
        assert!(matches!(
            tall,
            PopupMenuItem::ElementItem {
                disabled: false,
                ..
            }
        ));
    }
}

#[cfg(test)]
#[path = "scroll_tests.rs"]
mod scroll_tests;
