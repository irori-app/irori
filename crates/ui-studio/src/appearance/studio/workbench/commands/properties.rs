//! Build each inspector row from the editable layer and its inherited values.
use super::*;

pub(super) use ratio::limit_button;
mod presets;
mod ratio;
use ratio::aspect_label;

macro_rules! prop {
    ($inspector:expr,$rows:expr,$key:expr,$name:ident,$default:expr,$delta:expr,$lo:expr,$hi:expr,$unit:expr) => {{
        let current = $inspector.displayed.$name.unwrap_or($default);
        let change = |d: f32| {
            let n = (current as f32 + d).clamp($lo, $hi);
            $inspector.set(
                if d < 0. { "−" } else { "+" },
                Style {
                    $name: Some(n as _),
                    ..$inspector.style
                },
            )
        };
        let automatic = $inspector.displayed.$name.is_none()
            && matches!(
                stringify!($name),
                "width_percent"
                    | "min_width"
                    | "max_width"
                    | "height"
                    | "aspect"
                    | "stack_below_rem"
                    | "grid_row"
                    | "grid_column"
                    | "cell_min"
            );
        let value = if automatic {
            t("addons.scene.origin.auto").to_string()
        } else if stringify!($name) == "aspect" {
            aspect_label(current as f32)
        } else {
            format!("{}{}", current, $unit)
        };
        let mut reset = $inspector.value(
            format!("{} · {value}", t($key)),
            Style {
                $name: None,
                ..$inspector.style
            },
            |style| style.$name.is_some(),
        );
        if matches!(stringify!($name), "x_percent" | "y_percent")
            && $inspector.displayed.$name.is_none()
        {
            reset.origin = Some($inspector.origin(|style| style.align.is_some()));
        }
        // Keep indices stable when an increment reaches a boundary.
        // Repeating Confirm must never move focus onto Reset.
        let mut line = Section::property(stringify!($name)).row(vec![
            if current as f32 > $lo {
                change(-$delta)
            } else {
                limit_button(false, $lo, $unit)
            },
            reset,
            if (current as f32) < $hi {
                change($delta)
            } else {
                limit_button(true, $hi, $unit)
            },
        ]);
        line[0].number = Some(Rc::new(details::Number {
            field: stringify!($name),
            label: format!("{} · {}–{}{}", t($key), $lo, $hi, $unit).into(),
            current: current as f32,
            bounds: ($lo, $hi),
            template: variants::change($inspector.variant, $inspector.style, $inspector.shared),
            write: |style, n| {
                style.$name = Some(n as _);
                style.$name.is_some_and(|value| value as f32 == n)
            },
        }));
        line[0].visual = visual::Field::number(stringify!($name), current as f32);
        $rows.push(line);
    }};
}

mod finish;
impl Inspector<'_> {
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
            (
                "bigpicture.overlay.drawer.side_left",
                "bigpicture.overlay.drawer.side_right",
            )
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
                prop!(
                    self,
                    rows,
                    "addons.studio.stack",
                    stack_below_rem,
                    scenes::Dashboard::MIN_SPLIT,
                    2.,
                    f32::from(scenes::Dashboard::MIN_SPLIT),
                    240.,
                    " rem"
                );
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
                prop!(
                    self,
                    rows,
                    "settings.pair.width",
                    width_percent,
                    100u8,
                    5.,
                    5.,
                    100.,
                    "%"
                );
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
                    format!("{} · {gap} rem", t("settings.hud.layout.spacing_label")),
                    Action::ReadOnly,
                    false,
                );
                value.origin = Some(t("addons.studio.density"));
                rows.push(vec![value]);
            } else if !game && !grid {
                rows.push(Section::Size.row(self.size_tiers(false)));
            } else {
                prop!(
                    self,
                    rows,
                    "settings.hud.layout.spacing_label",
                    gap,
                    if grid { 1.25f32 } else { 0.75f32 },
                    0.25,
                    if grid { 0.25 } else { 0. },
                    4.,
                    " rem"
                );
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
                    "bigpicture.overlay.drawer.side_right"
                } else {
                    "bigpicture.overlay.drawer.side_left"
                });
                let mut value = OptionButton::new(
                    format!("{} · {side}", t("addons.scene.order")),
                    Action::ReadOnly,
                    false,
                );
                value.origin = Some(label(Kind::Cover));
                rows.push(vec![value]);
            } else if sortable {
                prop!(
                    self,
                    rows,
                    "addons.scene.order",
                    order,
                    0i8,
                    1.,
                    -128.,
                    127.,
                    ""
                );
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
                prop!(
                    self,
                    rows,
                    "addons.scene.inset",
                    inset,
                    0f32,
                    0.25,
                    0.,
                    4.,
                    " rem"
                );
            }
            if template == Template::Home && matches!(kind, Kind::Row | Kind::Grid) {
                prop!(
                    self,
                    rows,
                    "addons.studio.stack",
                    stack_below_rem,
                    75u16,
                    1.,
                    20.,
                    240.,
                    " rem"
                );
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
        prop!(
            self,
            rows,
            "addons.scene.inset",
            inset,
            0f32,
            0.25,
            0.,
            4.,
            " rem"
        );
        if width == WidthControl::Relative {
            prop!(
                self,
                rows,
                "addons.scene.minimum",
                min_width,
                1f32,
                1.,
                1.,
                160.,
                " rem"
            );
            prop!(
                self,
                rows,
                "addons.scene.maximum",
                max_width,
                24f32,
                1.,
                1.,
                160.,
                " rem"
            );
        }
        if self.displayed.aspect.is_none() || s.height.is_some() {
            prop!(
                self,
                rows,
                "addons.studio.height",
                height,
                8f32,
                1.,
                1.,
                120.,
                " rem"
            );
        }
        if self.displayed.height.is_none() || s.aspect.is_some() {
            self.formats(rows, kind);
            prop!(
                self,
                rows,
                if kind == Kind::Cover && scenes::target(self.surface.id) == PackTarget::Desktop {
                    "library.look.shape"
                } else {
                    "settings.hex.aspect.toggle"
                },
                aspect,
                1f32,
                0.25,
                0.25,
                5.,
                ""
            );
        }
        if !self.board() && parent.is_some_and(|n| n.kind == Kind::Grid) {
            prop!(self, rows, "addons.scene.span", span, 1u8, 1., 1., 6., "");
            prop!(
                self,
                rows,
                "addons.scene.grid_row",
                grid_row,
                1u8,
                1.,
                1.,
                64.,
                ""
            );
            prop!(
                self,
                rows,
                "addons.scene.grid_column",
                grid_column,
                1u8,
                1.,
                1.,
                6.,
                ""
            );
            prop!(
                self,
                rows,
                "addons.scene.row_span",
                row_span,
                1u8,
                1.,
                1.,
                6.,
                ""
            );
        }
        if kind == Kind::Grid {
            if !self.board() {
                prop!(
                    self,
                    rows,
                    "addons.scene.cell_min",
                    cell_min,
                    12f32,
                    1.,
                    4.,
                    80.,
                    " rem"
                );
            }
            prop!(
                self,
                rows,
                "addons.studio.side",
                columns,
                2u8,
                1.,
                1.,
                6.,
                ""
            );
        }
        if matches!(kind, Kind::Row | Kind::Grid) {
            prop!(
                self,
                rows,
                "addons.studio.stack",
                stack_below_rem,
                75u16,
                1.,
                20.,
                240.,
                " rem"
            );
        }
        if parent.is_some_and(|n| n.kind == Kind::Stack) {
            self.anchors(rows);
            self.pins(rows, kind);
            prop!(
                self,
                rows,
                "addons.scene.x",
                x_percent,
                self.displayed.position_percent(false),
                5.,
                0.,
                100.,
                "%"
            );
            prop!(
                self,
                rows,
                "addons.scene.y",
                y_percent,
                self.displayed.position_percent(true),
                5.,
                0.,
                100.,
                "%"
            );
        }
        rows.push(self.alignment(false));
        rows.push(self.conditions());
    }

    fn pins(&self, rows: &mut Vec<Row>, kind: Kind) {
        let x = self.displayed.position_percent(false);
        let y = self.displayed.position_percent(true);
        prop!(
            self,
            rows,
            "addons.scene.pivot_x",
            pivot_x,
            x,
            5.,
            0.,
            100.,
            "%"
        );
        prop!(
            self,
            rows,
            "addons.scene.pivot_y",
            pivot_y,
            y,
            5.,
            0.,
            100.,
            "%"
        );
        prop!(
            self,
            rows,
            "addons.scene.dx",
            offset_x,
            0f32,
            0.0625,
            -32.,
            32.,
            " rem"
        );
        prop!(
            self,
            rows,
            "addons.scene.dy",
            offset_y,
            0f32,
            0.0625,
            -32.,
            32.,
            " rem"
        );
        prop!(
            self,
            rows,
            "addons.scene.dx",
            shift_x,
            0i8,
            1.,
            -100.,
            100.,
            "%"
        );
        prop!(
            self,
            rows,
            "addons.scene.dy",
            shift_y,
            0i8,
            1.,
            -100.,
            100.,
            "%"
        );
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
    }

    fn badge_choices(&self) -> Row {
        use scenes::Badge::*;
        let mut row = vec![self.value(
            t("settings.addons.action.reset").to_string(),
            Style {
                badge: None,
                ..self.style
            },
            |style| style.badge.is_some(),
        )];
        for (badge, name) in [
            (Caption, t("addons.scene.layer")),
            (Star, label(Kind::Badges)),
            (Title, label(Kind::Title)),
            (Installation, t("bigpicture.shelf.installed")),
            (Achievements, label(Kind::Achievements)),
        ] {
            let mut choice = self.set(
                name,
                Style {
                    badge: Some(badge),
                    ..self.style
                },
            );
            choice.active = self.displayed.badge.unwrap_or_default() == badge;
            row.push(choice);
        }
        row
    }
}
