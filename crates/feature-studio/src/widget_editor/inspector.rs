use super::*;
impl Editor {
    pub(super) fn inspector(&self, cx: &Context<Self>) -> Div {
        let side = v_flex().min_w_0().gap_2().px_1();
        let Some(tile) = self.panel.tiles.get(self.selection) else {
            return side.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(t("addons.widgets.hint")),
            );
        };
        let i = self.selection;
        let mut move_row = row();
        if i > 0 {
            move_row = move_row.child(button("widget-left", "←", false, Edit::Move(i - 1), cx));
        }
        if i + 1 < self.panel.tiles.len() {
            move_row = move_row.child(button("widget-right", "→", false, Edit::Move(i + 1), cx));
        }
        move_row = move_row
            .child(button(
                "widget-duplicate",
                t("addons.scene.duplicate"),
                false,
                Edit::Clone,
                cx,
            ))
            .child(button(
                "widget-remove",
                t("library.categories.delete"),
                false,
                Edit::Remove,
                cx,
            ));
        let mut sizes = row().child(label(t("settings.pair.width")));
        for n in 1..=3 {
            sizes = sizes.child(button(
                format!("widget-span-{n}"),
                n.to_string(),
                tile.span == n,
                Edit::Span(n),
                cx,
            ));
        }
        let mut colors = row();
        for (f, k) in [
            (Finish::Plain, "library.look.reset"),
            (Finish::Accent, "addons.widgets.accent"),
            (Finish::Outline, "settings.addons.layout.border"),
        ] {
            colors = colors.child(button(
                format!("widget-style-{f:?}"),
                t(k),
                tile.finish == f,
                Edit::Finish(f),
                cx,
            ));
        }
        let mut parts = row();
        for (j, p) in tile.parts.iter().enumerate() {
            parts = parts.child(button(
                format!("widget-layer-{j}"),
                format!("{} · {}", j + 1, p.source.name()),
                self.layer == j,
                Edit::Select(i, j),
                cx,
            ));
        }
        if tile.parts.len() < PARTS {
            parts = parts.child(button(
                "widget-append",
                format!("+ {}", t("addons.studio.widget")),
                self.append,
                Edit::Append,
                cx,
            ));
        }
        if tile.parts.len() > 1 {
            parts = parts.child(button(
                "widget-remove-layer",
                "−",
                false,
                Edit::RemovePart,
                cx,
            ));
        }
        let Some(active_part) = tile.parts.get(self.layer) else {
            return side;
        };
        let side = side
            .child(label(caption(active_part)))
            .when(
                matches!(
                    active_part.source,
                    Source::Resume
                        | Source::Pin
                        | Source::Random
                        | Source::Shelf
                        | Source::Picture
                        | Source::Selection
                        | Source::Rediscover
                        | Source::Slideshow
                        | Source::Extension
                ),
                |d| d.child(self.image_sources(Some(tile), cx)),
            )
            .child(move_row)
            .child(self.interactions(tile, cx))
            .child(self.special(tile, cx))
            .child(sizes)
            .child(colors)
            .child(parts)
            .child(label(t("library.edit.field.title")))
            .child(Input::new(&self.name));
        self.part_controls(side, &tile.parts[self.layer], cx)
    }
    fn part_controls(&self, mut side: Div, p: &Part, cx: &Context<Self>) -> Div {
        if matches!(
            p.source,
            Source::Random
                | Source::Count
                | Source::Shelf
                | Source::Playtime
                | Source::Resume
                | Source::Achievements
                | Source::Slideshow
                | Source::Latest
                | Source::Rediscover
        ) {
            let mut filters = row();
            for (f, key) in [
                (Filter::All, "library.heading.all"),
                (Filter::Installed, "library.chips.installed"),
                (Filter::Favourites, "library.chips.favourites"),
                (Filter::Unplayed, "library.group.playtime.never"),
                (Filter::Recent, "addons.label.recently_played"),
                (Filter::MostPlayed, "library.sort.dir.most_first"),
                (Filter::Category, "library.smart.quick.category"),
                (Filter::Store, "library.filters.section.store"),
            ] {
                if (p.source == Source::Rediscover
                    && !matches!(f, Filter::All | Filter::Installed | Filter::Favourites))
                    || (f == Filter::MostPlayed && p.source != Source::Shelf)
                    || (f == Filter::Unplayed && p.source == Source::Resume)
                {
                    continue;
                }
                filters = filters.child(button(
                    format!("widget-filter-{f:?}"),
                    t(key),
                    p.filter == f,
                    Edit::Filter(f),
                    cx,
                ));
            }
            side = side.child(filters);
        }
        let key = match p.source {
            Source::Picture | Source::Pin => Some("addons.widgets.game"),
            Source::News => Some("addons.label.source"),
            Source::Text | Source::Decor => Some("addons.studio.text"),
            Source::Extension => Some("settings.addons.extensions"),
            _ if p.filter == Filter::Category => Some("library.smart.quick.category"),
            _ if p.filter == Filter::Store => Some("library.filters.section.store"),
            _ => None,
        };
        if let Some(k) = key {
            side = side.child(label(t(k))).child(Input::new(&self.value));
            let mut choices = Vec::new();
            if p.source == Source::Picture {
                for name in ["Dawn", "Tide", "Summit"] {
                    choices.push((name.to_string(), name.to_string()));
                }
            }
            if p.source == Source::Extension {
                for item in addons::ext_collections_with_rev(cx).1.iter().take(8) {
                    choices.push((item.name.clone(), item.key.clone()));
                }
            }
            if !crate::host::models::viewer_mode(cx) {
                let lib = crate::host::models(cx).library.read(cx);
                if p.filter == Filter::Category {
                    for name in lib
                        .user
                        .categories
                        .keys()
                        .chain(lib.user.smart_categories.values().map(|s| &s.name))
                        .take(8)
                    {
                        choices.push((name.clone(), name.clone()));
                    }
                }
                if matches!(p.source, Source::Picture | Source::Pin) || p.filter == Filter::Store {
                    for game in lib
                        .snapshot
                        .games
                        .iter()
                        .take(64)
                        .filter(|g| !lib.is_hidden(&g.id()))
                    {
                        let v = if p.filter == Filter::Store {
                            game.runner_ref().id().to_owned()
                        } else {
                            game.title.clone()
                        };
                        if choices.len() >= 8 {
                            break;
                        }
                        if !choices.iter().any(|(_, value)| *value == v) && v.chars().count() <= 128
                        {
                            choices.push((v.clone(), v));
                        }
                    }
                }
            }
            let mut buttons = row();
            for (n, (title, v)) in choices.into_iter().enumerate() {
                buttons = buttons.child(button(
                    format!("widget-value-{n}"),
                    title,
                    p.value == v,
                    Edit::Value(v),
                    cx,
                ));
            }
            side = side.child(buttons);
        }
        if !matches!(p.source, Source::Clock | Source::Picture) {
            side = side.child(button(
                "widget-hide",
                t("addons.widgets.hide"),
                p.hide_empty,
                Edit::Hide,
                cx,
            ));
        }
        side.child(button(
            "widget-export",
            t("addons.label.export"),
            false,
            Edit::Export,
            cx,
        ))
    }
}
