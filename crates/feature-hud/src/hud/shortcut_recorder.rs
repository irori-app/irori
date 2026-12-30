//! Interactive keyboard shortcut recorder for MangoHud shortcuts
//! (`toggle_hud` and `toggle_preset`).
//!
//! Captures GPUI keystrokes and translates them to case-sensitive X11 keysyms
//! via [`irori_runtime::hud::keysym`], defaulting modifier tokens to the left
//! side (`Shift_L`, `Control_L`, `Alt_L`) while offering a compact `L / R`
//! side switch whenever the recorded combo includes modifiers.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, Size, h_flex, v_flex};
use gpui_kit::{
    App, Context, ElementId, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div,
    rems,
};
use irori_runtime::hud::keysym::{
    DEFAULT_TOGGLE_HUD, KeyModifiers, combo_has_modifiers, combo_modifier_side, format_toggle_hud,
    set_modifier_side,
};
use irori_settings_schema::ModifierSide;
use irori_ui::components::{CAPSULE_RADIUS, CapsuleBtn, CapsuleBtnVariant};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;

use irori_ui::settings_widgets::{SegmentedOption, capsule_choice};

const MODIFIER_CAPS: [(&str, &str); 6] = [
    ("Shift_L", "Shift (L)"),
    ("Shift_R", "Shift (R)"),
    ("Control_L", "Ctrl (L)"),
    ("Control_R", "Ctrl (R)"),
    ("Alt_L", "Alt (L)"),
    ("Alt_R", "Alt (R)"),
];

/// Format an X11 keysym combo (`Shift_R+F12`) into concise display keycaps
/// (`["Shift (R)", "F12"]`) so `render()` allocates zero strings.
fn parse_keycaps(combo: &str) -> Vec<SharedString> {
    combo
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            MODIFIER_CAPS
                .iter()
                .find_map(|&(raw, cap)| (raw == part).then(|| SharedString::new_static(cap)))
                .unwrap_or_else(|| SharedString::from(part.to_string()))
        })
        .collect()
}

/// Human-readable shortcut label (`Shift (R) + F12`) for inline help text.
pub(crate) fn format_shortcut_display(combo: &str) -> String {
    let caps = parse_keycaps(combo);
    if caps.is_empty() {
        return format_shortcut_display(DEFAULT_TOGGLE_HUD);
    }
    caps.iter()
        .map(SharedString::as_ref)
        .collect::<Vec<_>>()
        .join(" + ")
}

type ShortcutChangeHandler = Rc<dyn Fn(SharedString, &mut Window, &mut App)>;

/// Interactive MangoHud shortcut recorder.
pub struct ShortcutRecorder {
    combo: SharedString,
    keycaps: Vec<SharedString>,
    default_combo: &'static str,
    show_wayland_note: bool,
    /// Pre-formatted element IDs: `[recorder, record, side_left, side_right, reset]`.
    ids: [SharedString; 5],
    listening: bool,
    has_modifiers: bool,
    modifier_side: Option<ModifierSide>,
    focus_handle: FocusHandle,
    on_change: ShortcutChangeHandler,
    _subscriptions: Vec<Subscription>,
}

impl ShortcutRecorder {
    pub fn new(
        initial_combo: impl Into<SharedString>,
        on_change: impl Fn(SharedString, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_options(
            "hud-shortcut",
            DEFAULT_TOGGLE_HUD,
            initial_combo,
            true,
            on_change,
            window,
            cx,
        )
    }

    /// Create a shortcut recorder with a unique element ID prefix, custom reset
    /// default combo, and optional Wayland note footer.
    pub fn with_options(
        id_prefix: &'static str,
        default_combo: &'static str,
        initial_combo: impl Into<SharedString>,
        show_wayland_note: bool,
        on_change: impl Fn(SharedString, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let raw = initial_combo.into();
        let combo = if raw.trim().is_empty() {
            SharedString::new_static(default_combo)
        } else {
            raw
        };
        let focus_handle = cx.focus_handle();
        let blur_sub = cx.on_blur(&focus_handle, window, |this, _, cx| {
            if this.listening {
                this.listening = false;
                cx.notify();
            }
        });
        let ids = ["recorder", "record", "side-left", "side-right", "reset"]
            .map(|s| SharedString::from(format!("{id_prefix}-{s}")));
        Self {
            keycaps: parse_keycaps(&combo),
            has_modifiers: combo_has_modifiers(&combo),
            modifier_side: combo_modifier_side(&combo),
            combo,
            default_combo,
            show_wayland_note,
            ids,
            listening: false,
            focus_handle,
            on_change: Rc::new(on_change),
            _subscriptions: vec![blur_sub],
        }
    }

    /// Current recorded shortcut string.
    pub fn combo(&self) -> &SharedString {
        &self.combo
    }

    /// Whether the recorder is actively listening for a keystroke.
    pub fn is_listening(&self) -> bool {
        self.listening
    }

    fn store_combo(&mut self, combo: SharedString) {
        self.keycaps = parse_keycaps(&combo);
        self.has_modifiers = combo_has_modifiers(&combo);
        self.modifier_side = combo_modifier_side(&combo);
        self.combo = combo;
    }

    /// Sync the displayed combo from external settings updates without firing `on_change`.
    pub fn set_combo(&mut self, combo: impl Into<SharedString>, cx: &mut Context<Self>) {
        let next = combo.into();
        let normalized = if next.trim().is_empty() {
            SharedString::new_static(self.default_combo)
        } else {
            next
        };
        if self.combo != normalized {
            self.store_combo(normalized);
            cx.notify();
        }
    }

    fn apply_combo(&mut self, combo: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.store_combo(combo.clone());
        let cb = self.on_change.clone();
        window.defer(cx, move |window, cx| cb(combo, window, cx));
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.listening {
            return;
        }
        cx.stop_propagation();
        let key = event.keystroke.key.as_str();
        if key.eq_ignore_ascii_case("escape") {
            self.listening = false;
            cx.notify();
            return;
        }
        if key.eq_ignore_ascii_case("backspace") {
            self.listening = false;
            self.apply_combo(SharedString::new_static(self.default_combo), window, cx);
            return;
        }
        let m = event.keystroke.modifiers;
        let mods = KeyModifiers {
            shift: m.shift,
            control: m.control,
            alt: m.alt,
        };
        if let Some(formatted) = format_toggle_hud(mods, key, ModifierSide::Left) {
            self.listening = false;
            self.apply_combo(SharedString::from(formatted), window, cx);
        }
    }

    fn choose_side(&mut self, side: ModifierSide, window: &mut Window, cx: &mut Context<Self>) {
        let updated = set_modifier_side(&self.combo, side);
        self.apply_combo(SharedString::from(updated), window, cx);
    }
}

impl Focusable for ShortcutRecorder {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ShortcutRecorder {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let mono_font = cx.theme().mono_font_family.clone();
        let base_btn = Button::new(self.ids[1].clone())
            .small()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Keyboard)
            .tooltip(t("settings.hud.shortcut.click_to_record"));
        let main_btn =
            if self.listening {
                base_btn
                    .primary()
                    .label(t("settings.hud.shortcut.listening"))
            } else {
                let caps_row = h_flex().items_center().gap_1().children(
                    self.keycaps.iter().enumerate().flat_map(|(ix, cap)| {
                        let plus = (ix > 0).then(|| {
                            div()
                                .text_xs()
                                .text_color(c.muted)
                                .child(SharedString::new_static("+"))
                        });
                        let badge = div()
                            .px_1p5()
                            .py_0p5()
                            .rounded(rems(0.25))
                            .bg(c.secondary)
                            .font_family(mono_font.clone())
                            .text_xs()
                            .child(cap.clone());
                        plus.into_iter().chain(std::iter::once(badge))
                    }),
                );
                base_btn
                    .outline()
                    .accessibility_label(self.combo.clone())
                    .child(caps_row)
            }
            .on_click(cx.listener(|this, _, window, cx| {
                this.listening = true;
                this.focus_handle.focus(window, cx);
                cx.notify();
            }));

        let reset_label = t("settings.hud.shortcut.reset");
        let reset_btn = CapsuleBtn {
            size: Size::XSmall,
            icon: Some(IconName::RotateCcw),
            disabled: self.combo.as_ref() == self.default_combo,
            a11y_label: Some(reset_label.clone()),
            tooltip: Some(reset_label),
            on_click: Some(Box::new(cx.listener(|this, _, window, cx| {
                this.listening = false;
                this.apply_combo(SharedString::new_static(this.default_combo), window, cx);
            }))),
            ..CapsuleBtn::new(self.ids[4].clone().into(), CapsuleBtnVariant::Ghost)
        };

        let side_group = self.has_modifiers.then(|| {
            let sides = [
                (
                    2,
                    "settings.hud.shortcut.side_left",
                    "settings.hud.shortcut.side_left_tooltip",
                    ModifierSide::Left,
                ),
                (
                    3,
                    "settings.hud.shortcut.side_right",
                    "settings.hud.shortcut.side_right_tooltip",
                    ModifierSide::Right,
                ),
            ];
            let opts = sides.map(|(ix, lbl, tip, side)| SegmentedOption {
                id: ElementId::Name(self.ids[ix].clone()),
                debug_id: self.ids[ix].to_string(),
                label: t(lbl),
                tooltip: Some(t(tip)),
                selected: self.modifier_side == Some(side),
                on_click: Box::new(
                    cx.listener(move |this, _, w, cx| this.choose_side(side, w, cx)),
                ),
            });
            capsule_choice(opts, false, cx)
        });

        let row = h_flex()
            .gap_1p5()
            .items_center()
            .children(side_group)
            .child(main_btn)
            .child(reset_btn);
        let note = self.show_wayland_note.then(|| {
            div()
                .text_xs()
                .text_color(c.muted)
                .max_w_80()
                .text_right()
                .child(t("settings.hud.shortcut.wayland_note"))
        });

        v_flex()
            .id(self.ids[0].clone())
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .gap_1()
            .items_end()
            .child(row)
            .children(note)
    }
}
