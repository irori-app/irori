//! Shared circular Hue/Saturation color wheel popover component.

mod math;
mod render;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Selectable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Bounds, Context, Entity, Hsla, InteractiveElement as _, IntoElement,
    Pixels, Point, RenderImage, RenderOnce, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px, rgb,
};

pub use math::{
    WHEEL_TEX_SIZE, hex6_to_hsv, hs_to_wheel_offset, hsla_to_hex6, hsv_to_hex6, hsv_to_rgb,
    rgb_to_hsv, sanitize_hex6, wcag_contrast_ratio, wheel_point_to_hs,
};
use math::{is_partial_hex, parse_hex_commit, parse_hex6};

/// On-screen diameter of the circular hue/saturation wheel in logical pixels.
pub(super) const WHEEL_SIZE_PX: f32 = 168.0;
/// Diameter of the draggable color thumb drawn on top of the wheel.
pub(super) const THUMB_SIZE_PX: f32 = 18.0;
/// Maximum dim overlay opacity on the wheel so hues remain visible even at `value = 0`.
pub(super) const MAX_WHEEL_DIM_OPACITY: f32 = 0.68;

/// What the user picked inside [`ColorWheel`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColorWheelPick {
    /// Free-picked uppercase 6-digit `RRGGBB` hex from the wheel, slider, or a hex swatch.
    Hex(String),
    /// A named quick swatch (for example `"teal"`), preserving theme-adaptive semantics.
    Named(String),
    /// The user cleared the colour ("No colour").
    Cleared,
}

/// One quick-pick swatch shown below the brightness slider.
#[derive(Clone, Debug)]
pub struct ColorWheelSwatch {
    pub id: SharedString,
    /// 6-digit hex (`RRGGBB`) representing this swatch on the wheel.
    pub hex: SharedString,
    /// Rendered swatch fill colour.
    pub color: Hsla,
    /// Optional semantic name emitted via [`ColorWheelPick::Named`] instead of hex.
    pub named: Option<SharedString>,
    /// Optional hover tooltip label.
    pub tooltip: Option<SharedString>,
}

impl ColorWheelSwatch {
    /// Construct a hex-only quick swatch (such as hardware HUD presets).
    pub fn from_hex(id: impl Into<SharedString>, hex: impl Into<SharedString>, value: u32) -> Self {
        Self {
            id: id.into(),
            hex: hex.into(),
            color: rgb(value).into(),
            named: None,
            tooltip: None,
        }
    }

    /// Construct a named theme-aware swatch (such as curated collection colours).
    pub fn named(
        id: impl Into<SharedString>,
        name: impl Into<SharedString>,
        color: Hsla,
        tooltip: SharedString,
    ) -> Self {
        Self {
            id: id.into(),
            hex: hsla_to_hex6(color).into(),
            color,
            named: Some(name.into()),
            tooltip: Some(tooltip),
        }
    }
}

/// Cached display labels rendered inside [`ColorWheel`].
#[derive(Clone, Debug)]
pub struct ColorWheelLabels {
    pub title: SharedString,
    pub brightness: SharedString,
    pub quick_swatches: SharedString,
    pub reset: SharedString,
    /// Accessibility label of the editable hex field.
    pub hex_input: SharedString,
    /// Template containing `{ratio}` rendered when low contrast is reported.
    pub low_contrast_template: SharedString,
}

/// Behaviour of the reset/clear icon button next to the hex readout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColorWheelReset {
    /// Reset back to a fixed 6-digit hex default (MangoHud slots).
    DefaultHex(String),
    /// Clear the colour entirely ("No colour"), disabled when `has_value` is false.
    Clear { has_value: bool },
}

/// Target color configuration passed to [`ColorWheel::new`] and [`ColorWheel::rebind`].
#[derive(Clone, Debug)]
pub struct ColorWheelTarget<'a> {
    pub hex: &'a str,
    pub fallback_hex: &'a str,
    pub reset: ColorWheelReset,
    pub pair_hex: Option<&'a str>,
}

type WheelCallback = Rc<dyn Fn(ColorWheelPick, bool, &mut Window, &mut App)>;

/// Clickable `22x22` color square used as a `Popover` trigger.
#[derive(IntoElement)]
pub struct ColorSwatchTrigger {
    id: SharedString,
    color: Hsla,
    tooltip: SharedString,
    selected: bool,
}

impl ColorSwatchTrigger {
    pub fn new(id: impl Into<SharedString>, color: Hsla, tooltip: SharedString) -> Self {
        Self {
            id: id.into(),
            color,
            tooltip,
            selected: false,
        }
    }
}

impl Selectable for ColorSwatchTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for ColorSwatchTrigger {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let border = if self.selected {
            theme.ring
        } else {
            theme.border
        };
        let hover_border = theme.foreground;
        let tip = self.tooltip;

        div()
            .id(self.id)
            .w(px(22.))
            .h(px(22.))
            .flex_shrink_0()
            .rounded(px(5.))
            .bg(self.color)
            .when(self.selected, |d| d.border_2())
            .when(!self.selected, |d| d.border_1())
            .border_color(border)
            .hover(move |s| s.border_color(hover_border))
            .cursor_pointer()
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
    }
}

/// Reusable circular Hue/Saturation wheel popover body.
pub struct ColorWheel {
    compact: bool,
    pub(super) hue: f32,
    pub(super) sat: f32,
    pub(super) value: f32,
    pub(super) dragging: bool,
    syncing_slider: bool,
    pub(super) wheel_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub(super) wheel_image: Arc<RenderImage>,
    pub(super) value_slider: Entity<SliderState>,
    on_pick: WheelCallback,
    pub(super) hex_raw: String,
    hex_label: SharedString,
    pub(super) value_pct_label: SharedString,
    fallback_hex: String,
    pub(super) reset: ColorWheelReset,
    pair_hex: Option<String>,
    pub(super) contrast_note: Option<SharedString>,
    pub(super) hex_input: Entity<InputState>,
    pub(super) labels: ColorWheelLabels,
    pub(super) quick_swatches: Vec<ColorWheelSwatch>,
    _subscriptions: Vec<Subscription>,
}

impl ColorWheel {
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }
    pub fn new(
        target: ColorWheelTarget<'_>,
        labels: ColorWheelLabels,
        quick_swatches: Vec<ColorWheelSwatch>,
        wheel_image: Arc<RenderImage>,
        on_pick: impl Fn(ColorWheelPick, bool, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (hue, sat, value) = hex6_to_hsv(target.hex, target.fallback_hex);
        let value_slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(1.0)
                .step(0.01)
                .default_value(value)
        });
        let sub = cx.subscribe_in(
            &value_slider,
            window,
            |this, _, event: &SliderEvent, window, cx| {
                if this.syncing_slider {
                    return;
                }
                let (v, released) = match event {
                    SliderEvent::Change(val) => (val.start(), false),
                    SliderEvent::Release(val) => (val.start(), true),
                };
                this.value = v.clamp(0.0, 1.0);
                this.mark_has_value();
                this.refresh_cached_labels();
                this.sync_hex_input(false, window, cx);
                this.emit_hex(released, window, cx);
                cx.notify();
            },
        );
        let hex_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("#RRGGBB")
                .validate(|text, _| is_partial_hex(text))
        });
        let hex_sub = cx.subscribe_in(
            &hex_input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.on_hex_typed(window, cx),
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    this.commit_hex_input(window, cx);
                }
                InputEvent::Focus => {
                    this.hex_input
                        .update(cx, |state, cx| state.select_all(window, cx));
                }
            },
        );
        let mut this = Self {
            compact: false,
            hue,
            sat,
            value,
            dragging: false,
            syncing_slider: false,
            wheel_bounds: Rc::new(Cell::new(Bounds::default())),
            wheel_image,
            value_slider,
            on_pick: Rc::new(on_pick),
            hex_raw: String::new(),
            hex_label: SharedString::default(),
            value_pct_label: SharedString::default(),
            fallback_hex: sanitize_hex6(target.fallback_hex, "FFFFFF"),
            reset: target.reset,
            pair_hex: target.pair_hex.map(str::to_string),
            contrast_note: None,
            hex_input,
            labels,
            quick_swatches,
            _subscriptions: vec![sub, hex_sub],
        };
        this.refresh_cached_labels();
        this.sync_hex_input(true, window, cx);
        this
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Update displayed labels (for example after a live language switch).
    pub fn set_labels(
        &mut self,
        labels: ColorWheelLabels,
        update_title: bool,
        cx: &mut Context<Self>,
    ) {
        let keep_title = if update_title {
            labels.title
        } else {
            self.labels.title.clone()
        };
        self.labels = ColorWheelLabels {
            title: keep_title,
            ..labels
        };
        self.refresh_cached_labels();
        cx.notify();
    }

    /// Replace the quick swatches list (for example after a theme switch).
    pub fn set_quick_swatches(&mut self, swatches: Vec<ColorWheelSwatch>, cx: &mut Context<Self>) {
        self.quick_swatches = swatches;
        cx.notify();
    }

    /// Rebind a shared wheel instance to a new target (another HUD slot or category).
    pub fn rebind(
        &mut self,
        title: SharedString,
        target: ColorWheelTarget<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.labels.title = title;
        self.fallback_hex = sanitize_hex6(target.fallback_hex, "FFFFFF");
        self.reset = target.reset;
        self.pair_hex = target.pair_hex.map(str::to_string);
        self.dragging = false;
        self.apply_external_hex(target.hex, window, cx);
    }

    /// Sync the wheel to an externally edited hex value when not actively dragging.
    pub fn sync_external_hex(
        &mut self,
        hex: &str,
        pair_hex: Option<&str>,
        reset: Option<ColorWheelReset>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dragging {
            return;
        }
        self.pair_hex = pair_hex.map(str::to_string);
        if let Some(reset) = reset {
            self.reset = reset;
        }
        self.apply_external_hex(hex, window, cx);
    }

    fn apply_external_hex(&mut self, hex: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (h, s, v) = hex6_to_hsv(hex, &self.fallback_hex);
        self.hue = h;
        self.sat = s;
        self.value = v;
        self.sync_value_slider(window, cx);
        self.refresh_cached_labels();
        self.sync_hex_input(false, window, cx);
        cx.notify();
    }

    fn mark_has_value(&mut self) {
        if let ColorWheelReset::Clear { has_value } = &mut self.reset {
            *has_value = true;
        }
    }

    fn sync_value_slider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.syncing_slider = true;
        let value = self.value;
        self.value_slider
            .update(cx, |s, cx| s.set_value(value, window, cx));
        self.syncing_slider = false;
    }

    fn refresh_cached_labels(&mut self) {
        let hex = hsv_to_hex6(self.hue, self.sat, self.value);
        let pct = (self.value * 100.0).round() as u8;
        self.contrast_note = self.pair_hex.as_deref().and_then(|other| {
            let ratio = wcag_contrast_ratio(&hex, other);
            (ratio < 4.5).then(|| {
                let ratio_str = format!("{ratio:.1}");
                SharedString::from(
                    self.labels
                        .low_contrast_template
                        .replace("{ratio}", &ratio_str),
                )
            })
        });
        self.hex_label = SharedString::from(format!("#{hex}"));
        self.hex_raw = hex;
        self.value_pct_label = SharedString::from(format!("{pct}%"));
    }

    fn sync_hex_input(&mut self, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.hex_input.read(cx).value();
        if !force && parse_hex6(&typed).as_deref() == Some(self.hex_raw.as_str()) {
            return;
        }
        if typed.as_ref() == self.hex_label.as_ref() {
            return;
        }
        let label = self.hex_label.clone();
        self.hex_input
            .update(cx, |state, cx| state.set_value(label, window, cx));
    }

    fn on_hex_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.hex_input.read(cx).value();
        if let Some(hex) = parse_hex6(&typed)
            && hex != self.hex_raw
        {
            self.apply_typed_hex(&hex, window, cx);
        }
    }

    fn commit_hex_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.hex_input.read(cx).value();
        match parse_hex_commit(&typed) {
            Some(hex) if hex != self.hex_raw => self.apply_typed_hex(&hex, window, cx),
            _ => {}
        }
        self.sync_hex_input(true, window, cx);
    }

    fn apply_typed_hex(&mut self, hex: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (h, s, v) = hex6_to_hsv(hex, &self.fallback_hex);
        self.hue = h;
        self.sat = s;
        self.value = v;
        self.mark_has_value();
        self.sync_value_slider(window, cx);
        self.refresh_cached_labels();
        self.emit_hex(true, window, cx);
        cx.notify();
    }

    pub(super) fn pick_from_point(
        &mut self,
        position: Point<Pixels>,
        released: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let bounds = self.wheel_bounds.get();
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        let radius = width.min(height) * 0.5;
        if radius <= f32::EPSILON {
            return;
        }
        let cx_px = f32::from(bounds.origin.x) + width * 0.5;
        let cy_px = f32::from(bounds.origin.y) + height * 0.5;
        let dx = f32::from(position.x) - cx_px;
        let dy = f32::from(position.y) - cy_px;
        let (hue, sat) = wheel_point_to_hs(dx, dy, radius);
        self.hue = hue;
        self.sat = sat;
        self.mark_has_value();
        self.refresh_cached_labels();
        self.sync_hex_input(false, window, cx);
        self.emit_hex(released, window, cx);
        cx.notify();
    }

    pub(super) fn pick_swatch(
        &mut self,
        hex: &str,
        named: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (h, s, v) = hex6_to_hsv(hex, &self.fallback_hex);
        self.hue = h;
        self.sat = s;
        self.value = v;
        self.mark_has_value();
        self.sync_value_slider(window, cx);
        self.refresh_cached_labels();
        self.sync_hex_input(false, window, cx);
        let pick = match named {
            Some(name) => ColorWheelPick::Named(name),
            None => ColorWheelPick::Hex(self.hex_raw.clone()),
        };
        let cb = self.on_pick.clone();
        cb(pick, true, window, cx);
        cx.notify();
    }

    pub(super) fn trigger_reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.reset {
            ColorWheelReset::DefaultHex(default_hex) => {
                let hex = default_hex.clone();
                self.pick_swatch(&hex, None, window, cx);
            }
            ColorWheelReset::Clear { has_value } => {
                *has_value = false;
                let cb = self.on_pick.clone();
                cb(ColorWheelPick::Cleared, true, window, cx);
                cx.notify();
            }
        }
    }

    pub(super) fn emit_hex(&self, released: bool, window: &mut Window, cx: &mut Context<Self>) {
        let hex = hsv_to_hex6(self.hue, self.sat, self.value);
        let cb = self.on_pick.clone();
        cb(ColorWheelPick::Hex(hex), released, window, cx);
    }
}
