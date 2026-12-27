//! Shared GPUI dialog controls, form helpers, and capsule button shorthands
//! used by `feature-library` and `feature-import-dialogs`.

use std::cell::Cell;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Sizable as _, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, Div, ElementId, Entity, Focusable as _,
    InteractiveElement as _, IntoElement as _, ParentElement as _, PathPromptOptions, Pixels,
    Render, SharedString, Stateful, Styled as _, Subscription, Window, div, rems,
    transparent_black,
};

use super::action_button::{CapsuleBtn, CapsuleBtnVariant};
use super::dialog_helpers::{ModalShellSpec, open_modal_shell};
use crate::style::{KeyboardFocusable as _, TEXT_CONTRAST, UiColors, legible};
use crate::surface::{hover_wash, icon_halo};
use crate::tooltip::info_tip;

pub fn pick_path(
    directories: bool,
    prompt: SharedString,
    cx: &mut App,
) -> impl Future<Output = Option<PathBuf>> + use<> {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: !directories,
        directories,
        multiple: false,
        prompt: Some(prompt),
    });
    async move { rx.await.ok()?.ok()??.into_iter().next() }
}

pub fn is_picture(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "webp" | "gif"
        )
    })
}

pub fn text(input: &Entity<InputState>, cx: &App) -> String {
    input.read(cx).value().trim().to_string()
}

pub fn optional_text(input: &Entity<InputState>, cx: &App) -> Option<String> {
    Some(text(input, cx)).filter(|s| !s.is_empty())
}

pub fn dialog_width(window: &Window, rems: f32) -> Pixels {
    window.rem_size() * rems
}

fn open_entity_modal<V: Render + 'static>(
    spec: ModalShellSpec,
    entity: Entity<V>,
    focus: Option<Entity<InputState>>,
    window: &mut Window,
    cx: &mut App,
) {
    let should_focus = Cell::new(focus.is_some());
    let body = Rc::new(move |window: &mut Window, cx: &mut App| {
        if should_focus.replace(false)
            && let Some(input) = focus.as_ref()
        {
            input.focus_handle(cx).focus(window, cx);
        }
        entity.clone().into_any_element()
    });
    open_modal_shell(spec, body, None, window, cx);
}

pub fn open_modal<V: Render + 'static>(
    title: SharedString,
    width_rems: f32,
    entity: Entity<V>,
    window: &mut Window,
    cx: &mut App,
) {
    open_entity_modal(
        ModalShellSpec::new(title, width_rems),
        entity,
        None,
        window,
        cx,
    );
}

pub fn open_modal_focused<V: Render + 'static>(
    title: SharedString,
    width_rems: f32,
    entity: Entity<V>,
    focus: Entity<InputState>,
    window: &mut Window,
    cx: &mut App,
) {
    open_entity_modal(
        ModalShellSpec::new(title, width_rems),
        entity,
        Some(focus),
        window,
        cx,
    );
}

pub fn muted_sm(text: SharedString, cx: &App) -> Div {
    div()
        .text_sm()
        .text_color(UiColors::of(cx).muted)
        .child(text)
}

pub fn muted_xs(text: SharedString, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(UiColors::of(cx).muted)
        .min_w_0()
        .child(text)
}

pub fn error_xs(text: SharedString, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(UiColors::of(cx).danger_fg)
        .child(text)
}

pub fn field_block(
    label: SharedString,
    tip: Option<(&'static str, SharedString)>,
    control: AnyElement,
    cx: &App,
) -> Div {
    let fg = UiColors::of(cx).fg;
    v_flex()
        .gap_1p5()
        .child(
            h_flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .min_w_0()
                        .text_sm()
                        .font_semibold()
                        .text_color(fg)
                        .child(label),
                )
                .when_some(tip, |row, (id, tip_text)| {
                    row.child(info_tip(id, tip_text, cx))
                }),
        )
        .child(control)
}

pub fn centered_empty(
    icon: IconName,
    message: SharedString,
    action: Option<AnyElement>,
    cx: &App,
) -> Div {
    let muted = UiColors::of(cx).muted;
    v_flex()
        .py_8()
        .gap_2p5()
        .items_center()
        .justify_center()
        .child(icon_halo(icon, muted, rems(2.2), cx))
        .child(
            div()
                .text_sm()
                .text_color(muted)
                .text_center()
                .child(message),
        )
        .when_some(action, |col, act| col.child(act))
}

pub fn spinner_notice(message: SharedString, cx: &App) -> Div {
    h_flex()
        .gap_2()
        .py_8()
        .justify_center()
        .items_center()
        .text_sm()
        .text_color(UiColors::of(cx).muted)
        .child(Spinner::new())
        .child(message)
}

pub fn selectable_pill(
    id: impl Into<ElementId>,
    label: SharedString,
    selected: bool,
    cx: &App,
) -> Stateful<Div> {
    let (c, hover) = (UiColors::of(cx), hover_wash(cx));
    let active_fg = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
    h_flex()
        .id(id.into())
        .max_w_full()
        .min_w_0()
        .items_center()
        .gap_1()
        .px_2p5()
        .py_1()
        .rounded_full()
        .border_1()
        .cursor_pointer()
        .keyboard_focusable(cx)
        .text_xs()
        .when(selected, |el| {
            el.bg(c.primary.opacity(0.18))
                .border_color(c.primary.opacity(0.55))
                .text_color(active_fg)
                .font_semibold()
        })
        .when(!selected, |el| {
            el.bg(c.secondary.opacity(0.32))
                .border_color(c.hairline)
                .text_color(c.muted)
                .hover(move |s| s.bg(hover).text_color(c.fg))
        })
        .child(div().min_w_0().truncate().child(label))
}

pub fn track_pill(id: impl Into<ElementId>, active: bool, cx: &App) -> Stateful<Div> {
    let (c, hover) = (UiColors::of(cx), hover_wash(cx));
    h_flex()
        .id(id.into())
        .items_center()
        .gap_1()
        .px_2p5()
        .py(rems(0.18))
        .rounded_full()
        .border_1()
        .border_color(if active {
            c.primary.opacity(0.55)
        } else {
            transparent_black()
        })
        .bg(if active {
            c.primary.opacity(0.16)
        } else {
            transparent_black()
        })
        .text_xs()
        .font_semibold()
        .text_color(if active { c.fg } else { c.muted })
        .cursor_pointer()
        .when(!active, |el| {
            el.hover(move |s| s.bg(hover).text_color(c.fg))
        })
        .keyboard_focusable(cx)
}

pub trait DialogBtnExt: Sized {
    fn with_icon(self, icon: IconName) -> Self;
    fn with_disabled(self, disabled: bool) -> Self;
    fn with_loading(self, loading: bool) -> Self;
    fn with_size(self, size: Size) -> Self;
    fn with_tip(self, tip: SharedString) -> Self;
    fn with_debug(self, sel: &'static str) -> Self;
    fn with_compact(self) -> Self;
    fn with_toggled(self, toggled: bool) -> Self;
    fn with_variant(self, variant: CapsuleBtnVariant) -> Self;
}

impl DialogBtnExt for CapsuleBtn {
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
    fn with_size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }
    fn with_tip(mut self, tip: SharedString) -> Self {
        self.tooltip = Some(tip);
        self
    }
    fn with_debug(mut self, sel: &'static str) -> Self {
        self.debug_id = Some(SharedString::new_static(sel));
        self
    }
    fn with_compact(mut self) -> Self {
        self.compact = true;
        self
    }
    fn with_toggled(mut self, toggled: bool) -> Self {
        self.toggled = Some(toggled);
        self
    }
    fn with_variant(mut self, variant: CapsuleBtnVariant) -> Self {
        self.variant = variant;
        self
    }
}

fn btn_with(
    id: impl Into<ElementId>,
    variant: CapsuleBtnVariant,
    label: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    let mut b = CapsuleBtn::new(id.into(), variant);
    b.label = Some(label);
    b.on_click = Some(Box::new(on_click));
    b
}

pub fn primary_btn(
    id: impl Into<ElementId>,
    label: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    btn_with(id, CapsuleBtnVariant::Primary, label, on_click)
}

pub fn outline_btn(
    id: impl Into<ElementId>,
    label: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    btn_with(id, CapsuleBtnVariant::Outline, label, on_click)
}

pub fn ghost_btn(
    id: impl Into<ElementId>,
    label: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    btn_with(id, CapsuleBtnVariant::Ghost, label, on_click)
}

pub fn danger_btn(
    id: impl Into<ElementId>,
    label: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    btn_with(id, CapsuleBtnVariant::Danger, label, on_click)
}

pub fn icon_btn(
    id: impl Into<ElementId>,
    icon: IconName,
    tip: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    let mut b = CapsuleBtn::new(id.into(), CapsuleBtnVariant::Ghost);
    b.icon = Some(icon);
    b.tooltip = Some(tip.clone());
    b.a11y_label = Some(tip);
    b.on_click = Some(Box::new(on_click));
    b
}

pub fn labeled_input<C: AppContext>(
    placeholder: SharedString,
    default_value: Option<String>,
    window: &mut Window,
    cx: &mut C,
) -> Entity<InputState> {
    cx.new(|cx| {
        let mut s = InputState::new(window, cx).placeholder(placeholder);
        if let Some(v) = default_value {
            s = s.default_value(v);
        }
        s
    })
}

pub fn subscribe_enter<V: 'static>(
    input: &Entity<InputState>,
    window: &mut Window,
    cx: &mut Context<V>,
    on_enter: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> Subscription {
    cx.subscribe_in(
        input,
        window,
        move |this, _, event, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => on_enter(this, window, cx),
            _ => {}
        },
    )
}

pub fn footer_bar(left: Option<AnyElement>, right: Vec<AnyElement>, cx: &App) -> Div {
    h_flex()
        .w_full()
        .items_center()
        .gap_2()
        .pt_2()
        .border_t_1()
        .border_color(UiColors::of(cx).hairline)
        .justify_between()
        .child(left.unwrap_or_else(|| div().into_any_element()))
        .child(h_flex().gap_2().children(right))
}

pub fn inline_rename_row(
    input: &Entity<InputState>,
    save: CapsuleBtn,
    cancel: CapsuleBtn,
    error: Option<SharedString>,
    cx: &App,
) -> Div {
    v_flex()
        .w_full()
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .child(div().flex_1().min_w_0().child(Input::new(input).small()))
                .child(save)
                .child(cancel),
        )
        .when_some(error, |d, e| d.child(error_xs(e, cx)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_picture_accepts_static_and_animated_gif_webp_formats() {
        for ok in [
            "cover.png",
            "cover.jpg",
            "cover.JPEG",
            "anim.webp",
            "anim.gif",
            "HERO.GIF",
        ] {
            assert!(is_picture(Path::new(ok)), "expected picture: {ok}");
        }
        for bad in ["game.exe", "notes.txt", "clip.mp4", "noext"] {
            assert!(!is_picture(Path::new(bad)), "unexpected picture: {bad}");
        }
    }
}
