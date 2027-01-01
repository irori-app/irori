use super::render::{button, muted};
use super::*;
use crate::host::components::CapsuleBtnVariant;
use gpui_kit::{
    ElementId, FocusHandle, InteractiveElement as _, KeyDownEvent, assets::IconName as I,
    prelude::FluentBuilder as _,
};
use irori_addon_options::Target;
pub(super) mod art;
mod controls;
mod materials;
mod welcome;
use workbench::looks;
mod fields;
mod layout;
pub(super) mod preview;
mod projects;
mod row;
mod submit;
pub(super) mod workbench;
use fields::{Key, KeyUi as _};

pub(super) const WIDTH: f32 = 96.;

// GPUI 0.3.9 replays hit boxes and paint commands, but a new AccessKit
// tree starts every frame. Render the actual children whenever requested.
fn measured_view<V: Render>(
    view: Entity<V>,
    height: Option<gpui_kit::Pixels>,
    window: &Window,
) -> AnyElement {
    if let Some(height) = height
        && !window.is_a11y_active()
    {
        view.cached(gpui_kit::StyleRefinement::default().w_full().h(height))
            .into_any_element()
    } else {
        view.into_any_element()
    }
}

#[derive(PartialEq, Eq, Clone, Copy)]
pub(super) enum Page {
    Looks,
    Start,
    Desktop,
    Options,
    Layout,
    Compare,
}

pub(super) struct State {
    pub(super) focus: FocusHandle,
    pub(super) pane: Page,
    pub(super) trying: bool,
    welcome: bool,
    look: looks::Look,
    index: usize,
    region: usize,
    work: workbench::Workspace,
    pages: layout::Pages,
    _motion_watch: [gpui_kit::Subscription; 3],
    inspector: bool,
    width: u16,
    current: Design,
    sample: preview::Cache,
    pub(super) source: SharedString,
    choices: Option<Vec<(String, String)>>,
    copy_at: usize,
    pending: Option<(SharedString, Design)>,
    restore_media: bool,
    pub(super) images: Option<[Arc<RenderImage>; 2]>,
    comparison: Option<workbench::Comparison>,
    release: Option<submit::Release>,
}

impl State {
    pub(super) fn new(current: &Design, window: &mut Window, cx: &mut Context<Sheet>) -> Self {
        // Choose an initial sample once. Later resizes must not change a
        // viewport the author has chosen. Keep a readable scale at 1440 px.
        let visible = crate::host::style::visible_size(window).width;
        let width = if visible / window.rem_size() < 75. || f32::from(visible) <= 1280. {
            1280
        } else if f32::from(visible) < 1920. {
            1440
        } else {
            1920
        };
        Self {
            focus: cx.focus_handle(),
            pane: Page::Start,
            trying: false,
            welcome: false,
            look: Default::default(),
            index: 0,
            region: 0,
            work: Default::default(),
            pages: Default::default(),
            _motion_watch: crate::host::motion::observe_interruptions(
                window,
                cx,
                Sheet::stop_preview,
            ),
            inspector: false,
            width,
            current: current.clone(),
            sample: Default::default(),
            source: t("ui.exe_picker.badge_current"),
            choices: None,
            copy_at: 0,
            pending: None,
            restore_media: false,
            images: None,
            comparison: None,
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
            Page::Options => {
                let mut v = vec![Remix, Expose(Target::Accent)];
                if scope.desktop() {
                    v.extend([
                        Expose(Target::Density),
                        Expose(Target::Radius),
                        Expose(Target::Lift),
                        Expose(Target::Sidebar),
                        Expose(Target::Typography),
                        Expose(Target::Opacity),
                        Expose(Target::Border),
                    ]);
                }
                v
            }
            _ => vec![],
        }
    }
}

impl Sheet {
    pub(super) fn change_page(&mut self, pane: Page, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.studio else { return };
        s.welcome = false;
        s.trying = false;
        s.work.close_canvas();
        s.look.market = false;
        s.pane = pane;
        if matches!(pane, Page::Looks | Page::Desktop | Page::Options) {
            s.work.original = false;
        }
        s.index = 0;
        s.region = 0;
        s.choices = None;
        s.pending = None;
        release_images(s.images.take(), cx);
        s.comparison = None;
        s.restore_media = false;
        s.focus.focus(w, cx);
        self.sync_layout(cx);
        if pane == Page::Compare {
            self.refresh_comparison(w, cx);
        }
        cx.notify();
    }
    pub(super) fn history(&mut self, forward: bool, w: &mut Window, cx: &mut Context<Self>) {
        if !self.busy
            && self.session.step(forward)
            && let Some(s) = &mut self.studio
        {
            let scope = self.session.current().draft.scope;
            if s.pane == Page::Desktop && !scope.desktop() {
                s.pane = Page::Start;
            }
            if s.pane != Page::Start {
                s.index = s.index.min(s.fields(scope).len().saturating_sub(1));
            }
            s.focus.focus(w, cx);
            if s.pane == Page::Compare {
                self.refresh_comparison(w, cx);
            }
            self.sync_desk();
            self.sync_layout(cx);
            cx.notify();
        }
    }

    pub(super) fn start_pair(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = &mut self.studio {
            s.pane = Page::Compare;
            self.refresh_comparison(w, cx);
        }
    }

    pub(super) fn editor(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(s) = &self.studio else {
            return self.choose(cx);
        };
        if self.comparing.is_some() {
            return v_flex()
                .id("profile-compare")
                .w_full()
                .track_focus(&s.focus)
                .on_key_down(cx.listener(|ed, key: &KeyDownEvent, w, cx| {
                    if !key.keystroke.modifiers.modified()
                        && ed.compare_key(&key.keystroke.key, w, cx)
                    {
                        w.prevent_default();
                        cx.stop_propagation();
                    }
                }))
                .child(self.comparison(s, window, cx))
                .into_any_element();
        }
        // The caption / credit form owns input until it is saved or cancelled.
        // Do not dispatch controller actions to an inspector hidden behind it.
        if self.editing_details() {
            return self.workspace(s, window, cx);
        }
        if s.trying {
            return self.try_view(s, window, cx);
        }
        let scope = self.session.current().draft.scope;
        let mut tabs = Vec::with_capacity(7);
        for (page, id, label, show) in [
            (Page::Looks, "studio-looks", t("addons.look.looks"), true),
            (
                Page::Layout,
                "studio-layout",
                t("library.look.tab.layout"),
                true,
            ),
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
                Page::Options,
                "studio-options",
                t("bigpicture.page.options"),
                true,
            ),
            (
                Page::Compare,
                "studio-compare",
                t("addons.studio.review"),
                true,
            ),
        ] {
            if show {
                tabs.push(row::Command {
                    action: row::Action::Tab(page),
                    id: id.into(),
                    hint: (page == Page::Layout)
                        .then(|| format!("{label} · {}", t("addons.look.pick")).into()),
                    label,
                    selected: !s.welcome && s.pane == page,
                    toggled: Some(!s.welcome && s.pane == page),
                    disabled: self.busy,
                });
            }
        }
        let tabs = row::commands("studio-tabs".into(), None, tabs, window, cx);
        let content = match s.pane {
            Page::Looks if s.welcome => self.welcome_cards(s, window, cx),
            Page::Looks => self.looks(s, window, cx),
            Page::Start => self.projects(s, window, cx),
            Page::Layout => self.workspace(s, window, cx),
            Page::Compare => self.comparison(s, window, cx),
            _ => self.controls(s, window, cx),
        };
        v_flex()
            .gap_2()
            .w_full()
            .min_w_0()
            .id("studio-content")
            .track_focus(&s.focus)
            .capture_action(
                cx.listener(|ed, _: &gpui_kit::component::dialog::Cancel, w, cx| {
                    if cx.stop_active_drag(w) || ed.leave_focus(w, cx) {
                        w.prevent_default();
                        cx.stop_propagation();
                    }
                }),
            )
            .capture_key_down(cx.listener(|ed, key: &KeyDownEvent, w, cx| {
                if key.keystroke.key == "escape"
                    && !key.keystroke.modifiers.modified()
                    && (cx.stop_active_drag(w) || ed.leave_focus(w, cx))
                {
                    w.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|ed, _: &crate::host::gamepad::Back, w, cx| {
                if cx.stop_active_drag(w) || ed.leave_focus(w, cx) {
                    cx.stop_propagation();
                } else {
                    cx.propagate();
                }
            }))
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|ed, _: &crate::host::gamepad::Up, w, cx| ed.pad("up", w, cx)))
            .on_action(
                cx.listener(|ed, _: &crate::host::gamepad::Down, w, cx| ed.pad("down", w, cx)),
            )
            .on_action(
                cx.listener(|ed, _: &crate::host::gamepad::Left, w, cx| ed.pad("left", w, cx)),
            )
            .on_action(
                cx.listener(|ed, _: &crate::host::gamepad::Right, w, cx| ed.pad("right", w, cx)),
            )
            .on_action(
                cx.listener(|ed, _: &crate::host::gamepad::Confirm, w, cx| ed.pad("enter", w, cx)),
            )
            .on_action(
                cx.listener(|ed, _: &crate::host::gamepad::Alt, w, cx| ed.pad("backspace", w, cx)),
            )
            .on_action(
                cx.listener(|ed, _: &crate::host::gamepad::PrevPage, w, cx| ed.tab(false, w, cx)),
            )
            .on_action(
                cx.listener(|ed, _: &crate::host::gamepad::NextPage, w, cx| ed.tab(true, w, cx)),
            )
            .on_action(
                cx.listener(|ed, _: &crate::host::gamepad::PrevTrigger, w, cx| {
                    ed.pad("pageup", w, cx)
                }),
            )
            .on_action(
                cx.listener(|ed, _: &crate::host::gamepad::NextTrigger, w, cx| {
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
            .when(!(s.pane == Page::Layout && s.work.focus_mode()), |v| {
                v.child(tabs)
            })
            .child(content)
            .into_any_element()
    }
}
