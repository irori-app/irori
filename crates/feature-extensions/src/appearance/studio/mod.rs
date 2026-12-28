use super::render::{button, muted};
use super::*;
use gpui_kit::{
    ElementId, FocusHandle, InteractiveElement as _, KeyDownEvent, assets::IconName as I,
    prelude::FluentBuilder as _,
};
use irori_addon_options::Target;
use irori_ui::components::CapsuleBtnVariant;
mod controls;
mod fields;
mod layout;
pub(super) mod preview;
mod projects;
mod submit;
use fields::Key;

#[derive(PartialEq, Eq, Clone, Copy)]
pub(super) enum Page {
    Start,
    Desktop,
    Screen,
    Options,
    Layout,
    Compare,
}

pub(super) struct State {
    focus: FocusHandle,
    pub(super) pane: Page,
    index: usize,
    region: usize,
    current: Design,
    sample: preview::Cache,
    source: SharedString,
    choices: Option<Vec<(String, Design)>>,
    pending: Option<(SharedString, Design)>,
    restore_media: bool,
    pub(super) images: Option<[Arc<Image>; 2]>,
    tv: bool,
    release: Option<submit::Release>,
}

impl State {
    pub(super) fn new(current: &Design, cx: &App) -> Self {
        Self {
            focus: cx.focus_handle(),
            pane: Page::Start,
            index: 0,
            region: 0,
            current: current.clone(),
            sample: Default::default(),
            source: t("ui.exe_picker.badge_current"),
            choices: None,
            pending: None,
            restore_media: false,
            images: None,
            tv: false,
            release: None,
        }
    }

    fn fields(&self, scope: Scope) -> Vec<Key> {
        use Key::*;
        match self.pane {
            Page::Desktop => vec![
                Background, Panel, Text, Accent, Font, Size, Border, Opacity, Sidebar, Radius,
                Lift, Density,
            ],
            Page::Screen => vec![
                Background, Panel, Text, Accent, Font, Layout, Shape, Expand, Focus, Auto,
            ],
            Page::Options => {
                let mut v = vec![Remix, Expose(Target::Accent)];
                if scope.desktop() {
                    v.extend([
                        Expose(Target::Density),
                        Expose(Target::Radius),
                        Expose(Target::Lift),
                    ]);
                }
                if scope.screen() {
                    v.extend([Expose(Target::GameAccent), Expose(Target::Home)]);
                }
                v
            }
            _ => vec![],
        }
    }
}

impl Sheet {
    fn change_page(&mut self, pane: Page, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.studio else { return };
        s.pane = pane;
        s.index = 0;
        s.region = 0;
        if pane == Page::Layout {
            s.tv = !self.session.current().draft.scope.desktop();
        }
        s.choices = None;
        s.pending = None;
        s.images = None;
        s.restore_media = false;
        s.focus.focus(w, cx);
        if pane == Page::Compare {
            let scope = self.session.current().draft.scope;
            self.compare(!scope.desktop(), w, cx);
        }
        cx.notify();
    }
    fn history(&mut self, forward: bool, w: &mut Window, cx: &mut Context<Self>) {
        if !self.busy
            && self.session.step(forward)
            && let Some(s) = &mut self.studio
        {
            let scope = self.session.current().draft.scope;
            if (s.pane == Page::Desktop && !scope.desktop())
                || (s.pane == Page::Screen && !scope.screen())
            {
                s.pane = Page::Start;
            }
            if s.pane == Page::Layout {
                s.tv = scope.screen() && (s.tv || !scope.desktop());
            }
            s.index = s.index.min(s.fields(scope).len().saturating_sub(1));
            s.focus.focus(w, cx);
            if s.pane == Page::Compare {
                let tv = scope.screen() && (s.tv || !scope.desktop());
                self.compare(tv, w, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(s) = &self.studio else {
            return self.choose(cx);
        };
        let scope = self.session.current().draft.scope;
        let mut tabs = h_flex().flex_wrap().gap_1().w_full();
        for (page, id, label, show) in [
            (
                Page::Start,
                "studio-start",
                t("addons.studio.project"),
                true,
            ),
            (
                Page::Desktop,
                "studio-desktop",
                t("settings.addons.target.desktop"),
                scope.desktop(),
            ),
            (
                Page::Screen,
                "studio-tv",
                t("settings.addons.target.bigpicture"),
                scope.screen(),
            ),
            (
                Page::Layout,
                "studio-layout",
                t("bigpicture.editor.layout"),
                true,
            ),
            (
                Page::Options,
                "studio-options",
                t("bigpicture.page.options"),
                true,
            ),
            (
                Page::Compare,
                "studio-compare",
                t("addons.studio.compare"),
                true,
            ),
        ] {
            if show {
                let view = cx.entity();
                tabs = tabs.child(button(id, label, s.pane == page).off(self.busy).on_press(
                    move |_, w, cx| view.update(cx, |ed, cx| ed.change_page(page, w, cx)),
                ));
            }
        }
        let mut history = h_flex()
            .gap_1()
            .flex_wrap()
            .child(muted(cx, s.source.clone()));
        for (id, key, forward) in [
            ("studio-undo", "bigpicture.hint.undo", false),
            ("studio-redo", "bigpicture.hint.redo", true),
        ] {
            let view = cx.entity();
            history = history.child(
                CapsuleBtn::ghost(id, t(key))
                    .debug(id)
                    .off(self.busy || !self.session.can_step(forward))
                    .on_press(move |_, w, cx| view.update(cx, |ed, cx| ed.history(forward, w, cx))),
            );
        }
        let content = match s.pane {
            Page::Start => self.projects(s, cx),
            Page::Layout => self.arrange(s, cx),
            Page::Compare => self.comparison(s, cx),
            _ => self.controls(s, cx),
        };
        v_flex()
            .gap_2()
            .w_full()
            .min_w_0()
            .id("studio-content")
            .track_focus(&s.focus)
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|ed, _: &irori_ui::gamepad::Up, w, cx| ed.pad("up", w, cx)))
            .on_action(cx.listener(|ed, _: &irori_ui::gamepad::Down, w, cx| ed.pad("down", w, cx)))
            .on_action(cx.listener(|ed, _: &irori_ui::gamepad::Left, w, cx| ed.pad("left", w, cx)))
            .on_action(
                cx.listener(|ed, _: &irori_ui::gamepad::Right, w, cx| ed.pad("right", w, cx)),
            )
            .on_action(
                cx.listener(|ed, _: &irori_ui::gamepad::Confirm, w, cx| ed.pad("enter", w, cx)),
            )
            .on_action(
                cx.listener(|ed, _: &irori_ui::gamepad::Alt, w, cx| ed.pad("backspace", w, cx)),
            )
            .on_action(
                cx.listener(|ed, _: &irori_ui::gamepad::PrevPage, w, cx| ed.tab(false, w, cx)),
            )
            .on_action(
                cx.listener(|ed, _: &irori_ui::gamepad::NextPage, w, cx| ed.tab(true, w, cx)),
            )
            .on_action(
                cx.listener(|ed, _: &irori_ui::gamepad::PrevTrigger, w, cx| {
                    ed.pad("pageup", w, cx)
                }),
            )
            .on_action(
                cx.listener(|ed, _: &irori_ui::gamepad::NextTrigger, w, cx| {
                    ed.pad("pagedown", w, cx)
                }),
            )
            .on_action(
                cx.listener(|ed, _: &gpui_kit::component::dialog::Confirm, w, cx| {
                    if ed.studio.as_ref().is_some_and(|s| s.focus.is_focused(w)) {
                        ed.pad("enter", w, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .child(tabs)
            .child(history)
            .child(content)
            .into_any_element()
    }
}
