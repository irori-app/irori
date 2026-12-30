//! Desktop-only affordances over the existing sparse style edits.
use super::*;
use gpui_kit::{
    Div, ObjectFit, StatefulInteractiveElement as _, StyledImage as _, WeakEntity,
    component::{Icon, Sizable as _},
    img,
};
use irori_ui::style::KeyboardFocusable as _;

mod track;
pub(super) use track::width_slider;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Field {
    Width(u8),
    Space(bool, u8),
    Format(bool),
    Ratio,
    Coordinate,
    Anchor(u8),
    Align,
}

impl Field {
    pub(super) fn number(name: &str, value: f32) -> Option<Self> {
        match name {
            "inset" | "gap" => Some(Self::Space(name == "inset", (value * 4.).round() as u8)),
            "width_percent" => Some(Self::Width(value as u8)),
            "aspect" => Some(Self::Ratio),
            "x_percent" | "y_percent" => Some(Self::Coordinate),
            _ => None,
        }
    }
}

// Keep a stable row order within the remaining precise controls.
pub(super) fn priority(field: Option<Field>) -> u8 {
    match field {
        Some(Field::Width(_) | Field::Anchor(_) | Field::Align) => 0,
        Some(Field::Ratio | Field::Coordinate) => 1,
        Some(Field::Format(_)) => 2,
        Some(Field::Space(..)) | None => 3,
    }
}

impl Workspace {
    pub(super) fn demo_game(&self) -> bool {
        self.surface.is_some_and(|s| s.id == "desktop.game")
            && self.local.game(0).is_none()
            && self.sample != Sample::Long
            && self.facts().media
    }
    pub(super) fn demo_index(&self) -> usize {
        if self.art_index != 0 && self.demo_game() {
            self.art_index
        } else {
            0
        }
    }

    pub(super) fn artwork_picker(&self, busy: bool, cx: &Context<Sheet>) -> Div {
        let mut bar = h_flex().gap_1().items_center();
        let active = self.demo_index();
        bar = bar.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(preview::sample(active).title),
        );
        for (i, id) in ["studio-art-dawn", "studio-art-tide", "studio-art-summit"]
            .into_iter()
            .enumerate()
        {
            let owner = cx.weak_entity();
            let art = preview::sample(i);
            let selected = i == active;
            let title: SharedString = art.title.into();
            let accent = cx.theme().primary;
            let hint: SharedString = format!("{} · {}", t("addons.studio.inspector"), title).into();
            let tile = h_flex()
                .id(id)
                .debug_selector(move || id.into())
                .role(gpui_kit::Role::Button)
                .accessibility_id(id)
                .aria_label(hint.clone())
                .aria_selected(selected)
                .h(rems(1.9))
                .min_w_0()
                .px_1()
                .gap_1()
                .rounded_md()
                .border_1()
                .border_color(if selected { accent } else { cx.theme().border })
                .when(selected, |d| d.bg(accent.opacity(0.1)))
                .child(
                    img(art::source(art.image(true)))
                        .object_fit(ObjectFit::Cover)
                        .w(rems(2.4))
                        .h(rems(1.33))
                        .rounded_sm(),
                )
                .tooltip(move |w, cx| irori_ui::tooltip::plain(hint.clone(), w, cx))
                .when(!busy, |tile| {
                    tile.keyboard_focusable(cx)
                        .cursor_pointer()
                        .hover(move |d| d.border_color(accent).bg(accent.opacity(0.12)))
                        .on_click(move |_, w, cx| {
                            let Some(owner) = owner.upgrade() else {
                                return;
                            };
                            owner.update(cx, |editor, cx| {
                                if !editor.busy
                                    && let Some(s) = &mut editor.studio
                                    && s.work.canvas_ready()
                                    && s.work.demo_game()
                                {
                                    s.work.art_index = i;
                                    s.focus.focus(w, cx);
                                    cx.notify();
                                }
                            });
                        })
                });
            bar = bar.child(tile);
        }
        bar
    }
}

fn format(index: usize, column: usize, wide: bool, b: &OptionButton, cx: &App) -> Div {
    let (width, height, id) = match column {
        0 => (1.68, 2.52, "studio-aspect-portrait"),
        1 => (2.18, 2.18, "studio-aspect-square"),
        _ => (3.42, 1.92, "studio-aspect-landscape"),
    };
    let ratio = div()
        .debug_selector(move || id.into())
        .w(rems(width))
        .h(rems(height))
        .rounded_sm()
        .overflow_hidden()
        .child(
            img(art::source(preview::sample(index).image(wide)))
                .object_fit(ObjectFit::Cover)
                .size_full(),
        );
    let art = h_flex().justify_center().h(rems(2.6)).w_full().child(ratio);
    v_flex()
        .relative()
        .flex_1()
        .min_w_0()
        .h(rems(4.5))
        .gap_1()
        .items_center()
        .justify_center()
        .child(art)
        .child(
            div()
                .max_w_full()
                .truncate()
                .text_xs()
                .child(b.label.clone()),
        )
        .when(b.active, |el| {
            el.child(
                h_flex()
                    .absolute()
                    .top_0()
                    .right_0()
                    .size(rems(0.95))
                    .rounded_full()
                    .justify_center()
                    .bg(cx.theme().primary)
                    .text_color(cx.theme().primary_foreground)
                    .child(Icon::new(I::Check).xsmall()),
            )
        })
}

fn alignment(col: usize, b: &OptionButton, cx: &App) -> Div {
    let ink = if b.active {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let group = v_flex()
        .w(rems(1.16))
        .gap(gpui_kit::px(2.))
        .map(|el| match col {
            0 => el.items_start(),
            2 => el.items_end(),
            _ => el.items_center(),
        })
        .children(
            [1., if col == 3 { 1. } else { 0.58 }, 1.]
                .into_iter()
                .map(|f| {
                    div()
                        .h(gpui_kit::px(2.))
                        .w(gpui_kit::relative(f))
                        .rounded_full()
                        .bg(ink)
                }),
        );
    v_flex()
        .flex_1()
        .min_w_0()
        .h(rems(2.85))
        .gap_1()
        .justify_center()
        .items_center()
        .child(group)
        .child(
            div()
                .max_w_full()
                .truncate()
                .text_xs()
                .child(b.label.clone()),
        )
}

pub(super) fn tiles(
    row: usize,
    options: &[OptionButton],
    cursor: Option<usize>,
    busy: bool,
    view: &WeakEntity<Sheet>,
    index: usize,
    cx: &App,
) -> Option<Div> {
    let first = options.first()?.visual?;
    let theme = cx.theme();
    let mut line = h_flex().w_full().gap_1().min_w_0();
    for (i, b) in options.iter().enumerate() {
        let cell = match first {
            Field::Format(wide) => format(index, i, wide, b, cx),
            Field::Align if options.len() == 4 => alignment(i, b, cx),
            Field::Anchor(y) => {
                let target = if b.active {
                    div()
                        .w(rems(0.93))
                        .h(rems(1.12))
                        .rounded_sm()
                        .bg(theme.primary)
                } else {
                    div()
                        .size(rems(0.37))
                        .rounded_full()
                        .bg(theme.muted_foreground)
                };
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .justify_center()
                    .h(rems(1.8))
                    .child(target.debug_selector(move || format!("studio-anchor-{}-{y}", i * 50)))
            }
            _ => return None,
        };
        let cell = cell
            .rounded_md()
            .border_1()
            .border_color(if cursor == Some(i) {
                theme.ring
            } else if b.active {
                theme.primary
            } else {
                theme.border
            })
            .bg(if b.active {
                theme.primary.opacity(0.14)
            } else {
                theme.secondary
            })
            .when(b.read_only() || b.error.is_some(), |e| e.opacity(0.5));
        line = line.child(chrome::bind(cell, (row, i), b, busy, view, cx));
    }
    Some(line)
}

// Three previews reuse the normal sparse edit. Limits and inherited resets stay
// with the precise controls, including on named variants.
pub(super) fn space_choices(
    ws: &Workspace,
    inset: bool,
    current: u8,
    busy: bool,
    cx: &Context<Sheet>,
) -> Div {
    let color = cx.theme().primary;
    let soft = cx.theme().muted_foreground.opacity(0.48);
    let mut line = h_flex().gap_1().w_full();
    for units in [0u8, 4, 8] {
        let distance = f32::from(units) / 4.;
        let tag = format!("studio-space-{inset}-{units}");
        let pad = rems(distance * 0.28);
        let active = current == units;
        let owner = cx.weak_entity();
        let revision = ws.revision;
        let hint = format!(
            "{} · {distance} rem",
            t(if inset {
                "addons.scene.inset"
            } else {
                "settings.hud.layout.spacing_label"
            })
        );
        let sample = h_flex()
            .w_full()
            .h(rems(1.95))
            .rounded_sm()
            .bg(color.opacity(0.18))
            .when_else(inset, |d| d.p(pad), |d| d.gap(pad))
            .children((0..if inset { 1 } else { 3 }).map(|_| {
                div()
                    .flex_1()
                    .h_full()
                    .rounded_sm()
                    .bg(if active { color } else { soft })
            }));
        line = line.child(
            v_flex()
                .items_center()
                .flex_1()
                .min_w_0()
                .gap_1()
                .p_1()
                .rounded_md()
                .bg(if active {
                    color.opacity(0.11)
                } else {
                    cx.theme().secondary.opacity(0.52)
                })
                .child(sample)
                .child(div().text_xs().child(format!("{distance} rem")))
                .id(ElementId::Name(tag.clone().into()))
                .role(gpui_kit::Role::Button)
                .debug_selector(move || tag.clone())
                .aria_selected(active)
                .aria_label(hint.clone())
                .tooltip(move |w, cx| irori_ui::tooltip::plain(hint.clone(), w, cx))
                .when(!busy && !ws.locked(&ws.selected), |d| {
                    d.keyboard_focusable(cx)
                        .cursor_pointer()
                        .hover(move |d| d.bg(color.opacity(0.18)))
                        .on_click(move |_, w, cx| {
                            if let Some(owner) = owner.upgrade() {
                                owner.update(cx, |ed, cx| {
                                    let Some(s) = &ed.studio else { return };
                                    let ws = &s.work;
                                    if !ws.inspector_active()
                                        || ws.revision != revision
                                        || ws.shared
                                    {
                                        return;
                                    }
                                    let Some(node) = ws
                                        .surface
                                        .and_then(|surface| {
                                            ed.session.current().scenes.get(surface.id)
                                        })
                                        .and_then(|scene| scene.composition.as_ref())
                                        .and_then(|doc| doc.root.find(&ws.selected))
                                    else {
                                        return;
                                    };
                                    let v = ws.variant.as_deref();
                                    let mut target = node.variant_style(v);
                                    if inset {
                                        target.inset = Some(distance)
                                    } else {
                                        target.gap = Some(distance)
                                    }
                                    ed.invoke(
                                        Action::Change(variants::change(v, target, false)),
                                        w,
                                        cx,
                                    );
                                })
                            }
                        })
                }),
        );
    }
    line
}
