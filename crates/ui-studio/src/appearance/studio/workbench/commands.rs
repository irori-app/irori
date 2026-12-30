use super::*;
mod channels;
mod gates;
mod motion;
mod options;
mod properties;
mod spacing;
mod timeline;

pub(super) fn label(kind: Kind) -> SharedString {
    use Kind::*;
    t(match kind {
        Row => "addons.scene.row",
        Column => "addons.scene.column",
        Grid => "addons.scene.grid",
        Stack => "addons.scene.stack",
        Layer => "addons.scene.layer",
        Instance => "addons.scene.link",
        Banner | Hero => "addons.studio.banner",
        Cover => "addons.scene.block.library.edit.slot.cover",
        Title => "addons.scene.block.library.edit.field.title",
        Logo => "addons.scene.block.library.edit.slot.logo",
        Actions => "addons.scene.block.library.menu.actions",
        Information => "settings.detail_rows.group_details",
        Media => "bigpicture.activity.tab.media",
        Achievements | Notice => "bigpicture.activity.tab.achievements",
        Widget => "addons.studio.widget",
        Extensions => "settings.addons.extensions",
        ContinuePlaying => "bigpicture.shelf.continue_playing",
        Installed => "bigpicture.mods.tab.installed",
        Collections => "bigpicture.mods.tab.collections",
        Cards => "addons.scene.block.library.look.tab.cards",
        Filters => "addons.scene.block.library.filters.tab.filters",
        Badges => "addons.scene.block.library.year.badges.eyebrow",
        Links => "addons.scene.block.game.links.title",
        Shortcuts => "addons.scene.block.game.menu.shortcuts",
        Groups => "addons.scene.block.manage.mod_store.groups.title",
        Rows => "addons.scene.block.library.look.focus_sidebar_rows",
        Artwork => "addons.scene.block.library.meta_fetch.section_artwork",
    })
}
fn block_title(live: &Node, variant: Option<&str>) -> SharedString {
    if live.kind == Kind::Widget {
        return irori_ui::pack_theme::studio_art::widget_title(
            live.variant_style(variant)
                .widget
                .or(live.style.widget)
                .unwrap_or_default(),
        );
    }
    if live.kind == Kind::Layer {
        use scenes::Badge::*;
        match live
            .style
            .overlay(live.variant_style(variant))
            .badge
            .unwrap_or_default()
        {
            Caption | Star => live
                .caption
                .clone()
                .filter(|s| !s.trim().is_empty())
                .map(SharedString::from)
                .unwrap_or_else(|| label(Kind::Layer)),
            Installation => t("game.mods.detail_installed"),
            Title => label(Kind::Title),
            Achievements => label(Kind::Achievements),
        }
    } else {
        label(live.kind)
    }
}

fn cmd(key: &str, action: Action, active: bool) -> OptionButton {
    OptionButton::new(t(key), action, active)
}

struct Inspector<'a> {
    surface: Surface,
    scene: &'a Scene,
    node: &'a Node,
    root: &'a Node,
    resolved: &'a Node,
    shared: bool,
    variant: Option<&'a str>,
    // The stored overrides are intentionally sparse. Start adjustments
    // from the displayed value without copying unrelated inherited fields.
    style: Style,
    displayed: Style,
}
impl Inspector<'_> {
    fn kind(&self) -> Kind {
        self.resolved.find(&self.node.id).unwrap_or(self.node).kind
    }

    fn op(&self, title: impl Into<SharedString>, edit: Edit) -> OptionButton {
        // Option edits do not touch the prepared tree. Preflight just the
        // changed defaults. Applying any edit still validates the full scene.
        let title = title.into();
        if (self.variant.is_some() || self.shared)
            && matches!(
                edit,
                Edit::Before(_)
                    | Edit::After(_)
                    | Edit::Direction(_)
                    | Edit::Options(_)
                    | Edit::ShowWhen(_)
            )
        {
            return OptionButton::unavailable(title, "addons.scene.base_only");
        }
        if matches!(&edit, Edit::Into(id) if self.root.parent_of(&self.node.id).is_some_and(|p| p.id==*id))
        {
            return OptionButton::unavailable(title, "addons.scene.move.current_group");
        }
        let error = match (&edit, self.surface.template()) {
            (Edit::Options(options), Some(template)) => options.check(template).err(),
            _ => self
                .scene
                .edited(self.surface.id, &self.node.id, edit.clone())
                .err(),
        }
        .map(|e| {
            let mut required = false;
            let mut native = false;
            if let Some(template) = self.surface.template()
                && let Some(item) = self.resolved.find(&self.node.id)
            {
                item.visit(&mut |node, _| {
                    required |= template.essential().contains(&node.kind);
                    native |= template.blocks().contains(&node.kind);
                });
            }
            match edit {
                Edit::Duplicate | Edit::Remove if self.node.id == self.root.id => {
                    t("addons.scene.move.child")
                }
                Edit::Duplicate if native => t("addons.scene.move.unique"),
                Edit::Remove | Edit::ShowWhen(_) if required => t("addons.scene.move.required"),
                Edit::Appearance { style, .. } | Edit::Variant { style, .. }
                    if style.hidden == Some(true) && required =>
                {
                    t("addons.scene.move.required")
                }
                _ => format!("{e:#}").into(),
            }
        });
        let mut b = OptionButton::new(title, Action::Change(edit), false);
        b.error = error;
        b
    }
    fn set(&self, title: impl Into<SharedString>, style: Style) -> OptionButton {
        self.op(title, variants::change(self.variant, style, self.shared))
    }
    fn slots(&self, rows: &mut Vec<Row>, template: irori_packs::surfaces::Template) {
        let Some(doc) = self.scene.composition.as_ref() else {
            return;
        };
        if let Some(def) = self
            .node
            .component
            .as_ref()
            .and_then(|k| doc.components.get(k))
        {
            def.root.visit(&mut |n, _| {
                if !template.blocks().contains(&n.kind) {
                    return;
                }
                let current = self.node.fills.get(&n.id).copied().unwrap_or(n.kind);
                let mut buttons = vec![OptionButton::new(
                    format!("{} · {}", n.id, label(current)),
                    Action::ReadOnly,
                    false,
                )];
                for role in template
                    .blocks()
                    .iter()
                    .copied()
                    .filter(|kind| *kind != current)
                {
                    let op = self.op(
                        if role == n.kind {
                            format!("↺ {}", label(role))
                        } else {
                            label(role).to_string()
                        },
                        Edit::Fill {
                            slot: n.id.clone(),
                            role: (role != n.kind).then_some(role),
                        },
                    );
                    if op.error.is_none() {
                        buttons.push(op);
                    }
                }
                if buttons.len() > 1 {
                    rows.push(buttons);
                }
            });
        } else if template.blocks().contains(&self.node.kind) {
            let choices = doc
                .components
                .iter()
                .filter(|(_, def)| template.blocks().contains(&def.root.kind))
                .map(|(key, def)| {
                    let mut item = self.op(def.name.clone(), Edit::Reuse(key.clone()));
                    item.art = Some(gallery::Art::Block(def.root.kind));
                    item
                })
                .filter(|b| b.error.is_none())
                .collect::<Row>();
            if !choices.is_empty() {
                rows.push(choices);
            }
        }
    }

    fn component_card(&self, kind: Kind) -> OptionButton {
        let mut item = self.op(format!("+ {}", label(kind)), Edit::Insert(kind));
        item.art = Some(gallery::Art::Block(kind));
        item
    }

    fn structure(&self, rows: &mut Vec<Row>) {
        let Some(template) = self.surface.template() else {
            return;
        };
        let flow = template.allows_reorder();
        let mut line = vec![];
        if flow {
            line.push(self.op(t("addons.scene.duplicate"), Edit::Duplicate));
        }
        line.push(self.op(
            t("addons.scene.block.library.categories.delete"),
            Edit::Remove,
        ));
        if self.node.kind == Kind::Layer || self.node.component.is_some() {
            line.push(cmd("addons.mix.rename", Action::Details, false));
        }
        if self.node.component.is_some() {
            line.push(self.op(t("addons.scene.unlink"), Edit::Unlink));
        } else {
            line.push(self.op(
                t("addons.lab.keep"),
                Edit::Link {
                    name: self.node.id.clone(),
                    license: "Project".into(),
                    credits: "Theme Studio".into(),
                },
            ));
        }
        rows.push(line);
        self.slots(rows, template);
        if template == irori_packs::surfaces::Template::Dashboard {
            return;
        }
        if !flow {
            if template.allows_layer() {
                let next = if self.node.kind == Kind::Stack {
                    self.op(
                        format!("+ {}", label(Kind::Layer)),
                        Edit::Insert(Kind::Layer),
                    )
                } else {
                    self.op(
                        format!("{} · {}", t("addons.scene.wrap"), label(Kind::Stack)),
                        Edit::Wrap(Kind::Stack),
                    )
                };
                if next.error.is_none() {
                    rows.push(vec![next]);
                }
            }
            let insert = template
                .blocks()
                .iter()
                .copied()
                .map(|kind| self.component_card(kind))
                .filter(|b| b.error.is_none())
                .collect::<Row>();
            if !insert.is_empty() {
                rows.push(insert);
            }
            return;
        }
        let containers = [Kind::Row, Kind::Column, Kind::Grid, Kind::Stack];
        rows.push(
            containers
                .into_iter()
                .map(|k| {
                    self.op(
                        format!("{} · {}", t("addons.scene.wrap"), label(k)),
                        Edit::Wrap(k),
                    )
                })
                .collect(),
        );
        let mut insert = vec![];
        if let Some(template) = self.surface.template() {
            for kind in containers
                .into_iter()
                .chain([Kind::Layer])
                .chain((self.surface.id == "desktop.game").then_some(Kind::Widget))
                .chain(template.blocks().iter().copied())
            {
                if kind == Kind::Layer && !template.allows_layer() {
                    continue;
                }
                let b = self.component_card(kind);
                if b.error.is_none() || kind == Kind::Layer {
                    insert.push(b);
                }
            }
        }
        rows.push(insert);
        let mut dest = vec![];
        self.root.visit(&mut |node, _| {
            if node.kind.container() && self.node.find(&node.id).is_none() {
                dest.push(self.op(
                    format!("{} → {}", t("bigpicture.overlay.drawer.move"), node.id),
                    Edit::Into(node.id.clone()),
                ));
            }
        });
        rows.push(dest);
    }
}
fn conditions(c: Conditions, make: impl FnMut(SharedString, Conditions) -> OptionButton) -> Row {
    condition_fields(c, false, make)
}

fn condition_fields(
    mut c: Conditions,
    explicit: bool,
    mut make: impl FnMut(SharedString, Conditions) -> OptionButton,
) -> Row {
    let mut row = vec![];
    macro_rules! field {
        ($key:expr,$name:ident) => {{
            let v = c.$name;
            c.$name = match v {
                None => Some(true),
                Some(true) => Some(false),
                Some(false) => None,
            };
            let name = t($key);
            let label = if explicit {
                inspector::condition_label(name, v)
            } else {
                let flag = match v {
                    None => "○",
                    Some(true) => "✓",
                    Some(false) => "×",
                };
                format!("{flag} {name}").into()
            };
            let mut b = make(label, c);
            b.active = v.is_some();
            row.push(b);
            c.$name = v;
        }};
    }
    field!("bigpicture.activity.tab.media", media);
    field!("bigpicture.mods.tab.installed", installed);
    field!("bigpicture.activity.tab.achievements", achievements);
    field!("settings.addons.extensions", provider);
    let name = t("addons.scene.block.game.play_with.portable");
    let mut portable = make(
        if explicit {
            inspector::condition_label(name, c.below_rem.map(|_| true))
        } else {
            name
        },
        Conditions {
            below_rem: if c.below_rem.is_some() {
                None
            } else {
                Some(75)
            },
            ..c
        },
    );
    portable.active = c.below_rem.is_some();
    row.push(portable);
    row
}

impl Workspace {
    fn preview_controls(&mut self, width: u16) {
        self.rows.push(width::steps(width));
        self.rows.push(width::presets(width, self.preset_width));
        self.rows.push(vec![
            OptionButton::new("−", Action::Zoom(self.zoom.saturating_sub(5)), false),
            OptionButton::new(
                format!("{}% ↺", self.zoom),
                Action::Zoom(100),
                self.zoom != 100,
            ),
            OptionButton::new("+", Action::Zoom(self.zoom + 5), false),
            cmd("addons.scene.light", Action::Light, self.light),
            cmd("addons.studio.before", Action::Original, self.original),
        ]);
        let mut inspection = vec![OptionButton::new(
            if self.actual_size {
                t("ui.media.fit")
            } else {
                format!("{} 1:1", t("ui.media.in")).into()
            },
            Action::ActualSize,
            self.actual_size,
        )];
        if self.actual_size {
            for (key, x, y) in [
                ("bigpicture.overlay.drawer.side_left", -1, 0),
                ("bigpicture.overlay.drawer.side_right", 1, 0),
                ("bigpicture.game_osk.dock_top", 0, -1),
                ("bigpicture.game_osk.dock_bottom", 0, 1),
            ] {
                inspection.push(cmd(key, Action::Pan(x, y), false));
            }
        }
        self.rows.push(inspection);
        self.sample_buttons();
    }

    fn sample_buttons(&mut self) {
        use Sample::*;
        self.rows.push(
            [
                ("settings.addons.slots.default_option", Normal),
                ("game.hero.not_installed", Uninstalled),
                ("addons.scene.long", Long),
                ("addons.scene.missing", Missing),
                ("addons.scene.noext", Offline),
                ("addons.scene.no_achievements", NoAchievements),
                ("addons.scene.empty", Empty),
                ("addons.scene.loading", Loading),
                ("bigpicture.status.error", Error),
                ("addons.scene.block.library.toolbar.focus", Focus),
            ]
            .into_iter()
            .map(|(key, val)| cmd(key, Action::Sample(val), self.sample == val))
            .collect(),
        );
    }

    fn project_menu(&mut self, d: &Design, list: Vec<Surface>, surface: Surface) {
        self.rows.push(vec![
            cmd("addons.scene.simple", Action::Mode(false), !self.advanced),
            cmd("addons.scene.advanced", Action::Mode(true), self.advanced),
            cmd("addons.scene.legacy", Action::Legacy, false),
        ]);
        if self.destinations {
            let missing = missing_screens(d, &list).len();
            if missing > 0
                && let Some(menu) = self.rows.last_mut()
            {
                menu.push(OptionButton::new(
                    format!("{} ({missing})", t("addons.scene.complete")),
                    Action::CompleteScreens,
                    false,
                ));
            }
            self.rows.push(
                list.into_iter()
                    .map(|s| {
                        let mut button = OptionButton::new(
                            crate::labels::label(s),
                            Action::Screen(s),
                            s == surface,
                        );
                        if d.scenes.contains_key(s.id) {
                            button.label = format!("✓ {}", button.label).into();
                        }
                        button
                    })
                    .collect(),
            );
        } else {
            self.rows.push(vec![OptionButton::new(
                format!("{}  ▾", crate::labels::label(surface)),
                Action::Destinations,
                false,
            )]);
        }
        let mut presets = vec![];
        let started = d.scenes.contains_key(surface.id);
        if started {
            presets.push(cmd("addons.look.styles", Action::Styles, self.styles));
        }
        if !started || self.styles {
            for (key, p) in super::super::projects::STARTERS {
                let mut b = cmd(key, Action::Start(p), false);
                b.art = Some(gallery::Art::Style(p));
                b.game_poster = surface.id == "desktop.game";
                presets.push(b);
            }
        }
        if started {
            presets.push(cmd("bigpicture.perf.reset", Action::Restore, false));
        }
        if !d.exclusions().is_empty() {
            presets.push(cmd("addons.scene.omit", Action::ClearExtras, false));
        }
        self.rows.push(presets);
    }

    fn inspector_tabs(&mut self) {
        let mut tabs = vec![cmd(
            "addons.studio.panel",
            Action::Pane(Pane::Design),
            self.pane == Pane::Design,
        )];
        if self.advanced || self.outline || self.pane == Pane::Structure {
            tabs.push(cmd(
                "addons.scene.layers",
                Action::Pane(Pane::Structure),
                self.pane == Pane::Structure,
            ));
        }
        tabs.push(cmd(
            "addons.scene.motion",
            Action::Pane(Pane::Motion),
            self.pane == Pane::Motion,
        ));
        tabs.push(cmd(
            "addons.studio.inspector",
            Action::Pane(Pane::Preview),
            self.pane == Pane::Preview,
        ));
        self.rows.push(tabs);
    }
    fn component_tree(&self, i: &Inspector<'_>) -> Row {
        let Inspector {
            scene,
            surface,
            node,
            root,
            resolved,
            ..
        } = *i;
        let pin = scene
            .options
            .cover_right
            .and_then(|_| resolved.cover_branch());
        let mut tree = vec![];
        root.visit(&mut |n, depth| {
            let live = resolved.find(&n.id).unwrap_or(n);
            let title = dashboard::title(surface, live.kind)
                .unwrap_or_else(|| block_title(live, self.variant.as_deref()));
            let text = if self.advanced {
                format!("{}{} · {}", "›".repeat(depth), title, n.id)
            } else {
                title.to_string()
            };
            let text = if self.marked.contains(&n.id) {
                format!("✓ {text}")
            } else {
                text
            };
            let mut item = OptionButton::new(text, Action::Pick(n.id.clone()), n.id == node.id);
            if self.advanced {
                item.layer = Some((title, depth, live.kind));
            }
            item.draggable = self.variant.is_none()
                && !i.shared
                && depth > 0
                && pin.is_none_or(|item| item.id != n.id)
                && surface.template().is_some_and(|t| {
                    resolved
                        .find(&n.id)
                        .is_some_and(|block| block.reorders_in(t))
                });
            tree.push(item);
        });
        if self.advanced && self.pane != Pane::Structure {
            let arrow = if self.outline { "▴" } else { "▾" };
            tree.push(OptionButton::new(
                format!("{} · {} {arrow}", t("addons.scene.components"), tree.len()),
                Action::Outline,
                self.outline,
            ));
        } else if !self.advanced {
            tree.push(cmd(
                "addons.scene.components",
                Action::Outline,
                self.outline,
            ));
        }
        tree
    }

    pub(super) fn commands(
        &mut self,
        d: &Design,
        width: u16,
        list: Vec<Surface>,
        surface: Surface,
        cx: &App,
    ) {
        self.project_menu(d, list, surface);
        let Some(scene) = d.scenes.get(surface.id) else {
            return;
        };
        let Some(doc) = &scene.composition else {
            return;
        };
        let Some(node) = doc.root.find(&self.selected) else {
            return;
        };
        self.inspector_tabs();
        if self.pane == Pane::Preview && !self.advanced {
            self.preview_controls(width);
            return;
        }
        let resolved = self
            .prepared
            .as_ref()
            .and_then(|p| p.doc.root.as_ref())
            .unwrap_or(&doc.root);
        let shared = node.component.as_ref().and_then(|k| doc.components.get(k));
        let linked = shared.filter(|_| self.shared);
        let edit_target = linked.map_or(node, |c| &c.root);
        let expanded = resolved.find(&node.id);
        let display = linked.map_or_else(|| expanded.unwrap_or(node), |c| &c.root);
        if self.variant.as_deref().is_some_and(|v| {
            !matches!(v, "wide" | "portable") && !display.variants.iter().any(|r| r.name == v)
        }) {
            self.variant = None;
        }
        let i = Inspector {
            scene,
            surface,
            node,
            root: &doc.root,
            resolved,
            variant: self.variant.as_deref(),
            shared: linked.is_some(),
            style: edit_target.variant_style(self.variant.as_deref()),
            displayed: display
                .style
                .overlay(display.variant_style(self.variant.as_deref())),
        };
        let quick = self.advanced
            && self.pane == Pane::Design
            && self.desktop()
            && self.variant.is_none()
            && !i.shared
            && node.id != doc.root.id;
        self.tools.duplicate = quick
            && surface.template().is_some_and(|t| t.allows_reorder())
            && i.op(t("addons.scene.duplicate"), Edit::Duplicate)
                .error
                .is_none();
        self.tools.remove = quick
            && i.op(
                t("addons.scene.block.library.categories.delete"),
                Edit::Remove,
            )
            .error
            .is_none();
        self.rows.push(self.component_tree(&i));
        if self.pane == Pane::Preview {
            self.preview_controls(width);
            return;
        }
        if self.advanced && self.pane == Pane::Design {
            let mut variant = variants::controls(display, self.variant.as_deref());
            if let Some(c) = shared {
                let mut count = 0;
                doc.root.visit(&mut |n, _| {
                    if n.component == node.component {
                        count += 1;
                    }
                });
                variant.push(OptionButton::new(
                    format!(
                        "{} · {} v{} · ×{count}",
                        t("addons.scene.shared"),
                        c.name,
                        c.version
                    ),
                    Action::Shared,
                    self.shared,
                ));
            }
            if self.variant.is_none() && linked.is_none() {
                let arrow = if self.options_open { "▴" } else { "▾" };
                variant.push(OptionButton::new(
                    format!("{} {arrow}", t("bigpicture.page.options")),
                    Action::Options,
                    self.options_open,
                ));
            }
            self.rows.push(variant);
        }
        let fields = self.rows.len();
        if self.pane == Pane::Design && self.advanced && self.variant.is_none() && linked.is_none()
        {
            self.marked.commands(
                &mut self.rows,
                &doc.root,
                resolved,
                &node.id,
                surface.id == "desktop.game",
            );
            Section::Layer.mark(&mut self.rows[fields..]);
            if self.options_open {
                let start = self.rows.len();
                i.exposed(&mut self.rows, true);
                Section::Options.mark(&mut self.rows[start..]);
            }
        }
        match self.pane {
            Pane::Design => {
                let big = scenes::target(surface.id) == PackTarget::Bigpicture;
                let rem = irori_ui::theme::preview_rem(big, d.draft.desktop.typography, cx)
                    .unwrap_or(16.);
                let usable =
                    samples::viewport(self.sample_width(width, rem), self.zoom, rem).usable_rem();
                let facts = Facts {
                    usable_rem: usable,
                    ..self.facts()
                };
                let home = surface.template() == Some(irori_packs::surfaces::Template::Home);
                if home && !self.advanced {
                    i.exposed(&mut self.rows, false);
                }
                i.properties(&mut self.rows, self.advanced, facts);
                if self.advanced && !big {
                    self.organize_fields(fields);
                } else if !self.advanced {
                    self.marked.commands(
                        &mut self.rows,
                        &doc.root,
                        resolved,
                        &node.id,
                        surface.id == "desktop.game",
                    );
                    if !home {
                        i.exposed(&mut self.rows, false);
                    }
                }
            }
            Pane::Structure => {
                i.structure(&mut self.rows);
                shelf::list(&mut self.rows, d, surface, node);
            }
            Pane::Motion => {
                self.audition =
                    i.motion(&mut self.rows, self.advanced, self.event, self.motion_tool);
                if self.motion_tool == MotionTool::Style && flow::route(surface.id) {
                    self.rows.push(vec![
                        cmd("addons.lab.sequence", Action::ReadOnly, false),
                        cmd(
                            "addons.lab.together",
                            Action::Project(flow::ProjectEdit::Sequence(false)),
                            false,
                        ),
                        cmd(
                            "addons.lab.cascade",
                            Action::Project(flow::ProjectEdit::Sequence(true)),
                            false,
                        ),
                    ]);
                }
                if self.advanced
                    && let Some(event) = self.audition
                {
                    match self.motion_tool {
                        MotionTool::Timeline => {
                            i.timeline(&mut self.rows, event, &self.marked, self.timing.as_ref())
                        }
                        MotionTool::Conditions => {
                            let big = scenes::target(surface.id) == PackTarget::Bigpicture;
                            let rem =
                                irori_ui::theme::preview_rem(big, d.draft.desktop.typography, cx)
                                    .unwrap_or(16.);
                            let (width, height) = self.sample_size(width, rem);
                            let inputs = self.motion_facts(width, height, rem, Some(event));
                            i.predicates(&mut self.rows, event, inputs);
                            self.sample_buttons();
                        }
                        MotionTool::Style => {}
                    }
                }
            }
            Pane::Preview => {}
        }
    }
}

#[cfg(test)]
mod tests;
