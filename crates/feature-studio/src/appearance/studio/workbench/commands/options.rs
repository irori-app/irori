//! Editable defaults and independent resets for the simple inspector.
use super::*;

/// The inherited value comes before the first explicit option and after the last.
pub(super) fn cycle<T: PartialEq + Copy>(current: Option<T>, choices: &[T]) -> Option<T> {
    match current {
        None => choices.first().copied(),
        Some(value) => choices
            .get(choices.iter().position(|v| *v == value)? + 1)
            .copied(),
    }
}

fn origin(active: bool) -> SharedString {
    t(if active {
        "addons.scene.origin.base"
    } else {
        "settings.addons.slots.default_option"
    })
}

impl Inspector<'_> {
    fn option_reset(&self, active: bool, reset: scenes::Options) -> OptionButton {
        if active {
            self.op("↺", Edit::Options(reset))
        } else {
            OptionButton::new("↺", Action::ReadOnly, false)
        }
    }

    fn cover_side(&self) -> Row {
        let o = self.scene.options;
        let mut title = OptionButton::new(label(Kind::Cover), Action::ReadOnly, false);
        title.origin = Some(origin(o.cover_right.is_some()));
        let side = |key, right| {
            let mut b = self.op(
                t(key),
                Edit::Options(scenes::Options {
                    cover_right: Some(right),
                    ..o
                }),
            );
            b.active = o.cover_right == Some(right);
            b
        };
        vec![
            title,
            side("addons.label.left", false),
            side("addons.label.right", true),
            self.option_reset(
                o.cover_right.is_some(),
                scenes::Options {
                    cover_right: None,
                    ..o
                },
            ),
        ]
    }

    fn carousel(&self, rows: &mut Vec<Row>, advanced: bool) {
        use irori_packs::surfaces::Template;
        let o = self.scene.options;
        if self.surface.template() == Some(Template::Home)
            && (self.root.id == self.node.id
                || matches!(
                    self.kind(),
                    Kind::Installed | Kind::Collections | Kind::ContinuePlaying
                ))
        {
            let depth = o.carousel_depth;
            let mut row = vec![OptionButton::new(
                t("addons.scene.depth"),
                Action::ReadOnly,
                false,
            )];
            for (value, key) in [
                (0, "addons.look.flat"),
                (35, "addons.look.soft"),
                (65, "addons.look.deep"),
                (100, "addons.look.max"),
            ] {
                let mut b = self.op(
                    if advanced {
                        format!("{value}%").into()
                    } else {
                        t(key)
                    },
                    Edit::Options(scenes::Options {
                        carousel_depth: Some(value),
                        ..o
                    }),
                );
                b.active = depth == Some(value);
                b.art = Some(gallery::Art::Depth(value));
                row.push(b);
            }
            row.push(self.option_reset(
                depth.is_some(),
                scenes::Options {
                    carousel_depth: None,
                    ..o
                },
            ));
            rows.push(row);
        }
    }
    pub(super) fn exposed(&self, rows: &mut Vec<Row>, advanced: bool) {
        use crate::host::settings::{CoverCaption, Density, ListRowSize};
        use irori_packs::surfaces::Template;
        let o = self.scene.options;
        self.carousel(rows, advanced);
        let can_move_cover = self.resolved.cover_branch().is_some();
        let direct = !advanced && can_move_cover && self.surface.template() == Some(Template::Game);
        if direct {
            rows.push(self.cover_side());
        }
        let mut options = vec![];
        let mut add = |name: SharedString,
                       value: Option<SharedString>,
                       next: scenes::Options,
                       reset: scenes::Options| {
            let enabled = value.is_some();
            let detail = value.unwrap_or_else(|| {
                t(if advanced {
                    "bigpicture.editor.animated_art_off"
                } else {
                    "addons.scene.origin.auto"
                })
            });
            let title = if advanced {
                format!("{} · {name} · {detail}", t("bigpicture.page.options"))
            } else {
                format!("{name} · {detail}")
            };
            let mut b = self.op(title, Edit::Options(next));
            b.active = enabled;
            if advanced {
                options.push(b);
            } else {
                b.origin = Some(origin(enabled));
                let reset = self.option_reset(enabled, reset);
                rows.push(vec![b, reset]);
            }
        };
        // Derive both the edit and its independent reset from the same typed field.
        macro_rules! option {
            ($field:ident, $name:expr, $label:expr, $next:expr) => {
                add(
                    $name,
                    o.$field.map($label),
                    scenes::Options { $field: $next, ..o },
                    scenes::Options { $field: None, ..o },
                )
            };
        }
        let template = self.surface.template();
        if !direct
            && template == Some(Template::Game)
            && (can_move_cover || o.cover_right.is_some())
        {
            let side = |right| {
                t(if right {
                    "addons.label.right"
                } else {
                    "addons.label.left"
                })
            };
            let choices: &[bool] = if can_move_cover { &[false, true] } else { &[] };
            option!(
                cover_right,
                label(Kind::Cover),
                side,
                cycle(o.cover_right, choices)
            );
        }
        if matches!(
            template,
            Some(Template::Home | Template::Game | Template::Library)
        ) {
            let densities = [Density::Comfortable, Density::Compact, Density::Spacious];
            option!(
                density,
                t("addons.studio.density"),
                crate::labels::density,
                cycle(o.density, &densities)
            );
        }
        if template == Some(Template::Library)
            && self.resolved.first_of_kind(Kind::Information).is_some()
        {
            option!(
                details,
                t("settings.detail_rows.group_details"),
                crate::labels::detail_label,
                cycle(o.details, &[true, false])
            );
        }
        if self.surface.id == "desktop.library" {
            if self.resolved.first_of_kind(Kind::Filters).is_some() {
                option!(
                    filter_label,
                    t("library.toolbar.filters"),
                    crate::labels::filter_label,
                    cycle(o.filter_label, &[true, false])
                );
            }
            let captions = [
                CoverCaption::Full,
                CoverCaption::Title,
                CoverCaption::Hover,
                CoverCaption::None,
            ];
            option!(
                caption,
                t("addons.scene.block.library.edit.slot.cover"),
                crate::labels::caption_label,
                cycle(o.caption, &captions)
            );
            let sizes = [
                ListRowSize::Medium,
                ListRowSize::Compact,
                ListRowSize::Large,
            ];
            option!(
                row_size,
                t("library.look.row_size"),
                crate::labels::row_label,
                cycle(o.row_size, &sizes)
            );
        }
        let intensity = match o.intensity {
            None => Some(100),
            Some(v) if v > 25 => Some(v - 25),
            Some(_) => None,
        };
        option!(
            intensity,
            t("addons.scene.block.library.look.bg_strength"),
            |n| format!("{n}%").into(),
            intensity
        );
        if advanced {
            // Keep all actions reachable on narrow displays and by controller.
            let rest = (options.len() > 3).then(|| options.split_off(3));
            rows.push(options);
            rows.extend(rest);
        }
    }
}
