//! Keep one measured GPUI view for each visible command row. Text fields,
//! scrolling and the project itself stay outside these short-lived views.
use super::*;
use gpui_kit::{
    Bounds, Element, GlobalElementId, InspectorElementId, LayoutId, Pixels, Size, WeakEntity,
};
use gpui_kit::{
    StatefulInteractiveElement as _,
    component::{Icon, Sizable as _, StyledExt as _},
};
use std::cell::Cell;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    Project(projects::Pick),
    Tab(Page),
}

#[derive(Clone, PartialEq)]
pub(super) struct Command {
    pub action: Action,
    pub id: SharedString,
    pub label: SharedString,
    pub hint: Option<SharedString>,
    pub selected: bool,
    pub toggled: Option<bool>,
    pub disabled: bool,
}

#[derive(Clone, PartialEq)]
enum Items {
    Commands(Option<SharedString>, Vec<Command>),
    Menu(workbench::Menu),
}

#[derive(Clone, PartialEq)]
struct Content {
    owner: WeakEntity<Sheet>,
    items: Items,
    visible: Size<Pixels>,
    rem: Pixels,
    scale: f32,
    font: SharedString,
}

struct Row {
    content: Content,
    height: Rc<Cell<Option<Pixels>>>,
    _theme: gpui_kit::Subscription,
}

pub(super) fn commands(
    id: ElementId,
    caption: Option<SharedString>,
    commands: Vec<Command>,
    w: &mut Window,
    cx: &mut Context<Sheet>,
) -> AnyElement {
    render(id, Items::Commands(caption, commands), w, cx)
}

pub(super) fn menu(items: workbench::Menu, w: &mut Window, cx: &mut Context<Sheet>) -> AnyElement {
    render("studio-menu".into(), Items::Menu(items), w, cx)
}

fn render(id: ElementId, items: Items, w: &mut Window, cx: &mut Context<Sheet>) -> AnyElement {
    let content = Content {
        owner: cx.weak_entity(),
        items,
        visible: crate::host::style::visible_size(w),
        rem: w.rem_size(),
        scale: w.scale_factor(),
        font: w.text_style().font_family.clone(),
    };

    let row = w.use_keyed_state(id, cx, |_, cx| Row {
        content: content.clone(),
        height: Default::default(),
        _theme: cx.observe_global::<gpui_kit::component::Theme>(|row: &mut Row, cx| {
            row.height.set(None);
            cx.notify();
        }),
    });
    if row.read(cx).content != content {
        row.update(cx, |row, _| {
            row.content = content;
            row.height.set(None);
        });
    }
    let height = row.read(cx).height.get();
    if height.is_none() && !w.is_a11y_active() {
        FirstLayout(row).into_any_element()
    } else {
        measured_view(row, height, w)
    }
}

impl Row {
    fn controls(&self, cx: &App) -> impl IntoElement + use<> {
        let (caption, commands) = match &self.content.items {
            Items::Menu(item) => return item.draw(&self.content.owner, cx),
            Items::Commands(caption, commands) => (caption, commands),
        };
        let mut line = h_flex().flex_wrap().gap_1().w_full();
        if let Some(caption) = caption {
            line = line.child(muted(cx, caption.clone()));
        }
        for item in commands {
            if let Action::Project(projects::Pick::New(i)) = item.action
                && let Some((_, p)) = projects::STARTERS.get(i)
            {
                use crate::host::style::KeyboardFocusable as _;
                let id = item.id.clone();
                let view = self.content.owner.clone();
                let node = workbench::looks::tile(
                    item.label.clone(),
                    workbench::looks::sketch(*p, cx).into_any_element(),
                    false,
                    item.selected,
                    cx,
                )
                .min_w(rems(6.))
                .id(ElementId::Name(id.clone()))
                .role(gpui_kit::Role::Button)
                .accessibility_id(id.clone())
                .aria_label(item.label.clone())
                .debug_selector(move || id.to_string())
                .when(!item.disabled, |v| {
                    v.keyboard_focusable(cx)
                        .cursor_pointer()
                        .on_click(move |_, w, cx| {
                            if let Some(sheet) = view.upgrade() {
                                sheet.update(cx, |ed, cx| {
                                    ed.pick_project(projects::Pick::New(i), w, cx)
                                });
                            }
                        })
                });
                line = line.child(node);
                continue;
            }
            let variant = if let Action::Tab(page) = item.action {
                use crate::host::style::KeyboardFocusable as _;
                let view = self.content.owner.clone();
                let id = item.id.clone();
                let colors = cx.theme();
                let hover = if item.selected {
                    colors.primary.opacity(0.18)
                } else {
                    colors.secondary
                };
                let selected = colors.primary.opacity(0.18);
                let icon = match page {
                    Page::Looks => I::Palette,
                    Page::Layout => gpui_kit::assets::IconName::Pencil,
                    Page::Start => I::FolderOpen,
                    Page::Desktop => I::Monitor,
                    Page::Options => I::SlidersHorizontal,
                    Page::Compare => gpui_kit::assets::IconName::ArrowLeftRight,
                };
                let tab = h_flex()
                    .id(ElementId::Name(id.clone()))
                    .role(gpui_kit::Role::Button)
                    .aria_label(item.label.clone())
                    .aria_selected(item.selected)
                    .accessibility_id(id.clone())
                    .debug_selector(move || id.to_string())
                    .gap_2()
                    .px_3()
                    .h(rems(2.08))
                    .text_sm()
                    .rounded_lg()
                    .text_color(if item.selected {
                        colors.foreground
                    } else {
                        colors.muted_foreground
                    })
                    .when(item.selected, |d| d.bg(selected).font_semibold())
                    .when(self.content.visible.width / self.content.rem >= 60., |d| {
                        d.child(
                            Icon::new(icon)
                                .small()
                                .when(item.selected, |i| i.text_color(colors.primary)),
                        )
                    })
                    .child(div().min_w_0().truncate().child(item.label.clone()))
                    .when_some(item.hint.clone(), |el, h| {
                        el.tooltip(move |w, cx| crate::host::tooltip::plain(h.clone(), w, cx))
                    })
                    .when(!item.disabled, |el| {
                        el.keyboard_focusable(cx)
                            .cursor_pointer()
                            .hover(move |d| d.bg(hover))
                            .on_click(move |_, w, cx| {
                                if let Some(sheet) = view.upgrade() {
                                    sheet.update(cx, |ed, cx| ed.change_page(page, w, cx));
                                }
                            })
                    });
                line = line.child(tab);
                continue;
            } else if item.selected {
                CapsuleBtnVariant::Primary
            } else {
                CapsuleBtnVariant::Outline
            };
            let mut button = CapsuleBtn::new(ElementId::Name(item.id.clone()), variant);
            if matches!(item.action, Action::Project(_)) {
                button = button.md();
            }
            button.label = Some(item.label.clone());
            button.a11y_label = item.hint.clone();
            button.tooltip = item.hint.clone();
            button.toggled = item.toggled;
            let view = self.content.owner.clone();
            let action = item.action;
            line = line.child(button.debug(item.id.clone()).off(item.disabled).on_press(
                move |_, w, cx| {
                    if let Some(sheet) = view.upgrade() {
                        sheet.update(cx, |ed, cx| match action {
                            Action::Project(pick) => ed.pick_project(pick, w, cx),
                            Action::Tab(page) => ed.change_page(page, w, cx),
                        });
                    }
                },
            ));
        }
        line
    }
}
#[cfg(test)]
thread_local! {
    pub(super) static RENDERS: Cell<usize> = const { Cell::new(0) };
}

impl Render for Row {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        RENDERS.set(RENDERS.get() + 1);
        let line = self.controls(cx);
        let measured = self.height.clone();
        v_flex()
            .w_full()
            .min_w_0()
            .on_children_prepainted(move |bounds, _, _| {
                measured.set(bounds.first().map(|b| b.size.height))
            })
            .child(line)
    }
}

// A cached view lays out from its own origin. Measure the first frame in
// the parent for wrapping, then paint from that same local origin so text
// cannot move by a device pixel when the next frame reuses its layout.
struct FirstLayout(Entity<Row>);

impl IntoElement for FirstLayout {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for FirstLayout {
    type RequestLayoutState = ();
    type PrepaintState = AnyElement;
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut measure = self.0.read(cx).controls(cx).into_any_element();
        (measure.request_layout(w, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let mut live = self.0.clone().into_any_element();
        live.prepaint_as_root(bounds.origin, bounds.size.into(), w, cx);
        live
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        live: &mut AnyElement,
        w: &mut Window,
        cx: &mut App,
    ) {
        live.paint(w, cx);
    }
}
