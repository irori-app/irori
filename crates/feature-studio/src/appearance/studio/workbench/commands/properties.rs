//! Build each inspector row from the editable layer and its inherited values.
use super::*;

pub(super) use ratio::limit_button;
mod presets;
mod ratio;
use ratio::aspect_label;

/// Only binding a typed Style field needs a macro. The stepper, origin,
/// reset and exact-number controls all share one implementation.
struct Property {
    field: &'static str,
    label: SharedString,
    current: f32,
    bounds: (f32, f32),
    step: f32,
    unit: &'static str,
    present: fn(Style) -> bool,
    clear: fn(Style) -> Style,
    write: fn(&mut Style, f32) -> bool,
}
macro_rules! prop {
    ($i:expr, $rows:expr, $name:ident => $label:expr, $default:expr, $step:expr, $lo:expr, $hi:expr, $unit:expr) => {
        $rows.push($i.number(Property {
            field: stringify!($name),
            label: $label,
            current: f32::from($i.displayed.$name.unwrap_or($default)),
            bounds: ($lo, $hi),
            step: $step,
            unit: $unit,
            present: |style| style.$name.is_some(),
            clear: |style| Style {
                $name: None,
                ..style
            },
            write: |style, n| {
                style.$name = Some(n as _);
                style.$name.is_some_and(|value| f32::from(value) == n)
            },
        }))
    };
}

mod finish;
impl Inspector<'_> {
    fn number(&self, prop: Property) -> Row {
        let Property {
            field,
            label,
            current,
            bounds: (lo, hi),
            step,
            unit,
            present,
            clear,
            write,
        } = prop;
        let auto = !present(self.displayed);
        let value = match field {
            "width_percent" | "min_width" | "max_width" | "height" | "aspect"
            | "stack_below_rem" | "grid_row" | "grid_column" | "cell_min"
                if auto =>
            {
                t("addons.scene.origin.auto").to_string()
            }
            "aspect" => aspect_label(current),
            _ => format!("{current}{unit}"),
        };
        let mut reset = self.value(format!("{label} · {value}"), clear(self.style), present);
        if matches!(field, "x_percent" | "y_percent") && auto {
            reset.origin = Some(self.origin(|style| style.align.is_some()));
        }
        // Preserve each slot at the limits so repeating Confirm cannot hit Reset.
        let adjust = |upper: bool| {
            if (upper && current >= hi) || (!upper && current <= lo) {
                return limit_button(upper, if upper { hi } else { lo }, unit);
            }
            let mut next = self.style;
            let n = if upper {
                current + step
            } else {
                current - step
            };
            write(&mut next, n.clamp(lo, hi));
            self.set(if upper { "+" } else { "−" }, next)
        };
        let mut lower = adjust(false);
        lower.number = Some(Rc::new(details::Number {
            field,
            label: format!("{label} · {lo}–{hi}{unit}").into(),
            current,
            bounds: (lo, hi),
            template: variants::change(self.variant, self.style, self.shared),
            write,
        }));
        lower.visual = visual::Field::number(field, current);
        Section::property(field).row(vec![lower, reset, adjust(true)])
    }
    fn origin(&self, present: impl Fn(Style) -> bool) -> SharedString {
        if !present(self.displayed) {
            return t("settings.addons.slots.default_option");
        }
        let block = if self.shared {
            self.node
                .component
                .as_ref()
                .and_then(|id| self.scene.composition.as_ref()?.components.get(id))
                .map(|c| &c.root)
        } else {
            self.resolved.find(&self.node.id)
        }
        .unwrap_or(self.node);
        let rule = self
            .variant
            .filter(|v| present(block.variant_style(Some(v))));
        if self.node.component.is_none() {
            return rule
                .map(variants::label)
                .unwrap_or_else(|| t("addons.scene.origin.base"));
        }
        let source = t(if self.shared || !present(self.node.variant_style(rule)) {
            "addons.scene.origin.component"
        } else {
            "addons.scene.origin.instance"
        });
        if let Some(name) = rule {
            format!("{source} · {}", variants::label(name)).into()
        } else {
            source
        }
    }

    pub(super) fn value(
        &self,
        label: String,
        cleared: Style,
        present: impl Fn(Style) -> bool,
    ) -> OptionButton {
        let active = present(self.style);
        let mut button = if active {
            self.set(format!("{label} ↺"), cleared)
        } else {
            // A read-only value never needs another trial expansion of the scene.
            OptionButton::new(label, Action::ReadOnly, false)
        };
        button.origin = Some(self.origin(present));
        button.active = active;
        button
    }

    fn rail_width(&self, rail: scenes::Rail, available: f32) -> Row {
        let s = self.style;
        let width = rail.width(self.displayed, available);
        let step = 0.5;
        let limit = rail.width(rail.edit(s, Some(rail.max)), available);
        let edit = |label, delta| self.set(label, rail.edit(s, Some(width + delta)));
        vec![
            if width > rail.min {
                edit("−", -step)
            } else {
                limit_button(false, rail.min, " rem")
            },
            self.value(
                format!("{} · {width} rem", t("settings.pair.width")),
                rail.edit(s, None),
                |style| rail.edit(style, None) != style,
            ),
            if width < limit {
                edit("+", step)
            } else {
                limit_button(true, limit, " rem")
            },
        ]
    }

    fn structural_order(&self, parent: Option<&Node>, advanced: bool) -> Row {
        let Some((parent, at)) = parent.and_then(|p| {
            p.children
                .iter()
                .position(|n| n.id == self.node.id)
                .map(|i| (p, i))
        }) else {
            return vec![];
        };
        // Keep the same two positions at both ends of the group. A held
        // direction must never become the opposite move or the block reset.
        let (before, after) = if advanced {
            ("addons.scene.move.before", "addons.scene.move.after")
        } else if parent.kind == Kind::Row {
            ("addons.label.left", "addons.label.right")
        } else {
            ("settings.media.move_up", "settings.media.move_down")
        };
        let peer = |n: &&Node| {
            if self.board() && regions::metadata(n.kind) {
                return false;
            }
            self.surface.template().is_some_and(|t| {
                self.resolved
                    .shares_order(t, self.scene.options, &self.node.id, &n.id)
            })
        };
        let previous = parent.children[..at].iter().rev().find(peer);
        let next = parent.children[at + 1..].iter().find(peer);
        if previous.is_none() && next.is_none() {
            return vec![];
        }
        vec![
            previous.map_or_else(
                || OptionButton::unavailable(t(before), "addons.scene.move.first"),
                |prev| self.op(t(before), Edit::Before(prev.id.clone())),
            ),
            next.map_or_else(
                || OptionButton::unavailable(t(after), "addons.scene.move.last"),
                |next| self.op(t(after), Edit::After(next.id.clone())),
            ),
        ]
    }

    fn conditions(&self) -> Row {
        let desktop = scenes::target(self.surface.id) == PackTarget::Desktop;
        Section::Conditions.row(condition_fields(self.node.when, desktop, |text, c| {
            self.op(text, Edit::ShowWhen(c))
        }))
    }

    fn visibility(&self) -> Row {
        let s = self.style;
        let mut toggle = self.set(
            t(if self.displayed.hidden == Some(true) {
                "settings.option.tray_icon.show"
            } else {
                "settings.art.media_hide"
            }),
            Style {
                hidden: Some(self.displayed.hidden != Some(true)),
                ..s
            },
        );
        toggle.origin = Some(self.origin(|v| v.hidden.is_some()));
        let mut line = vec![toggle];
        if s.hidden.is_some() {
            line.push(self.set(
                format!("{} ↺", t("addons.scene.origin.visibility")),
                Style { hidden: None, ..s },
            ));
        } else {
            // Preserve the slot after resetting. A repeated Confirm should
            // never turn into a visibility toggle or a reset of every field.
            line.push(OptionButton::unavailable(
                "↺",
                "addons.scene.move.unchanged",
            ));
        }
        line
    }

    fn direction(
        &self,
        rows: &mut Vec<Row>,
        kind: Kind,
        advanced: bool,
        template: irori_packs::surfaces::Template,
    ) {
        use irori_packs::surfaces::Template;
        if (template.allows_reorder() || self.board())
            && matches!(kind, Kind::Column | Kind::Row)
            && self.variant.is_none()
            && !self.shared
            && (advanced || template == Template::Dashboard)
        {
            rows.push(
                [Kind::Column, Kind::Row]
                    .into_iter()
                    .map(|direction| {
                        let icon = if direction == Kind::Row {
                            "▯▯"
                        } else {
                            "☰"
                        };
                        let mut button = self.op(
                            format!("{icon} {}", label(direction)),
                            Edit::Direction(direction),
                        );
                        button.active = kind == direction;
                        button
                    })
                    .collect(),
            );
            if template == Template::Dashboard && kind == Kind::Row {
                let split = scenes::Dashboard::MIN_SPLIT;
                prop!(self, rows, stack_below_rem => t("addons.studio.stack"), split, 2., f32::from(split), 240., " rem");
            }
        }
    }
    pub(super) fn properties(
        &self,
        starters: &super::Starters,
        rows: &mut Vec<Row>,
        advanced: bool,
        facts: Facts,
    ) {
        let kind = self.kind();
        if self.surface.id == "desktop.navigation" && kind == Kind::Links {
            self.navigation_rows(rows);
        }
        if advanced {
            self.finishes(rows, kind);
            self.templates(starters, rows, kind);
        }
        if kind == Kind::Layer
            && self.surface.template() == Some(irori_packs::surfaces::Template::Game)
            && self.displayed.art.unwrap_or_default() == scenes::Art::None
        {
            rows.push(self.badge_choices());
        }
        let parent = self.root.parent_of(&self.node.id);
        let reorder = self.board() && !regions::metadata(kind)
            || self.surface.template().is_some_and(|t| t.allows_reorder());
        let mut moves = if reorder {
            self.structural_order(parent, advanced)
        } else {
            vec![]
        };
        let sortable = !moves.is_empty();
        if advanced {
            let reset = t("bigpicture.perf.reset");
            moves.push(if self.style == Style::default() {
                OptionButton::unavailable(reset, "addons.scene.move.unchanged")
            } else {
                self.set(reset, Style::default())
            });
        }
        if !moves.is_empty() {
            rows.push(Section::Layer.row(moves));
        }
        use irori_packs::surfaces::Template;
        let Some(template) = self.surface.template() else {
            return;
        };
        if template.fixed_visibility(kind) {
            return;
        }
        if template != Template::Dashboard {
            rows.push(Section::Visibility.row(self.visibility()));
        }
        self.direction(rows, kind, advanced, template);
        let game = template == Template::Game || self.board() && !regions::metadata(kind);
        let grid = template == Template::Library
            && scenes::target(self.surface.id) == PackTarget::Bigpicture;
        let width = if self.board() && !regions::metadata(kind) && parent.is_some() {
            WidthControl::Relative
        } else {
            template.width_control(kind)
        };
        match width {
            WidthControl::Fixed => {}
            WidthControl::Rail(rail) => {
                rows.push(Section::Size.row(self.rail_width(rail, facts.usable_rem)))
            }
            WidthControl::Relative => {
                prop!(self, rows, width_percent => t("settings.pair.width"), 100u8, 5., 5., 100., "%");
            }
        }
        let fixed = template.fixed_spacing();
        let at_root = self.node.id == self.root.id;
        if kind.container()
            && kind != Kind::Stack
            && (game || at_root && template != Template::Launch)
        {
            // A disappearing row moved the controller to the spacing reset
            // when the user cycled density back to the authored value.
            if let Some(spec) = fixed {
                rows.push(self.fixed_spacing(spec, facts, false));
            } else if at_root && let Some(gap) = self.scene.options.density_gap() {
                let mut value = OptionButton::new(
                    format!("{} · {gap} rem", t("addons.label.spacing")),
                    Action::ReadOnly,
                    false,
                );
                value.origin = Some(t("addons.studio.density"));
                rows.push(vec![value]);
            } else if !game && !grid {
                rows.push(Section::Size.row(self.size_tiers(false)));
            } else {
                let (gap, minimum) = if grid { (1.25, 0.25) } else { (0.75, 0.) };
                prop!(self, rows, gap => t("addons.label.spacing"), gap, 0.25, minimum, 4., " rem");
            }
        }
        let detail = rows.len();
        if reorder && parent.is_some_and(|p| p.children.len() > 1) {
            // Cover side can pin an entire column, not just the cover.
            if let Some(right) = self.scene.options.cover_right
                && self
                    .resolved
                    .cover_branch()
                    .is_some_and(|n| n.id == self.node.id)
            {
                let side = t(if right {
                    "addons.label.right"
                } else {
                    "addons.label.left"
                });
                let mut value = OptionButton::new(
                    format!("{} · {side}", t("addons.scene.order")),
                    Action::ReadOnly,
                    false,
                );
                value.origin = Some(label(Kind::Cover));
                rows.push(vec![value]);
            } else if sortable {
                prop!(self, rows, order => t("addons.scene.order"), 0i8, 1., -128., 127., "");
            }
        }
        if !advanced {
            for b in rows.iter_mut().skip(detail).flatten() {
                b.detail = true;
            }
        }
        if template == Template::Home && kind == Kind::Hero {
            rows.push(Section::Size.row(self.size_tiers(true)));
        }
        if advanced {
            if let Some(spec) = fixed
                && spec.block == kind
            {
                rows.push(self.fixed_spacing(spec, facts, true));
            }
            if grid && kind == Kind::Cards {
                prop!(self, rows, inset => t("addons.scene.inset"), 0f32, 0.25, 0., 4., " rem");
            }
            if template == Template::Home && matches!(kind, Kind::Row | Kind::Grid) {
                prop!(self, rows, stack_below_rem => t("addons.studio.stack"), 75u16, 1., 20., 240., " rem");
            }
            self.advanced_properties(rows, kind, parent, width, !game);
        }
    }

    fn advanced_properties(
        &self,
        rows: &mut Vec<Row>,
        kind: Kind,
        parent: Option<&Node>,
        width: WidthControl,
        fixed_surface: bool,
    ) {
        let s = self.style;
        // Only the game page renders free geometry. Native lists, cards and
        // overlays keep their own metrics and interaction footprints.
        if fixed_surface {
            if kind == Kind::Groups {
                rows.push(self.alignment(true));
            }
            rows.push(self.conditions());
            return;
        }
        prop!(self, rows, inset => t("addons.scene.inset"), 0f32, 0.25, 0., 4., " rem");
        if width == WidthControl::Relative {
            prop!(self, rows, min_width => t("addons.scene.minimum"), 1f32, 1., 1., 160., " rem");
            prop!(self, rows, max_width => t("addons.scene.maximum"), 24f32, 1., 1., 160., " rem");
        }
        if self.displayed.aspect.is_none() || s.height.is_some() {
            prop!(self, rows, height => t("addons.studio.height"), 8f32, 1., 1., 120., " rem");
        }
        if self.displayed.height.is_none() || s.aspect.is_some() {
            self.formats(rows, kind);
            let aspect_title =
                if kind == Kind::Cover && scenes::target(self.surface.id) == PackTarget::Desktop {
                    t("library.look.shape")
                } else {
                    t("addons.label.aspect_ratio")
                };
            prop!(self, rows, aspect => aspect_title, 1f32, 0.25, 0.25, 5., "");
        }
        if !self.board() && parent.is_some_and(|n| n.kind == Kind::Grid) {
            prop!(self, rows, span => t("addons.scene.span"), 1u8, 1., 1., 6., "");
            prop!(self, rows, grid_row => t("addons.scene.grid_row"), 1u8, 1., 1., 64., "");
            prop!(self, rows, grid_column => t("addons.scene.grid_column"), 1u8, 1., 1., 6., "");
            prop!(self, rows, row_span => t("addons.scene.row_span"), 1u8, 1., 1., 6., "");
        }
        if kind == Kind::Grid {
            if !self.board() {
                prop!(self, rows, cell_min => t("addons.scene.cell_min"), 12f32, 1., 4., 80., " rem");
            }
            prop!(self, rows, columns => t("addons.studio.side"), 2u8, 1., 1., 6., "");
        }
        if matches!(kind, Kind::Row | Kind::Grid) {
            prop!(self, rows, stack_below_rem => t("addons.studio.stack"), 75u16, 1., 20., 240., " rem");
        }
        if parent.is_some_and(|n| n.kind == Kind::Stack) {
            self.anchors(rows);
            self.pins(rows, kind);
        }
        rows.push(self.alignment(false));
        rows.push(self.conditions());
    }

    fn pins(&self, rows: &mut Vec<Row>, kind: Kind) {
        let x = self.displayed.position_percent(false);
        let y = self.displayed.position_percent(true);
        prop!(self, rows, pivot_x => t("addons.scene.pivot_x"), x, 5., 0., 100., "%");
        prop!(self, rows, pivot_y => t("addons.scene.pivot_y"), y, 5., 0., 100., "%");
        prop!(self, rows, offset_x => t("addons.scene.dx"), 0f32, 0.0625, -32., 32., " rem");
        prop!(self, rows, offset_y => t("addons.scene.dy"), 0f32, 0.0625, -32., 32., " rem");
        prop!(self, rows, shift_x => t("addons.scene.dx"), 0i8, 1., -100., 100., "%");
        prop!(self, rows, shift_y => t("addons.scene.dy"), 0i8, 1., -100., 100., "%");
        if kind == Kind::Layer {
            let on = self.displayed.pin_banner.unwrap_or(false);
            rows.push(vec![
                self.set(
                    format!(
                        "{} ↔ {}",
                        label(kind),
                        label(if on { Kind::Banner } else { Kind::Stack })
                    ),
                    Style {
                        pin_banner: Some(!on),
                        ..self.style
                    },
                ),
                self.set(
                    t("settings.addons.action.reset"),
                    Style {
                        pin_banner: None,
                        ..self.style
                    },
                ),
            ]);
        }
        prop!(self, rows, x_percent => t("addons.scene.x"), x, 5., 0., 100., "%");
        prop!(self, rows, y_percent => t("addons.scene.y"), y, 5., 0., 100., "%");
    }

    fn badge_choices(&self) -> Row {
        use scenes::Badge::*;
        self.style_choices(
            t("settings.addons.action.reset"),
            |s| s.badge,
            |s, badge| Style { badge, ..s },
            [
                (Caption, t("addons.scene.layer")),
                (Star, label(Kind::Badges)),
                (Title, label(Kind::Title)),
                (Installation, t("bigpicture.shelf.installed")),
                (Achievements, label(Kind::Achievements)),
            ],
        )
    }

    fn style_choices<T: Copy + Default + PartialEq, L: Into<SharedString>>(
        &self,
        title: SharedString,
        read: fn(Style) -> Option<T>,
        write: fn(Style, Option<T>) -> Style,
        choices: impl IntoIterator<Item = (T, L)>,
    ) -> Row {
        let reset = self.value(title.to_string(), write(self.style, None), |s| {
            read(s).is_some()
        });
        let current = read(self.displayed).unwrap_or_default();
        let mut row = vec![reset];
        for (value, label) in choices {
            let mut button = self.set(label, write(self.style, Some(value)));
            button.active = current == value;
            row.push(button);
        }
        row
    }
}
