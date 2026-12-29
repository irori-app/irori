//! Non-generic capsule button wrapper around `gpui_kit::component::button::Button`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, Size,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, ElementId, InteractiveElement as _, IntoElement, RenderOnce, SharedString,
    Styled as _, Window,
};

use super::pill::CAPSULE_RADIUS;
use super::setting_row::RowClickFn;
use crate::surface::hairline_strong;

/// Visual emphasis variant for [`CapsuleBtn`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapsuleBtnVariant {
    Primary,
    Outline,
    Ghost,
    Danger,
}

/// Non-generic capsule-rounded action button shared across desktop screens.
#[derive(IntoElement)]
pub struct CapsuleBtn {
    pub id: ElementId,
    pub debug_id: Option<SharedString>,
    pub label: Option<SharedString>,
    pub icon: Option<IconName>,
    pub tooltip: Option<SharedString>,
    pub a11y_label: Option<SharedString>,
    pub variant: CapsuleBtnVariant,
    pub size: Size,
    pub compact: bool,
    pub disabled: bool,
    pub loading: bool,
    pub toggled: Option<bool>,
    pub on_click: Option<RowClickFn>,
}

impl CapsuleBtn {
    pub fn new(id: ElementId, variant: CapsuleBtnVariant) -> Self {
        Self {
            id,
            debug_id: None,
            label: None,
            icon: None,
            tooltip: None,
            a11y_label: None,
            variant,
            size: Size::Small,
            compact: false,
            disabled: false,
            loading: false,
            toggled: None,
            on_click: None,
        }
    }

    pub fn primary(id: &'static str, label: SharedString) -> Self {
        Self::labeled(id, CapsuleBtnVariant::Primary, label)
    }

    pub fn outline(id: &'static str, label: SharedString) -> Self {
        Self::labeled(id, CapsuleBtnVariant::Outline, label)
    }

    pub fn ghost(id: &'static str, label: SharedString) -> Self {
        Self::labeled(id, CapsuleBtnVariant::Ghost, label)
    }

    pub fn danger(id: &'static str, label: SharedString) -> Self {
        Self::labeled(id, CapsuleBtnVariant::Danger, label)
    }

    fn labeled(id: &'static str, variant: CapsuleBtnVariant, label: SharedString) -> Self {
        let mut btn = Self::new(id.into(), variant);
        btn.label = Some(label);
        btn
    }

    pub fn icon_only(id: &'static str, icon: IconName, a11y_label: SharedString) -> Self {
        let mut btn = Self::new(id.into(), CapsuleBtnVariant::Ghost);
        btn.icon = Some(icon);
        btn.compact = true;
        btn.tooltip = Some(a11y_label.clone());
        btn.a11y_label = Some(a11y_label);
        btn
    }
}

impl RenderOnce for CapsuleBtn {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let rounded = if self.label.is_some() && crate::surface::is_night(cx) {
            cx.theme().radius
        } else {
            CAPSULE_RADIUS
        };
        let btn = Button::new(self.id)
            .rounded(rounded)
            .with_size(self.size)
            .disabled(self.disabled)
            .loading(self.loading);
        let btn = match self.variant {
            CapsuleBtnVariant::Primary => btn.primary(),
            CapsuleBtnVariant::Outline => btn.outline(),
            CapsuleBtnVariant::Ghost => btn.ghost(),
            CapsuleBtnVariant::Danger => btn.danger(),
        };
        btn.when_some(self.toggled, |b, t| b.selected(t).toggled(t))
            .when(self.compact, |b| b.compact())
            .when_some(self.label, |b, l| b.label(l))
            .when_some(self.icon, |b, i| b.icon(i))
            .when_some(self.tooltip, |b, t| b.tooltip(t))
            .when_some(self.a11y_label, |b, a| b.accessibility_label(a))
            .when_some(self.debug_id, |b, s| {
                b.debug_selector(move || s.to_string())
            })
            .when_some(self.on_click, |b, cb| {
                b.on_click(move |ev, w, cx| cb(ev, w, cx))
            })
    }
}

/// Fluent ergonomic extension helpers shared across settings and tuning panels
/// for configuring [`CapsuleBtn`] instances.
pub trait CapsuleBtnExt: Sized {
    fn btn_icon(self, icon: IconName) -> Self;
    fn xs(self) -> Self;
    fn md(self) -> Self;
    fn tip(self, tip: SharedString) -> Self;
    fn tip_a11y(self, tip: SharedString) -> Self;
    fn debug(self, id: impl Into<SharedString>) -> Self;
    fn off(self, disabled: bool) -> Self;
    fn busy(self, loading: bool) -> Self;
    fn on_press(self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self;
    fn with_icon(self, icon: IconName) -> Self;
    fn with_disabled(self, disabled: bool) -> Self;
    fn with_loading(self, loading: bool) -> Self;
    fn with_debug(self, selector: &'static str) -> Self;
    fn with_tip(self, tooltip: SharedString) -> Self;
    fn on_click_fn(self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self;
}

impl CapsuleBtnExt for CapsuleBtn {
    fn btn_icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    fn xs(mut self) -> Self {
        self.size = Size::XSmall;
        self
    }
    fn md(mut self) -> Self {
        self.size = Size::Medium;
        self
    }
    fn tip(mut self, tip: SharedString) -> Self {
        self.tooltip = Some(tip);
        self
    }
    fn tip_a11y(mut self, tip: SharedString) -> Self {
        self.tooltip = Some(tip.clone());
        self.a11y_label = Some(tip);
        self
    }
    fn debug(mut self, id: impl Into<SharedString>) -> Self {
        self.debug_id = Some(id.into());
        self
    }
    fn off(mut self, disabled: bool) -> Self {
        self.disabled |= disabled;
        self
    }
    fn busy(mut self, loading: bool) -> Self {
        self.loading = loading;
        self.disabled |= loading;
        self
    }
    fn on_press(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
    fn with_icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    fn with_loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }
    fn with_debug(mut self, selector: &'static str) -> Self {
        self.debug_id = Some(SharedString::new_static(selector));
        self
    }
    fn with_tip(mut self, tooltip: SharedString) -> Self {
        self.tooltip = Some(tooltip);
        self
    }
    fn on_click_fn(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

/// Concise [`CapsuleBtn`] builder (default `Size::Small`).
pub fn cap_btn(
    id: impl Into<ElementId>,
    variant: CapsuleBtnVariant,
    icon: Option<IconName>,
    label: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    CapsuleBtn {
        icon,
        label: Some(label),
        on_click: Some(Box::new(on_click)),
        ..CapsuleBtn::new(id.into(), variant)
    }
}

/// Concise extra-small [`CapsuleBtn`] builder.
pub fn cap_btn_xs(
    id: impl Into<ElementId>,
    variant: CapsuleBtnVariant,
    icon: Option<IconName>,
    label: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    CapsuleBtn {
        size: Size::XSmall,
        ..cap_btn(id, variant, icon, label, on_click)
    }
}

/// Concise icon-only ghost [`CapsuleBtn`] with tooltip and accessibility label.
pub fn cap_icon_btn(
    id: impl Into<ElementId>,
    size: Size,
    icon: IconName,
    tip: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    CapsuleBtn {
        size,
        icon: Some(icon),
        tooltip: Some(tip.clone()),
        a11y_label: Some(tip),
        on_click: Some(Box::new(on_click)),
        ..CapsuleBtn::new(id.into(), CapsuleBtnVariant::Ghost)
    }
}

/// Small tonal secondary capsule [`Button`] with strong hairline border (for dropdowns & actions).
pub fn tonal_secondary_btn(
    id: impl Into<ElementId>,
    icon: IconName,
    label: SharedString,
    bg_alpha: f32,
    cx: &App,
) -> Button {
    let t = cx.theme();
    let variant = ButtonCustomVariant::new(cx)
        .color(t.secondary.opacity(bg_alpha))
        .foreground(t.foreground)
        .hover(t.secondary_hover)
        .active(t.secondary_active);
    Button::new(id)
        .small()
        .custom(variant)
        .border_1()
        .border_color(hairline_strong(cx))
        .rounded_full()
        .icon(icon)
        .label(label)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::component::{h_flex, v_flex};
    use gpui_kit::{
        AppContext as _, Bounds, Context, Modifiers, ParentElement as _, Render, Styled as _,
        TestAppContext, VisualTestContext, Window, WindowBounds, WindowOptions, px, size,
    };

    use super::*;

    #[derive(Clone, Default)]
    struct ClickCounters {
        enabled: Rc<Cell<usize>>,
        disabled: Rc<Cell<usize>>,
        loading: Rc<Cell<usize>>,
    }

    fn with_debug(mut btn: CapsuleBtn, sel: &'static str) -> CapsuleBtn {
        btn.debug_id = Some(SharedString::new_static(sel));
        btn
    }

    struct ButtonHarness {
        clicks: ClickCounters,
    }

    impl Render for ButtonHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let enabled_clicks = self.clicks.enabled.clone();
            let disabled_clicks = self.clicks.disabled.clone();
            let loading_clicks = self.clicks.loading.clone();

            let mut primary = with_debug(
                CapsuleBtn::primary("btn-primary", SharedString::new_static("Install")),
                "btn-primary",
            );
            primary.icon = Some(IconName::Check);
            primary.on_click = Some(Box::new(move |_, _, _| {
                enabled_clicks.set(enabled_clicks.get() + 1);
            }));

            let mut outline = with_debug(
                CapsuleBtn::outline("btn-outline", SharedString::new_static("Options")),
                "btn-outline",
            );
            outline.size = Size::XSmall;
            outline.toggled = Some(true);

            let mut ghost = with_debug(
                CapsuleBtn::ghost("btn-ghost", SharedString::new_static("Details")),
                "btn-ghost",
            );
            ghost.size = Size::Medium;

            let mut danger = with_debug(
                CapsuleBtn::danger("btn-danger", SharedString::new_static("Remove")),
                "btn-danger",
            );
            danger.icon = Some(IconName::Trash);

            let mut disabled = with_debug(
                CapsuleBtn::outline("btn-disabled", SharedString::new_static("Disabled")),
                "btn-disabled",
            );
            disabled.disabled = true;
            disabled.on_click = Some(Box::new(move |_, _, _| {
                disabled_clicks.set(disabled_clicks.get() + 1);
            }));

            let mut loading = with_debug(
                CapsuleBtn::primary("btn-loading", SharedString::new_static("Working")),
                "btn-loading",
            );
            loading.loading = true;
            loading.on_click = Some(Box::new(move |_, _, _| {
                loading_clicks.set(loading_clicks.get() + 1);
            }));

            v_flex()
                .w(px(520.))
                .gap_3()
                .p_3()
                .child(
                    h_flex()
                        .gap_2()
                        .child(primary)
                        .child(outline)
                        .child(ghost)
                        .child(danger)
                        .child(with_debug(
                            CapsuleBtn::icon_only(
                                "btn-icon",
                                IconName::Info,
                                SharedString::new_static("More info"),
                            ),
                            "btn-icon",
                        )),
                )
                .child(h_flex().gap_2().child(disabled).child(loading))
        }
    }

    fn open_harness(cx: &mut TestAppContext) -> (VisualTestContext, ClickCounters) {
        cx.update(gpui_kit::init);
        let clicks = ClickCounters::default();
        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(560.), px(280.)),
                cx,
            ))),
            ..Default::default()
        });
        let harness_clicks = clicks.clone();
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |_, cx| {
                cx.new(|_| ButtonHarness {
                    clicks: harness_clicks,
                })
            })
            .expect("open test window")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        (vcx, clicks)
    }

    #[gpui_kit::test]
    fn capsule_btn_renders_all_variants_and_handles_clicks(cx: &mut TestAppContext) {
        let (mut vcx, clicks) = open_harness(cx);

        for selector in [
            "btn-primary",
            "btn-outline",
            "btn-ghost",
            "btn-danger",
            "btn-icon",
            "btn-disabled",
            "btn-loading",
        ] {
            let bounds = vcx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} rendered"));
            assert!(
                bounds.size.width > px(0.) && bounds.size.height > px(0.),
                "{selector} bounds empty: {bounds:?}"
            );
        }

        let enabled = vcx.debug_bounds("btn-primary").expect("enabled bounds");
        vcx.simulate_click(enabled.center(), Modifiers::default());
        vcx.run_until_parked();
        assert_eq!(clicks.enabled.get(), 1);

        let disabled = vcx.debug_bounds("btn-disabled").expect("disabled bounds");
        vcx.simulate_click(disabled.center(), Modifiers::default());
        vcx.run_until_parked();
        assert_eq!(clicks.disabled.get(), 0);

        let loading = vcx.debug_bounds("btn-loading").expect("loading bounds");
        vcx.simulate_click(loading.center(), Modifiers::default());
        vcx.run_until_parked();
        assert_eq!(clicks.loading.get(), 0);
    }
}
