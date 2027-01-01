//! Desktop property sections. Collapse is presentation state only: keep row
//! indices, the prepared scene, author history and drag targets untouched.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Section {
    Options,
    Size,
    Position,
    Layout,
    Grid,
    Finish,
    Visibility,
    Conditions,
    Layer,
}

impl Section {
    pub(super) fn property(field: &str) -> Self {
        match field {
            "width_percent" | "min_width" | "max_width" | "height" | "aspect" => Self::Size,
            "x_percent" | "y_percent" | "pivot_x" | "pivot_y" | "shift_x" | "shift_y"
            | "offset_x" | "offset_y" => Self::Position,
            "span" | "grid_row" | "grid_column" | "row_span" | "cell_min" | "columns" => Self::Grid,
            _ => Self::Layout,
        }
    }

    pub(super) fn row(self, mut row: Row) -> Row {
        self.mark(std::slice::from_mut(&mut row));
        row
    }

    pub(super) fn mark(self, rows: &mut [Row]) {
        for row in rows {
            if let Some(first) = row.first_mut() {
                first.section = Some(self);
            }
        }
    }

    fn title(self) -> SharedString {
        t(match self {
            Self::Position => "bigpicture.perf.position",
            Self::Size => "settings.storage.sort_size",
            Self::Layout => "settings.hud.tab.layout",
            Self::Grid => "addons.scene.grid",
            Self::Finish => "addons.studio.finish",
            Self::Visibility => "addons.scene.origin.visibility",
            Self::Conditions => "addons.scene.gate",
            Self::Layer => "addons.scene.layer",
            Self::Options => "bigpicture.page.options",
        })
    }

    pub(super) fn icon(self) -> I {
        use gpui_kit::assets::IconName;
        match self {
            Self::Position => IconName::Grid2x2,
            Self::Size => IconName::Scaling,
            Self::Layout => IconName::LayoutDashboard,
            Self::Grid => IconName::LayoutGrid,
            Self::Finish => IconName::Layers,
            Self::Visibility => IconName::Eye,
            Self::Conditions => IconName::ListFilter,
            Self::Layer => IconName::Layers,
            Self::Options => IconName::Settings2,
        }
    }

    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Position => "studio-group-position",
            Self::Size => "studio-group-size",
            Self::Layout => "studio-group-layout",
            Self::Grid => "studio-group-grid",
            Self::Finish => "studio-group-finish",
            Self::Visibility => "studio-group-visibility",
            Self::Conditions => "studio-group-conditions",
            Self::Layer => "studio-group-layer",
            Self::Options => "studio-group-options",
        }
    }

    fn bit(self) -> u16 {
        1 << (self as u8)
    }
}

pub(super) fn condition_label(name: SharedString, state: Option<bool>) -> SharedString {
    let value = t(match state {
        None => "library.sort.score_provider.any",
        Some(true) => "bigpicture.toggle.on",
        Some(false) => "bigpicture.toggle.off",
    });
    format!("{name} · {value}").into()
}

fn fold_button(expand: bool) -> OptionButton {
    let key = if expand {
        "addons.label.expand_all"
    } else {
        "addons.label.collapse_all"
    };
    OptionButton::new(t(key), Action::FoldAll(expand), false)
}

impl Workspace {
    pub(super) fn inspector_active(&self) -> bool {
        self.advanced
            && self.pane == Pane::Design
            && self
                .surface
                .is_some_and(|s| scenes::target(s.id) == PackTarget::Desktop)
    }

    pub(super) fn organize_fields(&mut self, start: usize) {
        // Group only after building the controls. Gathering the rows in a
        // stable order preserves the +/- actions and their disabled endpoints.
        let mut fields = self.rows.split_off(start);
        fields.retain(|row| !row.is_empty());
        let key = |row: &Row| {
            row.first()
                .and_then(|b| b.section)
                .unwrap_or(Section::Layout)
        };
        fields.sort_by_key(|r| (key(r), visual::priority(r[0].visual)));
        if !fields.is_empty()
            && let Some(bar) = self.rows.last_mut()
            && matches!(bar.first().map(|b| &b.action), Some(Action::Portable))
        {
            bar.push(fold_button(
                fields.iter().all(|r| self.folded & key(r).bit() != 0),
            ));
        }
        let mut previous = None;
        for mut row in fields {
            let section = key(&row);
            if previous != Some(section) {
                self.rows.push(vec![OptionButton::new(
                    section.title(),
                    Action::Fold(section),
                    self.folded & section.bit() == 0,
                )]);
                previous = Some(section);
            }
            if section == Section::Conditions {
                // A vertical list has one navigation stop per rule.
                self.rows
                    .extend(row.into_iter().map(|b| section.row(vec![b])));
            } else {
                section.mark(std::slice::from_mut(&mut row));
                self.rows.push(row);
            }
        }
    }

    pub(super) fn toggle_sections(&mut self, action: Action) {
        if !self.inspector_active() {
            return;
        }
        let mut all_closed = true;
        for b in self.rows.iter_mut().filter_map(|row| row.first_mut()) {
            let Action::Fold(section) = b.action else {
                continue;
            };
            match action {
                Action::Fold(s) if s == section => self.folded ^= section.bit(),
                Action::FoldAll(true) => self.folded &= !section.bit(),
                Action::FoldAll(false) => self.folded |= section.bit(),
                _ => (),
            }
            b.active = self.folded & section.bit() == 0;
            all_closed &= !b.active;
        }
        if let Some(b) = self
            .rows
            .iter_mut()
            .filter_map(|r| r.last_mut())
            .find(|b| matches!(b.action, Action::FoldAll(_)))
        {
            *b = fold_button(all_closed);
        }
        if matches!(action, Action::FoldAll(_)) {
            self.inspector_scroll.set_offset(Default::default());
        }
        self.reveal_command.set(true);
    }

    pub(super) fn hidden_field(&self, index: usize) -> bool {
        self.folded != 0
            && self.inspector_active()
            && self
                .rows
                .get(index)
                .and_then(|r| r.first())
                .and_then(|b| b.section)
                .is_some_and(|s| self.folded & s.bit() != 0)
    }

    pub(super) fn next_field(&self, index: usize, backwards: bool) -> usize {
        let count = self.rows.len();
        let mut i = index;
        for _ in 0..count {
            i = if backwards {
                i.checked_sub(1).unwrap_or(count - 1)
            } else {
                (i + 1) % count
            };
            if !self.hidden_field(i) {
                break;
            }
        }
        i
    }

    pub(super) fn visible_field(&self, position: (usize, usize)) -> (usize, usize) {
        if self.hidden_field(position.0) {
            (self.next_field(position.0, true), 0)
        } else {
            position
        }
    }
}

use gpui_kit::{
    Div, WeakEntity,
    component::{Icon, Sizable as _, StyledExt as _},
};

pub(super) fn number(options: &[OptionButton]) -> Option<(&str, &str)> {
    let [less, value, more] = options else {
        return None;
    };
    if less.label.as_ref() != "−" || more.label.as_ref() != "+" || value.origin.is_none() {
        return None;
    }
    value.label.split_once(" · ")
}

/// Render fields with the same commands and hit targets as the other panels.
pub(super) fn line(
    row: usize,
    options: &[OptionButton],
    cursor: Option<usize>,
    busy: bool,
    view: &WeakEntity<Sheet>,
    ws: &Workspace,
    cx: &App,
) -> Option<Div> {
    let first = options.first()?;
    if first.navigation.is_some() {
        return None;
    }
    if let Some(tile) = visual::tiles(row, options, cursor, busy, view, ws.demo_index(), cx) {
        return Some(tile);
    }
    let theme = cx.theme();
    let accent = theme.primary;
    let surface = theme.secondary;
    let muted = theme.muted_foreground;
    let control = |cell: Div, col, b: &OptionButton| {
        let cell = cell
            .min_w_0()
            .h(rems(1.9))
            .text_sm()
            .rounded_md()
            .border_1()
            .border_color(if cursor == Some(col) {
                theme.ring
            } else {
                gpui_kit::transparent_black()
            });
        chrome::bind(cell, (row, col), b, busy, view, cx)
    };
    let mut line = h_flex().min_w_0().w_full();
    if let Action::Fold(section) = first.action {
        let title = h_flex()
            .w_full()
            .gap_2()
            .px_1()
            .font_semibold()
            .child(Icon::new(section.icon()).small().text_color(accent))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(first.label.clone()),
            )
            .child(
                Icon::new(if first.active {
                    I::ChevronDown
                } else {
                    I::ChevronRight
                })
                .small()
                .text_color(muted),
            );
        return Some(
            line.debug_selector(move || section.id().into())
                .rounded_md()
                .bg(if first.active {
                    accent.opacity(0.09)
                } else {
                    surface.opacity(0.65)
                })
                .child(control(title, 0, first)),
        );
    }
    if let Some((label, value)) = number(options) {
        let live = if matches!(first.visual, Some(visual::Field::Width(_))) {
            ws.projected_width().map(|v| format!("{v}%"))
        } else {
            None
        };
        line = numeric_label(line, row, first, label, busy, view, cx);
        for (i, b) in options.iter().enumerate() {
            let cell = h_flex().justify_center().bg(surface);
            let cell = if i == 1 {
                cell.w(rems(4.9))
                    .gap_1()
                    .when(b.active, |e| e.bg(accent.opacity(0.12)))
                    .child(
                        div().min_w_0().truncate().child(
                            live.as_deref()
                                .unwrap_or_else(|| value.trim_end_matches(" ↺"))
                                .to_owned(),
                        ),
                    )
                    .when(b.active, |e| {
                        e.child(Icon::new(I::RotateCcw).xsmall().text_color(accent))
                    })
            } else {
                cell.w(rems(1.7))
                    .when(b.read_only() || b.error.is_some(), |d| d.opacity(0.46))
                    .child(Icon::new(if i == 0 { I::Minus } else { I::Plus }).small())
            };
            line = line.child(control(cell, i, b));
        }
        return Some(line);
    }
    if first.section == Some(Section::Visibility)
        && let [toggle, reset] = options
        && let Some(origin) = &toggle.origin
    {
        let item = h_flex()
            .flex_1()
            .px_2()
            .gap_2()
            .bg(surface)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(toggle.label.clone()),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(muted)
                    .child(origin.clone()),
            );
        let reset_icon = h_flex()
            .w(rems(1.9))
            .justify_center()
            .bg(surface)
            .when(reset.read_only(), |el| el.opacity(0.38))
            .child(Icon::new(I::RotateCcw).small());
        return Some(
            line.gap_1()
                .child(control(item, 0, toggle))
                .child(control(reset_icon, 1, reset)),
        );
    }
    if first.section == Some(Section::Conditions) {
        let (name, value) = first.label.split_once(" · ")?;
        let cell = h_flex()
            .w_full()
            .gap_2()
            .px_2()
            .bg(surface)
            .child(div().min_w_0().flex_1().truncate().child(name.to_owned()))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(if first.active { accent } else { muted })
                    .child(value.to_owned()),
            )
            .child(Icon::new(I::ChevronRight).xsmall().text_color(muted));
        return Some(line.child(control(cell, 0, first)));
    }
    let variants = matches!(first.action, Action::Portable);
    if variants {
        line = line
            .flex_wrap()
            .gap_1()
            .rounded_md()
            .bg(surface.opacity(0.65));
        for (i, b) in options.iter().enumerate() {
            let cell = h_flex()
                .justify_center()
                .when(b.active, |el| el.bg(accent.opacity(0.16)).font_semibold())
                .when(!b.active, |el| el.text_color(muted));
            let cell = if let Action::FoldAll(expand) = b.action {
                cell.w(rems(1.8)).child(
                    Icon::new(if expand {
                        I::ChevronsDown
                    } else {
                        I::ChevronsUp
                    })
                    .small(),
                )
            } else if matches!(b.action, Action::Options) {
                cell.w(rems(1.8)).child(Icon::new(I::Ellipsis).small())
            } else {
                cell.flex_1()
                    .flex_basis(rems(3.55))
                    .px_1()
                    .child(div().min_w_0().truncate().child(b.label.clone()))
            };
            line = line.child(control(cell, i, b));
        }
        return Some(line);
    }
    None
}

fn numeric_label(
    line: Div,
    row: usize,
    first: &OptionButton,
    label: &str,
    busy: bool,
    view: &WeakEntity<Sheet>,
    cx: &App,
) -> Div {
    let caption = div()
        .flex_1()
        .min_w_0()
        .pl_1()
        .text_sm()
        .line_height(rems(1.1))
        .line_clamp(2)
        .child(label.to_owned());
    let mut line = line.gap_1();
    if let Some(n) = first.number.as_ref() {
        let option = OptionButton::new(n.label.clone(), Action::Number(n.clone()), false);
        line = line.child(chrome::bind(
            h_flex()
                .flex_1()
                .min_w_0()
                .rounded_md()
                .gap_1()
                .child(caption)
                .child(
                    Icon::new(I::Keyboard)
                        .xsmall()
                        .text_color(cx.theme().muted_foreground),
                ),
            (row, 1),
            &option,
            busy,
            view,
            cx,
        ));
    } else {
        line = line.child(caption);
    }

    line
}
