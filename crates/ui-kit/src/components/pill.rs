//! Non-generic translucent capsule pills and inline status banners shared
//! across Irori's desktop screens.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ElementId, Hsla, InteractiveElement as _, IntoElement, Length,
    ParentElement as _, Pixels, RenderOnce, SharedString, Styled as _, Window, div, px, rems,
};

use crate::style::{ICON_CONTRAST, TEXT_CONTRAST, legible, legible_towards};
use crate::surface::{hairline_strong, icon_halo};

const PILL_TINT: f32 = 0.15;
const BANNER_TINT: f32 = 0.10;

fn status_ink(accent: Hsla, opacity: f32, cx: &App) -> Hsla {
    let theme = cx.theme();
    // The card may itself be tinted, as in the display overview.
    let wash = theme.blue.opacity(0.075);
    let layers = [
        theme.background,
        theme.secondary,
        theme.background.blend(wash),
        theme.secondary.blend(wash),
    ];
    let surfaces = layers.map(|base| base.blend(accent.opacity(opacity)));
    legible(accent, &surfaces, TEXT_CONTRAST + 0.15, cx)
}

/// Full capsule corner radius (`999 px`) for pills, chips, and capsule buttons.
pub const CAPSULE_RADIUS: Pixels = px(999.);

/// Semantic visual tone for [`Pill`] and [`status_banner`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PillTone {
    Neutral,
    Primary,
    Info,
    Success,
    Warning,
    Danger,
    Custom(Hsla),
}

impl PillTone {
    /// Resolve the accent colour for tonal variants, or `None` for [`PillTone::Neutral`].
    pub fn accent(self, cx: &App) -> Option<Hsla> {
        let theme = cx.theme();
        match self {
            Self::Neutral => None,
            Self::Primary => Some(theme.primary),
            Self::Info => Some(theme.info),
            Self::Success => Some(theme.success),
            Self::Warning => Some(theme.warning),
            Self::Danger => Some(theme.danger),
            Self::Custom(color) => Some(color),
        }
    }
}

/// Non-generic capsule pill badge with contrast-checked semantic ink.
#[derive(IntoElement)]
pub struct Pill {
    label: SharedString,
    tone: PillTone,
    icon: Option<IconName>,
    mono: bool,
}

impl Pill {
    /// Neutral hairline capsule for metadata, counts, and store labels.
    pub fn neutral(label: SharedString) -> Self {
        Self {
            label,
            tone: PillTone::Neutral,
            icon: None,
            mono: false,
        }
    }

    /// Translucent semantic capsule with WCAG-checked foreground contrast.
    pub fn tonal(label: SharedString, tone: PillTone) -> Self {
        Self {
            label,
            tone,
            icon: None,
            mono: false,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn opt_icon(mut self, icon: Option<IconName>) -> Self {
        self.icon = icon;
        self
    }

    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }
}

/// Build a capsule pill as a [`Div`] so callers can attach `.id()`, `.tooltip()`,
/// or `.debug_selector()` directly without an extra wrapper.
pub fn pill_div(
    label: SharedString,
    tone: PillTone,
    icon: Option<IconName>,
    mono: bool,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let mono_family = theme.mono_font_family.clone();
    match tone.accent(cx) {
        Some(accent) => {
            let fg = status_ink(accent, PILL_TINT, cx);
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(accent.opacity(PILL_TINT))
                .border_1()
                .border_color(accent.opacity(0.42))
                .text_xs()
                .font_semibold()
                .whitespace_nowrap()
                .text_color(fg)
                .when(mono, |el| el.font_family(mono_family))
                .when_some(icon, |row, name| {
                    row.child(Icon::new(name).xsmall().flex_shrink_0().text_color(fg))
                })
                .child(label)
        }
        None => {
            let muted = theme.muted_foreground;
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(theme.muted.opacity(0.48))
                .border_1()
                .border_color(hairline_strong(cx))
                .text_xs()
                .font_medium()
                .whitespace_nowrap()
                .text_color(muted)
                .when(mono, |el| el.font_family(mono_family))
                .when_some(icon, |row, name| {
                    row.child(Icon::new(name).xsmall().flex_shrink_0().text_color(muted))
                })
                .child(label)
        }
    }
}

impl RenderOnce for Pill {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        pill_div(self.label, self.tone, self.icon, self.mono, cx)
    }
}

/// Solid circular status indicator dot (`rounded_full`, non-shrinking).
pub fn status_dot(size: impl Into<Length>, color: Hsla) -> Div {
    div()
        .size(size.into())
        .flex_shrink_0()
        .rounded_full()
        .bg(color)
}

/// Circular status dot with a contrast-adjusted centered icon.
pub fn status_dot_icon(icon: IconName, fill: Hsla, diameter_rem: f32) -> Div {
    let ink = legible_towards(gpui_kit::white(), &[fill], ICON_CONTRAST, gpui_kit::black());
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .size(rems(diameter_rem))
        .rounded_full()
        .bg(fill)
        .child(
            Icon::new(icon)
                .size(rems(diameter_rem * 0.56))
                .text_color(ink),
        )
}

/// Translucent hairline status banner with a circular [`icon_halo`] and
/// optional trailing action element.
pub fn status_banner(
    id: ElementId,
    icon: IconName,
    tone: PillTone,
    message: SharedString,
    trailing: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let accent = tone.accent(cx).unwrap_or(theme.info);
    let fg = status_ink(accent, BANNER_TINT, cx);
    h_flex()
        .id(id)
        .w_full()
        .items_center()
        .justify_between()
        .gap_3()
        .px_3p5()
        .py_2p5()
        .rounded(theme.radius_lg)
        .bg(accent.opacity(BANNER_TINT))
        .border_1()
        .border_color(accent.opacity(0.32))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2p5()
                .child(icon_halo(icon, accent, rems(1.5), cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .font_medium()
                        .text_color(fg)
                        .whitespace_normal()
                        .child(message),
                ),
        )
        .when_some(trailing, |row, action| row.child(action))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::v_flex;
    use gpui_kit::{
        AppContext as _, Context, Render, TestAppContext, VisualTestContext, Window, WindowBounds,
        WindowOptions, size,
    };

    use super::*;

    #[gpui_kit::test]
    fn status_text_reads_on_composited_cards(cx: &mut TestAppContext) {
        use gpui_kit::component::{Theme, ThemeMode};
        cx.update(|cx| {
            gpui_kit::init(cx);
            for mode in [ThemeMode::Light, ThemeMode::Dark] {
                Theme::change(mode, None, cx);
                let th = cx.theme();
                for (accent, opacity) in [
                    (gpui_kit::rgb(0x197c49).into(), PILL_TINT),
                    (gpui_kit::rgb(0x8b6400).into(), BANNER_TINT),
                    (th.info, PILL_TINT),
                ] {
                    let ink = status_ink(accent, opacity, cx);
                    for bg in [
                        th.background,
                        th.secondary,
                        th.secondary.blend(th.blue.opacity(0.075)),
                    ] {
                        let ratio = crate::style::contrast(ink, bg.blend(accent.opacity(opacity)));
                        assert!(ratio >= TEXT_CONTRAST, "{mode:?} {accent:?} {ratio}");
                    }
                }
            }
        });
    }

    struct PillGallery;

    impl Render for PillGallery {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .w(px(420.))
                .gap_2()
                .p_3()
                .child(
                    pill_div(
                        SharedString::new_static("Neutral"),
                        PillTone::Neutral,
                        None,
                        true,
                        cx,
                    )
                    .debug_selector(|| "pill-neutral".into()),
                )
                .child(
                    Pill::tonal(SharedString::new_static("Recommended"), PillTone::Info)
                        .icon(IconName::Check),
                )
                .child(status_banner(
                    ElementId::Name(SharedString::new_static("test-banner")),
                    IconName::Info,
                    PillTone::Warning,
                    SharedString::new_static("Status banner body"),
                    None,
                    cx,
                ))
                .child(
                    status_dot(px(7.), cx.theme().primary).debug_selector(|| "status-dot".into()),
                )
                .child(
                    status_dot_icon(IconName::Check, cx.theme().success, 1.0)
                        .debug_selector(|| "status-dot-icon".into()),
                )
        }
    }

    #[gpui_kit::test]
    fn pill_and_status_banner_render_with_valid_bounds(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds::centered(
                None,
                size(px(480.), px(240.)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| PillGallery))
                .expect("open test window")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();

        let bounds = vcx.debug_bounds("pill-neutral").expect("pill rendered");
        assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));

        let dot = vcx.debug_bounds("status-dot").expect("status_dot rendered");
        assert_eq!(dot.size.width, px(7.));
        assert_eq!(dot.size.height, px(7.));

        let icon_dot = vcx
            .debug_bounds("status-dot-icon")
            .expect("status_dot_icon rendered");
        assert!(icon_dot.size.width > px(0.) && icon_dot.size.width == icon_dot.size.height);
    }
}
