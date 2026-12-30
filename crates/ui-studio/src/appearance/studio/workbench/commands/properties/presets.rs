//! Visual shortcuts target the same sparse layer as the precise controls.
use super::*;

impl Inspector<'_> {
    pub(super) fn formats(&self, rows: &mut Vec<Row>, kind: Kind) {
        if scenes::target(self.surface.id) != PackTarget::Desktop
            || !matches!(
                kind,
                Kind::Cover | Kind::Hero | Kind::Banner | Kind::Artwork
            )
            || self.displayed.height.is_some()
        {
            return;
        }
        let mut row = vec![];
        for (ratio, key) in [
            (2. / 3., "bigpicture.cover_shape.portrait"),
            (1., "bigpicture.cover_shape.square"),
            (16. / 9., "bigpicture.cover_shape.landscape"),
        ] {
            let mut b = self.set(
                t(key),
                Style {
                    aspect: Some(ratio),
                    ..self.style
                },
            );
            b.active = self.displayed.aspect == Some(ratio);
            b.hint = Some(
                format!(
                    "{} · {} · {}",
                    t("settings.hex.aspect.toggle"),
                    b.label,
                    aspect_label(ratio)
                )
                .into(),
            );
            row.push(b);
        }
        row[0].visual = Some(visual::Field::Format(kind != Kind::Cover));
        rows.push(Section::Size.row(row));
    }

    pub(super) fn anchors(&self, rows: &mut Vec<Row>) {
        if scenes::target(self.surface.id) != PackTarget::Desktop {
            return;
        }
        let display = self.displayed;
        for y in [0, 50, 100] {
            let mut row = vec![];
            for x in [0, 50, 100] {
                let mut style = self.style;
                style.x_percent = Some(x);
                style.y_percent = Some(y);
                // Preserve ordinary implicit pivots. Re-anchor an explicit pivot
                // and clear only offsets that would displace the snapped item.
                style.pivot_x = display.pivot_x.map(|_| x);
                style.pivot_y = display.pivot_y.map(|_| y);
                style.shift_x = display.shift_x.map(|_| 0);
                style.shift_y = display.shift_y.map(|_| 0);
                style.offset_x = display.offset_x.map(|_| 0.);
                style.offset_y = display.offset_y.map(|_| 0.);
                let active = display.position_percent(false) == x
                    && display.position_percent(true) == y
                    && display.pivot_x.unwrap_or(x) == x
                    && display.pivot_y.unwrap_or(y) == y
                    && display.shift_x.unwrap_or_default() == 0
                    && display.shift_y.unwrap_or_default() == 0
                    && display.offset_x.unwrap_or_default() == 0.
                    && display.offset_y.unwrap_or_default() == 0.;
                let label = format!(
                    "{} {x}% · {} {y}%",
                    t("addons.scene.x"),
                    t("addons.scene.y")
                );
                // The fixed grid only writes bounded coordinates. The normal
                // change path validates the result on activation.
                let edit = variants::change(self.variant, style, self.shared);
                row.push(OptionButton::new(label, Action::Change(edit), active));
            }
            row[0].visual = Some(visual::Field::Anchor(y));
            rows.push(Section::Position.row(row));
        }
    }
    pub(super) fn alignment(&self, groups: bool) -> Row {
        use scenes::Anchor::*;
        let s = self.style;
        let mut row: Row = [
            ("addons.studio.start", Start),
            ("addons.studio.center", Center),
            ("addons.studio.end", End),
            ("addons.scene.stretch", Stretch),
        ]
        .into_iter()
        .filter(|(_, a)| !groups || matches!(a, Start | End))
        .map(|(key, a)| {
            let mut b = self.set(
                t(key),
                Style {
                    align: (s.align != Some(a)).then_some(a),
                    ..s
                },
            );
            b.active = self.displayed.align == Some(a);
            b
        })
        .collect();
        row[0].visual = Some(visual::Field::Align);
        row
    }
}
