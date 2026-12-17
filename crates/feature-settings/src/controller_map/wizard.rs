//! Sequential 17-button physical controller calibration spotlight modal.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, AppContext as _, Context, ElementId, Entity,
    Hsla, Image, ImageFormat, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div,
    img, rems,
};
use irori_bigpicture::gamepad::bindings::{ButtonMap, CALIBRATION_ORDER};
use irori_bigpicture::gamepad::drawing::{self, Colours, Part, Shape};
use irori_bigpicture::gamepad::{
    self, ControllerInfo, ControllerKind,
    PadButton::{self, *},
};
use irori_ui::art::LruImageCache;
use irori_ui::components::CapsuleBtnVariant as V;
use irori_ui::i18n::{t, t_args};
use irori_ui::motion;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::appearance::hex;

use super::{
    ButtonMapPanel, abs_center, abs_rect, btn_ic, btn_sm, card_box, col, dot, guide_label,
    is_round_button, layout_family_name, render_keycap, row, row_between, sync_profile_files_async,
    txt_xs,
};

pub(super) const ADVANCE_DELAY: Duration = Duration::from_millis(160);
const STAGE_WIDTH_REM: f32 = 28.0;
const SPOT_LABELS: &[PadButton] = &[
    LeftTrigger,
    RightTrigger,
    LeftShoulder,
    RightShoulder,
    South,
    East,
    West,
    North,
    LeftStickClick,
    RightStickClick,
];

pub(super) fn calibration_cap_label(button: PadButton, shown: ControllerKind) -> SharedString {
    match button {
        DPadUp => "↑".into(),
        DPadDown => "↓".into(),
        DPadLeft => "←".into(),
        DPadRight => "→".into(),
        Guide => guide_label(shown).into(),
        other => shown.button_label(other).into(),
    }
}

pub(super) fn calibration_button_name(button: PadButton, shown: ControllerKind) -> SharedString {
    match button {
        DPadUp => t("settings.controller_map.wizard.button.dpad_up"),
        DPadDown => t("settings.controller_map.wizard.button.dpad_down"),
        DPadLeft => t("settings.controller_map.wizard.button.dpad_left"),
        DPadRight => t("settings.controller_map.wizard.button.dpad_right"),
        LeftStickClick => t_args(
            "settings.controller_map.wizard.button.left_stick_click",
            &[("label", shown.button_label(button))],
        ),
        RightStickClick => t_args(
            "settings.controller_map.wizard.button.right_stick_click",
            &[("label", shown.button_label(button))],
        ),
        Guide => guide_label(shown).into(),
        other => shown.button_label(other).into(),
    }
}

#[cfg(test)]
pub(crate) fn open_calibration_wizard(
    target: ControllerInfo,
    window: &mut Window,
    cx: &mut App,
) -> Entity<CalibrationWizard> {
    open_calibration_wizard_for_profile(target, None, window, cx)
}

pub(crate) fn open_calibration_wizard_for_profile(
    target: ControllerInfo,
    profile_id: Option<String>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<CalibrationWizard> {
    let view = cx.new(|cx| CalibrationWizard::new(target, profile_id, window, cx));
    let rem = window.rem_size();
    let width =
        (rem * 48.0).min((irori_ui::style::visible_size(window).width - rem * 4.0).max(rem * 32.0));
    let (on_close, dlg_view) = (view.downgrade(), view.clone());
    window.open_dialog(cx, move |dialog, _, _| {
        let on_close = on_close.clone();
        dialog
            .w(width)
            .overlay(true)
            .overlay_closable(false)
            .keyboard(true)
            .on_close(move |_, _, cx| {
                let _ = on_close.update(cx, |this, cx| this.release_capture(cx));
            })
            .child(dlg_view.clone())
    });
    view
}

pub(crate) struct CalibrationWizard {
    target: ControllerInfo,
    profile_id: Option<String>,
    step: usize,
    assignments: [Option<PadButton>; CALIBRATION_ORDER.len()],
    warning: Option<SharedString>,
    confirmed: Option<(usize, PadButton)>,
    advance_task: Option<Task<()>>,
    capture: Option<gamepad::ButtonCapture>,
    images: Entity<LruImageCache>,
    stage_svg: Option<(String, Arc<Image>)>,
    window_handle: gpui_kit::AnyWindowHandle,
    _subscriptions: Vec<Subscription>,
}

fn wizard_footer(left: AnyElement, right: AnyElement, border: Hsla) -> AnyElement {
    row_between()
        .pt_2()
        .border_t_1()
        .border_color(border)
        .gap_2()
        .child(left)
        .child(right)
        .into_any_element()
}

impl CalibrationWizard {
    pub(crate) fn new(
        target: ControllerInfo,
        profile_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = models(cx).settings.clone();
        let (window_handle, view) = (window.window_handle(), cx.entity().downgrade());
        let capture = gamepad::capture_buttons_raw(cx, move |button, _, _, cx| {
            let _ = window_handle.update(cx, |_, _, cx| {
                let _ = view.update(cx, |this, cx| this.on_raw_button(button, cx));
            });
        });
        let mut subs = vec![cx.observe(&settings, |_, _, cx| cx.notify())];
        if let Some(nav) = cx.try_global::<irori_ui::nav::NavigatorHandle>() {
            let nav = nav.0.clone();
            subs.push(cx.observe(&nav, |this, _, cx| this.release_capture(cx)));
        }
        cx.on_release(move |this: &mut Self, cx| {
            if let Some((_, img)) = this.stage_svg.take() {
                irori_ui::art::drop_image_asset_in(img, window_handle, cx);
            }
        })
        .detach();
        Self {
            target,
            profile_id,
            step: 0,
            assignments: [None; CALIBRATION_ORDER.len()],
            warning: None,
            confirmed: None,
            advance_task: None,
            capture: Some(capture),
            images: LruImageCache::new(12, cx),
            stage_svg: None,
            window_handle,
            _subscriptions: subs,
        }
    }

    fn goto_step(&mut self, next: usize, cx: &mut Context<Self>) {
        self.advance_task = None;
        self.confirmed = None;
        self.warning = None;
        self.step = next.min(CALIBRATION_ORDER.len());
        cx.notify();
    }

    pub(crate) fn release_capture(&mut self, cx: &mut Context<Self>) {
        self.advance_task = None;
        if self.capture.take().is_some() {
            cx.notify();
        }
    }

    #[cfg(test)]
    pub(crate) fn current_step(&self) -> usize {
        self.step
    }
    pub(crate) fn current_target(&self) -> Option<PadButton> {
        CALIBRATION_ORDER.get(self.step).copied()
    }
    pub(crate) fn is_review(&self) -> bool {
        self.step >= CALIBRATION_ORDER.len()
    }
    #[cfg(test)]
    pub(crate) fn warning(&self) -> Option<&SharedString> {
        self.warning.as_ref()
    }
    fn shown_kind(&self, cx: &App) -> ControllerKind {
        ButtonMap::from_prefs(&ButtonMapPanel::prefs(cx)).display_kind(self.target.kind)
    }

    pub(crate) fn on_raw_button(&mut self, physical: PadButton, cx: &mut Context<Self>) {
        if self.is_review() || self.confirmed.is_some() {
            return;
        }
        let shown = self.shown_kind(cx);
        if let Some(ix) = self
            .assignments
            .iter()
            .position(|&s| s == Some(physical))
            .filter(|&ix| ix != self.step)
        {
            if let Some(&other) = CALIBRATION_ORDER.get(ix) {
                self.warning = Some(t_args(
                    "settings.controller_map.wizard.duplicate",
                    &[("button", calibration_button_name(other, shown).as_ref())],
                ));
                cx.notify();
            }
            return;
        }
        if let Some(slot) = self.assignments.get_mut(self.step) {
            *slot = Some(physical);
        }
        self.warning = None;
        let step_now = self.step;
        self.confirmed = Some((step_now, physical));
        self.advance_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ADVANCE_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                this.advance_task = None;
                if this.step == step_now {
                    this.confirmed = None;
                    this.step = (this.step + 1).min(CALIBRATION_ORDER.len());
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub(crate) fn go_back(&mut self, cx: &mut Context<Self>) {
        self.goto_step(self.step.saturating_sub(1), cx);
    }
    pub(crate) fn skip_step(&mut self, cx: &mut Context<Self>) {
        if let Some(slot) = self.assignments.get_mut(self.step) {
            *slot = None;
        }
        self.goto_step(self.step + 1, cx);
    }
    pub(crate) fn jump_to_step(&mut self, index: usize, cx: &mut Context<Self>) {
        self.goto_step(index, cx);
    }
    pub(crate) fn start_over(&mut self, cx: &mut Context<Self>) {
        self.assignments = [None; CALIBRATION_ORDER.len()];
        self.goto_step(0, cx);
    }

    pub(crate) fn save_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pairs: Vec<_> = CALIBRATION_ORDER
            .iter()
            .zip(self.assignments.iter())
            .filter_map(|(&logical, phys)| phys.map(|p| (p, logical)))
            .collect();
        let prefs = ButtonMapPanel::prefs(cx);
        let (id, sdl) = (self.target.identity(), Some(self.target.sdl_profile()));
        let next = match self.profile_id.as_deref() {
            Some(pid) => ButtonMap::saving_game_profile(&prefs, pid, &id, sdl, &pairs),
            None => ButtonMap::saving_calibration_with_sdl(&prefs, &id, sdl, &pairs),
        };
        sync_profile_files_async(next.clone(), cx);
        backend(cx).settings.update_app(|s| s.controller = next);
        self.release_capture(cx);
        window.close_dialog(cx);
        window.push_notification(
            Notification::success(t_args(
                "settings.controller_map.wizard.saved_toast",
                &[("controller", self.target.name.as_str())],
            )),
            cx,
        );
    }

    pub(crate) fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.release_capture(cx);
        window.close_dialog(cx);
    }

    fn render_spotlight_stage(&mut self, target_btn: PadButton, cx: &mut App) -> AnyElement {
        let (c, t) = (UiColors::of(cx), cx.theme());
        let (fg_p, ring, radius_lg) = (t.primary_foreground, t.ring, t.radius_lg);
        let colours = Colours {
            body: hex(c.secondary),
            outline: hex(c.border),
            part: hex(c.muted_bg),
            lit: hex(c.secondary.blend(c.primary.opacity(0.24))),
            lit_stroke: hex(c.secondary.blend(c.primary.opacity(0.68))),
            active: hex(c.primary),
            ring: hex(ring),
        };
        let shown = self.shown_kind(cx);
        let shape = Shape::of(shown);
        let confirmed = self.confirmed.is_some_and(|(s, _)| s == self.step);
        let lit: Vec<_> = CALIBRATION_ORDER
            .iter()
            .zip(self.assignments.iter())
            .filter_map(|(&b, a)| a.is_some().then_some(Part::Button(b)))
            .collect();
        let (bw, bh) = (
            STAGE_WIDTH_REM,
            STAGE_WIDTH_REM * drawing::HEIGHT / drawing::WIDTH,
        );
        let svg = drawing::svg(shape, &colours, &lit, &[Part::Button(target_btn)], false);
        let (sx, sy) = drawing::spot(shape, Part::Button(target_btn));
        let (pw, ph, round_pulse) = match target_btn {
            LeftTrigger | RightTrigger => (5.2, 2.5, false),
            LeftShoulder | RightShoulder => (6.0, 2.3, false),
            LeftStickClick | RightStickClick => (4.0, 4.0, true),
            Select | Start | DPadUp | DPadDown | DPadLeft | DPadRight => (2.4, 2.4, true),
            _ => (3.1, 3.1, true),
        };

        let mut labels = Vec::with_capacity(13);
        for &btn in SPOT_LABELS {
            let (bx, by) = drawing::spot(shape, Part::Button(btn));
            let col = if btn == target_btn { fg_p } else { c.muted };
            labels.push(
                abs_center(bw * bx - 1.5, bh * by - 0.75, 3.0, 1.5)
                    .text_xs()
                    .font_bold()
                    .text_color(col)
                    .child(shown.button_label(btn)),
            );
        }
        for btn in [Select, Start, Guide] {
            let (lx, ly) = drawing::label_spot(shape, Part::Button(btn));
            let text = if btn == Guide {
                guide_label(shown)
            } else {
                shown.button_label(btn)
            };
            let col = if btn == target_btn { c.fg } else { c.muted };
            labels.push(
                abs_center(bw * lx - 2.0, bh * ly - 0.6, 4.0, 1.2)
                    .text_xs()
                    .font_medium()
                    .text_color(col)
                    .child(text),
            );
        }

        let image = match &self.stage_svg {
            Some((cached, img)) if cached == &svg => Arc::clone(img),
            _ => {
                let next = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.as_bytes().to_vec()));
                if let Some((_, old)) = self.stage_svg.replace((svg, Arc::clone(&next))) {
                    let h = self.window_handle;
                    cx.defer(move |cx| irori_ui::art::drop_image_asset_in(old, h, cx));
                }
                next
            }
        };

        let pulse = abs_rect(bw * sx - pw * 0.5, bh * sy - ph * 0.5, pw, ph)
            .id(("calibration-pulse-ring", self.step))
            .rounded(if round_pulse { rems(999.0) } else { rems(0.75) })
            .border_2()
            .border_color(if confirmed { c.success } else { ring })
            .bg(if confirmed { c.success } else { c.primary }.opacity(0.18))
            .with_animation(
                ("calibration-pulse-anim", self.step),
                Animation::new(Duration::from_millis(850))
                    .repeat()
                    .with_easing(gpui_kit::pulsating_between(0.2, 1.0)),
                |el, a| el.opacity(a),
            );
        let diagram = div()
            .image_cache(self.images.clone())
            .relative()
            .mx_auto()
            .flex_shrink_0()
            .w(rems(bw))
            .h(rems(bh))
            .child(
                abs_rect(0.0, 0.0, bw, bh)
                    .child(img(image).size_full())
                    .child(pulse)
                    .children(labels),
            );
        let card = card_box(
            radius_lg,
            c.bg.opacity(0.62),
            if confirmed { c.success } else { c.border },
        )
        .w_full()
        .p_4()
        .flex()
        .flex_col()
        .gap_2()
        .items_center()
        .justify_center()
        .child(
            row_between()
                .gap_2()
                .child(txt_xs(layout_family_name(shown), c.muted).font_medium()),
        )
        .child(diagram);

        motion::rise_in("calibration-stage-rise", card, 24.0)
    }

    fn render_progress_strip(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        row()
            .w_full()
            .gap_1()
            .children((0..CALIBRATION_ORDER.len()).map(|ix| {
                let cur = ix == self.step;
                let color = if cur {
                    c.primary
                } else if self.assignments.get(ix).copied().flatten().is_some() {
                    c.success.opacity(0.88)
                } else if ix < self.step {
                    c.border
                } else {
                    c.muted_bg
                };
                div()
                    .id(ElementId::Name(format!("wizard-step-bar-{ix}").into()))
                    .flex_1()
                    .py_1()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.jump_to_step(ix, cx)))
                    .child(
                        div()
                            .w_full()
                            .h(rems(if cur { 0.42 } else { 0.28 }))
                            .rounded_full()
                            .bg(color),
                    )
            }))
            .into_any_element()
    }

    fn render_capturing(&mut self, target_btn: PadButton, cx: &mut Context<Self>) -> AnyElement {
        let (c, radius, radius_lg, shown) = (
            UiColors::of(cx),
            cx.theme().radius,
            cx.theme().radius_lg,
            self.shown_kind(cx),
        );

        let prompt_line = if let Some((_, cap_btn)) = self.confirmed {
            let txt = t_args(
                "settings.controller_map.wizard.captured",
                &[("button", calibration_button_name(cap_btn, shown).as_ref())],
            );
            row()
                .gap_2()
                .justify_center()
                .child(
                    Icon::new(IconName::CircleCheck)
                        .small()
                        .text_color(c.success),
                )
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .text_color(c.success)
                        .child(txt),
                )
        } else {
            let live_dot = dot(0.5, c.primary)
                .id(("wizard-live-dot", self.step))
                .with_animation(
                    ("wizard-live-dot-anim", self.step),
                    Animation::new(Duration::from_millis(950))
                        .repeat()
                        .with_easing(gpui_kit::pulsating_between(0.3, 1.0)),
                    |el, a| el.opacity(a),
                );
            let cap = render_keycap(
                calibration_cap_label(target_btn, shown),
                is_round_button(target_btn),
                true,
                cx,
            );
            let txt = t_args(
                "settings.controller_map.wizard.press_prompt",
                &[(
                    "button",
                    calibration_button_name(target_btn, shown).as_ref(),
                )],
            );
            row()
                .gap_2p5()
                .justify_center()
                .child(live_dot)
                .child(cap)
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .text_color(c.fg)
                        .child(txt),
                )
        };

        let warning = self.warning.as_ref().map(|msg| {
            card_box(radius, c.warning.opacity(0.14), c.warning.opacity(0.5))
                .w_full()
                .px_3()
                .py_2()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .small()
                        .text_color(c.warning),
                )
                .child(txt_xs(msg.clone(), c.fg).flex_1().min_w_0())
        });

        let mut back = btn_sm(
            "wizard-back",
            V::Outline,
            t("settings.controller_map.wizard.back"),
            cx.listener(|this, _, _, cx| this.go_back(cx)),
        );
        back.disabled = self.step == 0;
        let skip = btn_sm(
            "wizard-skip",
            V::Ghost,
            t("settings.controller_map.wizard.skip"),
            cx.listener(|this, _, _, cx| this.skip_step(cx)),
        );
        let cancel = btn_sm(
            "wizard-cancel",
            V::Ghost,
            t("settings.controller_map.wizard.cancel"),
            cx.listener(|this, _, w, cx| this.cancel(w, cx)),
        );
        let footer = wizard_footer(
            h_flex().gap_2().child(back).child(skip).into_any_element(),
            cancel.into_any_element(),
            c.border,
        );

        let (p_bg, p_bd) = if self.confirmed.is_some() {
            (
                c.secondary.blend(c.success.opacity(0.12)),
                c.success.opacity(0.55),
            )
        } else {
            (
                c.secondary.blend(c.primary.opacity(0.08)),
                c.primary.opacity(0.42),
            )
        };
        let prompt_card = card_box(radius_lg, p_bg, p_bd)
            .w_full()
            .px_4()
            .py_3()
            .flex()
            .flex_col()
            .gap_1p5()
            .items_center()
            .child(prompt_line)
            .child(txt_xs(
                t("settings.controller_map.wizard.lock_hint"),
                c.muted,
            ));

        col()
            .gap_3()
            .child(self.render_spotlight_stage(target_btn, cx))
            .child(prompt_card)
            .children(warning)
            .child(footer)
            .into_any_element()
    }

    fn render_review(&self, cx: &mut Context<Self>) -> AnyElement {
        let (c, radius, shown) = (UiColors::of(cx), cx.theme().radius, self.shown_kind(cx));
        let mid = CALIBRATION_ORDER.len().div_ceil(2);
        let column = |range: std::ops::Range<usize>, cx: &mut Context<Self>| {
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .children(range.filter_map(|ix| {
                    let logical = *CALIBRATION_ORDER.get(ix)?;
                    let val = match self.assignments.get(ix).copied().flatten() {
                        Some(p) => render_keycap(
                            calibration_cap_label(p, shown),
                            is_round_button(p),
                            true,
                            cx,
                        ),
                        None => Tag::secondary()
                            .xsmall()
                            .outline()
                            .child(t("settings.controller_map.wizard.default_skipped"))
                            .into_any_element(),
                    };
                    Some(
                        card_box(radius, c.bg.opacity(0.45), c.border)
                            .id(ElementId::Name(format!("wizard-review-row-{ix}").into()))
                            .w_full()
                            .px_2p5()
                            .py_1p5()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .hover(move |s| s.bg(c.secondary))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| this.jump_to_step(ix, cx)))
                            .child(
                                txt_xs(calibration_button_name(logical, shown), c.fg)
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_medium(),
                            )
                            .child(val),
                    )
                }))
        };
        let (left_col, right_col) = (column(0..mid, cx), column(mid..CALIBRATION_ORDER.len(), cx));
        let start_over = btn_ic(
            "wizard-start-over",
            V::Outline,
            Size::Small,
            IconName::RotateCcw,
            Some(t("settings.controller_map.wizard.start_over")),
            cx.listener(|this, _, _, cx| this.start_over(cx)),
        );
        let cancel = btn_sm(
            "wizard-review-cancel",
            V::Ghost,
            t("settings.controller_map.wizard.cancel"),
            cx.listener(|this, _, w, cx| this.cancel(w, cx)),
        );
        let save = btn_sm(
            "wizard-save",
            V::Primary,
            t("settings.controller_map.wizard.save"),
            cx.listener(|this, _, w, cx| this.save_and_close(w, cx)),
        );
        let footer = wizard_footer(
            start_over.into_any_element(),
            h_flex()
                .gap_2()
                .child(cancel)
                .child(save)
                .into_any_element(),
            c.border,
        );
        let heading = v_flex()
            .gap_0p5()
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(c.fg)
                    .child(t("settings.controller_map.wizard.review_title")),
            )
            .child(txt_xs(
                t_args(
                    "settings.controller_map.wizard.review_subtitle",
                    &[("controller", self.target.name.as_str())],
                ),
                c.muted,
            ));

        col()
            .gap_3()
            .child(heading)
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_start()
                    .child(left_col)
                    .child(right_col),
            )
            .child(footer)
            .into_any_element()
    }
}

impl Render for CalibrationWizard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let badge = if self.is_review() {
            t("settings.controller_map.wizard.review_badge")
        } else {
            let (cur, tot) = (
                (self.step + 1).to_string(),
                CALIBRATION_ORDER.len().to_string(),
            );
            t_args(
                "settings.controller_map.wizard.step_progress",
                &[("current", cur.as_str()), ("total", tot.as_str())],
            )
        };
        let header = row_between()
            .gap_3()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .text_color(c.fg)
                            .child(t("settings.controller_map.wizard.title")),
                    )
                    .child(txt_xs(self.target.name.clone(), c.muted).truncate()),
            )
            .child(Tag::primary().xsmall().outline().child(badge));
        let body = match self.current_target() {
            Some(target_btn) => self.render_capturing(target_btn, cx),
            None => self.render_review(cx),
        };
        col()
            .gap_3()
            .child(header)
            .child(self.render_progress_strip(cx))
            .child(body)
    }
}
