//! Editable defaults and independent resets for the simple inspector.
use super::*;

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
            side("bigpicture.overlay.drawer.side_left", false),
            side("bigpicture.overlay.drawer.side_right", true),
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
        use irori_core::settings::{CoverCaption, Density, ListRowSize};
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
        if !direct
            && self.surface.template() == Some(Template::Game)
            && (can_move_cover || o.cover_right.is_some())
        {
            let side = match o.cover_right {
                _ if !can_move_cover => None,
                None => Some(false),
                Some(false) => Some(true),
                Some(true) => None,
            };
            add(
                label(Kind::Cover),
                o.cover_right.map(|right| {
                    t(if right {
                        "bigpicture.overlay.drawer.side_right"
                    } else {
                        "bigpicture.overlay.drawer.side_left"
                    })
                }),
                scenes::Options {
                    cover_right: side,
                    ..o
                },
                scenes::Options {
                    cover_right: None,
                    ..o
                },
            );
        }
        if matches!(
            self.surface.template(),
            Some(Template::Home | Template::Game | Template::Library)
        ) {
            let density = match o.density {
                None => Some(Density::Comfortable),
                Some(Density::Comfortable) => Some(Density::Compact),
                Some(Density::Compact) => Some(Density::Spacious),
                Some(Density::Spacious) => None,
            };
            add(
                t("addons.studio.density"),
                o.density.map(crate::labels::density),
                scenes::Options { density, ..o },
                scenes::Options { density: None, ..o },
            );
        }
        if self.surface.template() == Some(Template::Library)
            && self.resolved.first_of_kind(Kind::Information).is_some()
        {
            let details = match o.details {
                None => Some(true),
                Some(true) => Some(false),
                Some(false) => None,
            };
            add(
                t("settings.detail_rows.group_details"),
                o.details.map(crate::labels::detail_label),
                scenes::Options { details, ..o },
                scenes::Options { details: None, ..o },
            );
        }
        if self.surface.id == "desktop.library" {
            if self.resolved.first_of_kind(Kind::Filters).is_some() {
                let filter_label = match o.filter_label {
                    None => Some(true),
                    Some(true) => Some(false),
                    Some(false) => None,
                };
                add(
                    t("library.toolbar.filters"),
                    o.filter_label.map(crate::labels::filter_label),
                    scenes::Options { filter_label, ..o },
                    scenes::Options {
                        filter_label: None,
                        ..o
                    },
                );
            }
            let caption = match o.caption {
                None => Some(CoverCaption::Full),
                Some(CoverCaption::Full) => Some(CoverCaption::Title),
                Some(CoverCaption::Title) => Some(CoverCaption::Hover),
                Some(CoverCaption::Hover) => Some(CoverCaption::None),

                Some(CoverCaption::None) => None,
            };
            add(
                t("addons.scene.block.library.edit.slot.cover"),
                o.caption.map(crate::labels::caption_label),
                scenes::Options { caption, ..o },
                scenes::Options { caption: None, ..o },
            );
            let row_size = match o.row_size {
                None => Some(ListRowSize::Medium),
                Some(ListRowSize::Medium) => Some(ListRowSize::Compact),
                Some(ListRowSize::Compact) => Some(ListRowSize::Large),

                Some(ListRowSize::Large) => None,
            };
            add(
                t("library.look.row_size"),
                o.row_size.map(crate::labels::row_label),
                scenes::Options { row_size, ..o },
                scenes::Options {
                    row_size: None,
                    ..o
                },
            );
        }
        let intensity = match o.intensity {
            None => Some(100),
            Some(v) if v > 25 => Some(v - 25),
            Some(_) => None,
        };
        add(
            t("addons.scene.block.library.look.bg_strength"),
            o.intensity.map(|n| format!("{n}%").into()),
            scenes::Options { intensity, ..o },
            scenes::Options {
                intensity: None,
                ..o
            },
        );
        if advanced {
            // Keep all actions reachable on narrow displays and by controller.
            if options.len() > 3 {
                let rest = options.split_off(3);
                rows.push(options);
                rows.push(rest);
            } else {
                rows.push(options);
            }
        }
    }
}
